// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Looking at, compacting and clearing a store that nobody has to have open.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use vlie_store::{Store, StoreError, StoreStatus, Table, clear, compact, inspect};

use crate::support::peer::{hold, lock_file};
use crate::support::{format_dir, page_size, payload, raw, small, store};

fn now_ns() -> u64 {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    u64::try_from(elapsed.as_nanos()).unwrap()
}

fn held_by(result: Result<impl std::fmt::Debug, StoreError>) -> String {
    match result {
        Err(StoreError::ReadOnly { holder }) => holder,
        other => panic!("not held: {other:?}"),
    }
}

/// The entries of `table` by version.
fn entries(status: &StoreStatus, table: &str) -> Vec<(u32, u64)> {
    let versions = &status.tables[table].versions;
    versions.iter().map(|(v, s)| (*v, s.entries)).collect()
}

/// A store with one entry in version 1 of a table and, in version 2, one that
/// is left of many, so that most of the file is free.
fn sparse_store() -> (tempfile::TempDir, std::sync::Arc<Store>) {
    let (dir, store) = store();
    store.use_table_version(Table::Stubs, 1).unwrap();
    store
        .write(|w| w.put(Table::Stubs, b"old", &42u32))
        .unwrap();
    store.use_table_version(Table::Stubs, 2).unwrap();
    store
        .write(|w| {
            (0u32..64).try_for_each(|key| {
                w.put_raw(Table::Stubs, &key.to_be_bytes(), &vec![7; page_size()])
            })
        })
        .unwrap();
    store
        .write(|w| w.retain(Table::Stubs, |key| key == 0u32.to_be_bytes()))
        .unwrap();
    (dir, store)
}

#[test]
fn a_missing_store_is_reported_and_not_created() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("missing");
    let status = inspect(&dir).unwrap();
    assert!(status.missing && !status.corrupt);
    assert_eq!(status.path, format_dir(&dir));
    let report = compact(&dir).unwrap();
    assert!(report.missing);
    assert_eq!((report.size_before, report.size_after), (0, 0));
    clear(&dir).unwrap();
    assert!(!dir.exists());

    // The same with a format directory that has no data file.
    std::fs::create_dir_all(format_dir(&dir)).unwrap();
    assert!(inspect(&dir).unwrap().missing);
    assert!(compact(&dir).unwrap().missing);
    clear(&dir).unwrap();
    assert_eq!(std::fs::read_dir(format_dir(&dir)).unwrap().count(), 0);
}

