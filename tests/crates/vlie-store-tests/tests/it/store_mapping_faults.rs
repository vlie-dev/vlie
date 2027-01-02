// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_store::{Store, StoreError, Table};

type Read = fn(&Store, &heed::RoTxn<'_>) -> Result<(), StoreError>;

/// REQ-8632: force a protection fault without changing the file size,
/// so the extent checks alone cannot account for either failure.
#[test]
fn inaccessible_pages_abort_btree_and_metadata_reads() {
    let lookup: Read = |store, txn| {
        store
            .test_table_exists(txn, Table::Stubs, b"key")
            .map(|_| ())
    };
    let metadata: Read = |store, _| store.test_check_extent();
    for read in [lookup, metadata] {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::shared(dir.path()).unwrap();
        let (base, len) = store.test_mapping();
        assert_ne!(len, 0);
        let result = store.read(|txn| {
            let protect = |access| {
                // SAFETY: this test is the sole user of the store. The
                // read gate pins its mapping until permissions return.
                let rc = unsafe { libc::mprotect(base as *mut libc::c_void, len, access) };
                assert_eq!(rc, 0, "{}", std::io::Error::last_os_error());
            };
            protect(libc::PROT_NONE);
            let result = read(&store, txn);
            protect(libc::PROT_READ);
            result
        });
        assert!(matches!(
            result,
            Err(StoreError::Corrupt { table: "data.mdb" })
        ));
        assert!(store.is_corrupt());
        assert!(store.path().join("corrupt").exists());
        assert_eq!(store.test_current_mapping().0, base);
    }
}

/// REQ-8632: opening a cursor reads the table's record from the B-tree, so
/// pages lost there must abort the read. A zero page substituted under
/// LMDB gives it root page 0, on which it aborts the process.
#[test]
fn a_cursor_opened_over_lost_pages_never_substitutes_a_zero_page() {
    let prefix: Read =
        |store, txn| store.test_open_meta_cursor(txn, vlie_store::test_utils::META_CHECKOUT);
    let keys: Read = |store, txn| store.test_open_table_cursor(txn, Table::Stubs);
    for open in [prefix, keys] {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::shared(dir.path()).unwrap();
        let data = std::fs::OpenOptions::new()
            .write(true)
            .open(store.path().join("data.mdb"))
            .unwrap();
        let len = data.metadata().unwrap().len();
        assert_ne!(store.test_current_mapping().1, 0);

        let result = store.read(|txn| {
            data.set_len(0).unwrap();
            open(&store, txn)
        });

        assert!(
            matches!(result, Err(StoreError::Corrupt { table: "data.mdb" })),
            "{result:?}"
        );
        assert!(store.is_corrupt());
        // `mapping` reads the meta page outside any guard, so give the
        // file its length back first. A substituted page stays
        // substituted.
        data.set_len(len).unwrap();
        // A substituted page splits the data file's mapping, so no region
        // of the map's full length is left to find.
        assert_ne!(
            store.test_current_mapping().1,
            0,
            "a zero page replaced part of the map under LMDB"
        );
    }
}

/// REQ-8632: a transaction may reserve and then free overflow pages at its
/// tail without ever writing them. Those free pages are not truncated data.
#[test]
fn unwritten_free_tail_pages_do_not_quarantine_committed_data() {
    // Cover both an inline free list and a free list stored on overflow pages.
    for size in [128 * 1024, 8 * 1024 * 1024] {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::shared(dir.path()).unwrap();
        // Give the free-page allocator a list it can reuse.
        for _ in 0..4 {
            store
                .write(|w| w.put(Table::ItemTree, b"kept", &19u32))
                .unwrap();
        }
        let scratch = vec![0xA5; size];
        store
            .write(|w| {
                w.put_raw(Table::ItemTree, b"scratch", &scratch)?;
                w.delete(Table::ItemTree, b"scratch")?;
                Ok(())
            })
            .unwrap();
        assert_eq!(store.get::<u32>(Table::ItemTree, b"kept"), Some(19));
        assert!(!store.is_corrupt());
        // A fresh extent guard must independently accept the same free tail.
        drop(store);
        let store = Store::shared(dir.path()).unwrap();
        assert_eq!(store.get::<u32>(Table::ItemTree, b"kept"), Some(19));
        store
            .write(|w| w.put(Table::ItemTree, b"new", &23u32))
            .unwrap();
        assert_eq!(store.get::<u32>(Table::ItemTree, b"new"), Some(23));
    }
}

/// REQ-8632: a whole-page truncation of committed live pages is corruption,
/// even on reopen when no previous physical extent has been observed.
#[test]
fn a_page_aligned_missing_live_tail_is_corrupt() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::shared(dir.path()).unwrap();
    let path = store.path().join("data.mdb");
    let first_extent = std::fs::metadata(&path).unwrap().len();
    let live = vec![0xA5; 128 * 1024];
    store
        .write(|w| w.put_raw(Table::ItemTree, b"live", &live))
        .unwrap();
    assert!(std::fs::metadata(&path).unwrap().len() > first_extent);
    drop(store);

    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(first_extent)
        .unwrap();
    assert!(matches!(
        Store::shared(dir.path()),
        Err(StoreError::Corrupt { table: "data.mdb" })
    ));
    assert!(path.with_file_name("corrupt").exists());
}
