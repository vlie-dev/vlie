// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_store::{Store, StoreError, Table};

type Read = fn(&Store, &heed::RoTxn<'_>) -> Result<(), StoreError>;

/// REQ-8632: force a protection fault without changing the file size,
/// so the extent checks alone cannot account for either failure.
#[test]
fn inaccessible_pages_abort_btree_and_metadata_reads() {
    let lookup: Read = |store, txn| {
        store.test_table_exists(txn, Table::Stubs, b"key").map(|_| ())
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
                let rc =
                    unsafe { libc::mprotect(base as *mut libc::c_void, len, access) };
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
    let prefix: Read = |store, txn| {
        store.test_open_meta_cursor(txn, vlie_store::test_utils::META_CHECKOUT)
    };
    let keys: Read = |store, txn| {
        store.test_open_table_cursor(txn, Table::Stubs)
    };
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