/// An inspection tells the same of a store whether this process has it open or
/// nobody has, and writes nothing.
#[test]
fn an_inspection_counts_what_an_open_and_a_closed_store_hold() {
    let before_ns = now_ns();
    let (dir, store) = sparse_store();
    let data = format_dir(dir.path()).join("data.mdb");
    let bytes = std::fs::read(&data).unwrap();
    let live = inspect(dir.path()).unwrap();
    drop(store);
    let closed = inspect(dir.path()).unwrap();
    assert_eq!(std::fs::read(&data).unwrap(), bytes);

    for status in [&live, &closed] {
        assert!(!status.missing && !status.corrupt && !status.read_only);
        assert!(status.last_compaction.is_none());
        assert_eq!(
            status.writer_version.as_deref(),
            Some(env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(status.tables.len(), Table::ALL.len());
        assert_eq!(status.tables["stubs"].entries, 2);
        assert_eq!(entries(status, "stubs"), [(1, 1), (2, 1)]);
        let used = [1, 2].map(|version| status.tables["stubs"].versions[&version].last_used);
        assert!(used[0].unwrap() >= before_ns && used[0] < used[1]);
        assert_eq!(status.tables["usage"].entries, 0);
        assert!(status.tables["usage"].versions.is_empty());
    }
    assert_eq!(live.tables, closed.tables);

    let files = || {
        std::fs::read_dir(format_dir(dir.path()))
            .unwrap()
            .map(|entry| entry.unwrap().metadata().unwrap())
            .filter(std::fs::Metadata::is_file)
    };
    assert_eq!(closed.file_count, files().count());
    assert_eq!(closed.size, files().map(|file| file.len()).sum::<u64>());
}

/// A version that was declared and never written counts no entries, and one
/// whose declaration is gone tells no time.
#[test]
fn an_inspection_lists_versions_known_by_either_of_their_traces() {
    let (dir, store) = store();
    store.use_table_version(Table::Usage, 3).unwrap();
    drop(store);
    raw::edit(dir.path(), |records| {
        records.put("usage", &raw::versioned(8, b"k"), &raw::framed(b"v"));
    });
    let status = inspect(dir.path()).unwrap();
    assert_eq!(entries(&status, "usage"), [(3, 0), (8, 1)]);
    let versions = &status.tables["usage"].versions;
    assert!(versions[&3].last_used.is_some());
    assert!(versions[&8].last_used.is_none());
}

/// An environment that no store made yet has no tables to count.
#[test]
fn an_inspection_of_an_environment_without_tables_counts_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = format_dir(dir.path());
    std::fs::create_dir(&path).unwrap();
    raw::create_table(&path, "other");
    for lock in ["writer.lock", "recovery.lock"] {
        lock_file(&path, lock);
    }
    let status = inspect(dir.path()).unwrap();
    assert!(!status.missing && !status.corrupt);
    assert_eq!(status.writer_version, None);
    assert!(status.tables.values().all(|table| table.entries == 0));
}

#[test]
fn an_inspection_tells_that_a_store_runs_read_only() {
    let (dir, store) = store();
    let peer = hold(&format_dir(dir.path()), "writer.lock");
    assert!(store.write(|_| Ok(())).is_err());
    drop(peer);
    assert!(inspect(dir.path()).unwrap().read_only);
    store.write(|_| Ok(())).unwrap();
    assert!(!inspect(dir.path()).unwrap().read_only);
}

/// Only files of the format directory itself count towards its size.
#[cfg(unix)]
#[test]
fn links_and_directories_are_left_out_of_the_size() {
    let (dir, _store) = store();
    let before = inspect(dir.path()).unwrap();
    let alias = format_dir(dir.path()).join("alias");
    std::os::unix::fs::symlink(format_dir(dir.path()).join("data.mdb"), alias).unwrap();
    std::fs::create_dir(format_dir(dir.path()).join("directory")).unwrap();
    std::fs::write(format_dir(dir.path()).join("directory/file"), "text").unwrap();
    let after = inspect(dir.path()).unwrap();
    assert_eq!(
        (after.size, after.file_count),
        (before.size, before.file_count)
    );
    std::fs::write(format_dir(dir.path()).join("file"), "text").unwrap();
    let more = inspect(dir.path()).unwrap();
    assert_eq!(
        (more.size, more.file_count),
        (before.size + 4, before.file_count + 1)
    );
}

/// Compaction gives free pages back to the file system and keeps every
/// version of every table, the access rights of the file and the lock files
/// that peers may have open.
#[test]
fn a_compaction_shrinks_the_file_and_keeps_every_version() {
    let (dir, store) = sparse_store();
    let path = format_dir(dir.path());
    assert_eq!(held_by(compact(dir.path())), std::process::id().to_string());
    drop(store);

    let data = path.join("data.mdb");
    let size = std::fs::metadata(&data).unwrap().len();
    let locks = lock_file(&path, "writer.lock");
    #[cfg(unix)]
    let rights = {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&data, std::os::unix::fs::PermissionsExt::from_mode(0o640))
            .unwrap();
        || std::fs::metadata(&data).unwrap().permissions().mode() & 0o777
    };
    let begun = now_ns();
    let report = compact(dir.path()).unwrap();
    assert!(!report.missing);
    assert_eq!(report.path, path);
    assert_eq!(report.size_before, size);
    assert!(report.size_after < report.size_before / 2, "{report:?}");
    assert_eq!(report.size_after, std::fs::metadata(&data).unwrap().len());
    #[cfg(unix)]
    assert_eq!(rights(), 0o640);
    locks.try_lock().expect("the lock is free again");
    let peer = lock_file(&path, "writer.lock");
    assert!(peer.try_lock().is_err(), "the file is the same one");
    drop((locks, peer));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

    let status = inspect(dir.path()).unwrap();
    assert!((begun..=now_ns()).contains(&status.last_compaction.unwrap()));
    assert_eq!(entries(&status, "stubs"), [(1, 1), (2, 1)]);
    let store = small().open(dir.path()).unwrap();
    store.use_table_version(Table::Stubs, 1).unwrap();
    assert_eq!(store.get::<u32>(Table::Stubs, b"old"), Some(42));
    store.use_table_version(Table::Stubs, 2).unwrap();
    assert!(payload(&store, Table::Stubs, &0u32.to_be_bytes()) == Some(vec![7; page_size()]));
}

/// A process killed after reserving the extent leaves an unused tail.
/// Compaction discards it while keeping the committed data.
#[test]
fn a_compaction_trims_a_reserved_tail() {
    let (dir, store) = store();
    store
        .write(|w| w.put_raw(Table::Stubs, b"k", b"v"))
        .unwrap();
    let path = format_dir(dir.path());
    drop(store);
    let data = path.join("data.mdb");
    let reserved = 2 * small().map_size as u64;
    std::fs::OpenOptions::new()
        .write(true)
        .open(&data)
        .unwrap()
        .set_len(reserved)
        .unwrap();
    let report = compact(dir.path()).unwrap();
    assert_eq!(report.size_before, reserved);
    let info = raw::environment(&path, None).info();
    let extent = ((info.last_page_number + 1) * page_size()) as u64;
    assert_eq!(report.size_after, extent);
    assert!(extent < reserved);
    assert_eq!(std::fs::metadata(&data).unwrap().len(), extent);
    let reopened = small().open(dir.path()).unwrap();
    assert_eq!(payload(&reopened, Table::Stubs, b"k"), Some(b"v".to_vec()));
}

/// The record of the compaction needs pages of its own, which a map without
/// room for them has to grow for.
#[test]
fn a_compaction_in_a_full_map_grows_it() {
    let (dir, store) = store();
    store
        .write(|w| w.put_raw(Table::Stubs, b"k", b"v"))
        .unwrap();
    let path = format_dir(dir.path());
    drop(store);
    raw::fill_map(&path);
    let info = raw::environment(&path, None).info();
    assert!(info.map_size < (info.last_page_number + 3) * page_size());
    compact(dir.path()).unwrap();
    assert!(inspect(dir.path()).unwrap().last_compaction.is_some());
    let store = small().open(dir.path()).unwrap();
    assert_eq!(payload(&store, Table::Stubs, b"k"), Some(b"v".to_vec()));
}

/// Clearing removes the entries of every version and leaves the lock files,
/// which peers may be about to lock.
#[test]
fn a_clearing_removes_every_version_and_leaves_the_locks() {
    let (dir, store) = sparse_store();
    let path = format_dir(dir.path());
    assert_eq!(held_by(clear(dir.path())), std::process::id().to_string());
    assert_eq!(store.get::<u32>(Table::Stubs, b"old"), None);
    store.use_table_version(Table::Stubs, 1).unwrap();
    assert_eq!(store.get::<u32>(Table::Stubs, b"old"), Some(42));
    drop(store);

    clear(dir.path()).unwrap();
    assert!(inspect(dir.path()).unwrap().missing);
    for lock in ["writer.lock", "recovery.lock"] {
        assert!(path.join(lock).exists(), "{lock}");
    }
    clear(dir.path()).unwrap();
    let store = small().open(dir.path()).unwrap();
    store.use_table_version(Table::Stubs, 1).unwrap();
    assert_eq!(store.get::<u32>(Table::Stubs, b"old"), None);
}

/// A peer with the store open keeps its data file in place.
#[test]
fn a_store_a_peer_has_open_is_neither_compacted_nor_cleared() {
    let (dir, store) = store();
    let lease = lock_file(&format_dir(dir.path()), "recovery.lock");
    lease.try_lock_shared().unwrap();
    let data = format_dir(dir.path()).join("data.mdb");
    drop(store);
    let before = std::fs::read(&data).unwrap();
    assert_eq!(held_by(compact(dir.path())), "unknown");
    assert_eq!(held_by(clear(dir.path())), "unknown");
    assert!(!inspect(dir.path()).unwrap().missing, "a look is no change");
    assert_eq!(std::fs::read(&data).unwrap(), before);
    lease.unlock().unwrap();

    let recovering = hold(data.parent().unwrap(), "recovery.lock");
    assert_eq!(held_by(inspect(dir.path())), "unknown");
    drop(recovering);
    assert!(!compact(dir.path()).unwrap().missing);
}

/// A peer that writes is named, and nothing waits for it.
#[test]
fn a_busy_writer_is_named_by_every_operation() {
    let (dir, store) = store();
    let path = format_dir(dir.path());
    drop(store);
    let writer = hold(&path, "writer.lock");
    std::fs::write(path.join("writer.lock"), "4242").unwrap();
    assert_eq!(held_by(inspect(dir.path())), "4242");
    assert_eq!(held_by(compact(dir.path())), "4242");
    assert_eq!(held_by(clear(dir.path())), "4242");
    drop(writer);
    inspect(dir.path()).unwrap();
}

/// A lock file that should be there and isn't is an error of the file system:
/// without it a peer's use can't be told. Only a store that was never whole,
/// or is marked for its rebuild, can lack the writer's.
#[test]
fn a_store_without_its_lock_files_is_an_io_error() {
    for lock in ["writer.lock", "recovery.lock"] {
        let (dir, store) = store();
        let path = format_dir(dir.path());
        drop(store);
        std::fs::remove_file(path.join(lock)).unwrap();
        for error in [
            inspect(dir.path()).unwrap_err(),
            compact(dir.path()).unwrap_err(),
            clear(dir.path()).unwrap_err(),
        ] {
            assert!(
                matches!(&error, StoreError::Io(io) if io.kind() == std::io::ErrorKind::NotFound),
                "{lock}: {error:?}"
            );
        }
    }
}

/// A store whose header is damaged, that is empty, or that is marked, is told
/// to be corrupt by an inspection, which changes nothing. It can't be
/// compacted, and can be cleared, with or without a writer's lock file.
#[test]
fn a_store_that_was_never_whole_can_only_be_cleared() {
    let cases: [(&[u8], bool, bool); 5] = [
        (b"invalid header", true, false),
        (b"invalid header", true, true),
        (b"invalid header", false, true),
        (b"", false, true),
        (b"", false, false),
    ];
    for (bytes, marked, locked) in cases {
        let root = tempfile::tempdir().unwrap();
        let path = format_dir(root.path());
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("data.mdb"), bytes).unwrap();
        lock_file(&path, "recovery.lock");
        if marked {
            std::fs::write(path.join("corrupt"), b"1").unwrap();
        }
        if locked {
            lock_file(&path, "writer.lock");
        }
        let case = format!("{bytes:?} {marked} {locked}");
        let status = inspect(root.path()).unwrap();
        assert!(status.corrupt && status.tables.is_empty(), "{case}");
        let refused = compact(root.path());
        assert!(
            matches!(refused, Err(StoreError::Corrupt { table: "data.mdb" })),
            "{case}: {refused:?}"
        );
        assert_eq!(std::fs::read(path.join("data.mdb")).unwrap(), bytes);
        assert_eq!(path.join("corrupt").exists(), marked);
        clear(root.path()).unwrap();
        assert!(inspect(root.path()).unwrap().missing);
        assert!(!path.join("corrupt").exists());
        assert!(!small().open(root.path()).unwrap().is_corrupt());
    }
}

/// A closed store that lost pages at its end, or a page with a version in it
/// that is no version, is corrupt too, and compaction never replaces it with
/// a copy of what is left.
#[test]
fn a_damaged_closed_store_is_corrupt_and_stays_as_it_is() {
    let cut = |path: &Path| {
        let data = path.join("data.mdb");
        let file = std::fs::File::options().write(true).open(data).unwrap();
        file.set_len(file.metadata().unwrap().len() - 1).unwrap();
    };
    let (dir, store) = sparse_store();
    let path = format_dir(dir.path());
    drop(store);
    cut(&path);
    let before = std::fs::read(path.join("data.mdb")).unwrap();
    let status = inspect(dir.path()).unwrap();
    assert!(status.corrupt && status.tables.is_empty());
    assert_eq!(status.writer_version, None);
    let refused = compact(dir.path());
    assert!(matches!(
        refused,
        Err(StoreError::Corrupt { table: "data.mdb" })
    ));
    assert!(std::fs::read(path.join("data.mdb")).unwrap() == before);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

    let (dir, store) = crate::support::store();
    drop(store);
    raw::edit(dir.path(), |records| {
        records.put("usage", b"abc", b"short key");
    });
    assert!(inspect(dir.path()).unwrap().corrupt);
}

/// What an inspection finds wrong with a store this process has open sets it
/// aside, whether the file tells or a peer's mark.
#[test]
fn an_inspection_sets_a_damaged_live_store_aside() {
    let (dir, store) = store();
    let data = format_dir(dir.path()).join("data.mdb");
    std::fs::File::options()
        .write(true)
        .open(data)
        .unwrap()
        .set_len(1)
        .unwrap();
    assert!(inspect(dir.path()).unwrap().corrupt);
    assert!(store.is_corrupt());
    assert!(format_dir(dir.path()).join("corrupt").exists());
    drop(store);
    clear(dir.path()).unwrap();

    let (dir, store) = crate::support::store();
    std::fs::write(format_dir(dir.path()).join("corrupt"), b"1").unwrap();
    assert!(!store.is_corrupt());
    assert!(inspect(dir.path()).unwrap().corrupt);
    assert!(store.is_corrupt());
    // The store itself knows, even when the mark is gone.
    std::fs::remove_file(format_dir(dir.path()).join("corrupt")).unwrap();
    assert!(inspect(dir.path()).unwrap().corrupt);
}

/// A look at a store that is being cleared and made anew sees one of the two,
/// or finds it in use, and never half of it.
#[test]
fn an_inspection_beside_a_clearing_sees_a_store_or_none() {
    let (dir, store) = store();
    drop(store);
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let looks = scope.spawn(|| {
            let mut whole = 0;
            while !done.load(Ordering::Relaxed) {
                match inspect(dir.path()) {
                    Ok(status) => {
                        assert!(!status.corrupt);
                        whole += usize::from(!status.missing);
                    }
                    Err(StoreError::ReadOnly { .. }) => {}
                    Err(error) => panic!("{error:?}"),
                }
            }
            whole
        });
        for _ in 0..40 {
            while matches!(clear(dir.path()), Err(StoreError::ReadOnly { .. })) {}
            while small().open(dir.path()).is_err() {}
        }
        done.store(true, Ordering::Relaxed);
        looks.join().unwrap();
    });
}
