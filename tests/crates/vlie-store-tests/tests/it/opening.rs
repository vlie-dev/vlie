// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Opening a store: one handle per directory, its limits, and what a
//! directory that isn't a healthy store leads to.

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use vlie_store::{
    LeaseKind, STORE_FORMAT_VERSION, Store, StoreError, StoreOptions, Table, clear, compact,
    inspect,
};

use crate::support::{
    LONG, events, format_dir, is_open, page_size, payload, peer, raw, small, store,
};

#[test]
fn the_same_directory_opens_one_store() {
    let (dir, store) = store();
    let again = Store::shared(dir.path()).unwrap();
    assert!(Arc::ptr_eq(&store, &again));
    let other = tempfile::tempdir().unwrap();
    assert!(!Arc::ptr_eq(&store, &small().open(other.path()).unwrap()));
    assert_eq!(
        format!("{store:?}"),
        format!(
            "Store {{ path: {:?} }}",
            format_dir(dir.path()).canonicalize().unwrap()
        )
    );
}

/// Another path to the directory is no second environment, which LMDB could
/// not open in one process.
#[cfg(unix)]
#[test]
fn a_link_to_the_directory_opens_the_same_store() {
    let (dir, store) = store();
    let links = tempfile::tempdir().unwrap();
    let link = links.path().join("link");
    std::os::unix::fs::symlink(dir.path(), &link).unwrap();
    assert!(Arc::ptr_eq(&store, &Store::shared(&link).unwrap()));
    assert!(is_open(&link));
}

/// The wait and the step size bound what one build makes its peers wait for,
/// so the shipped ones are part of how builds share a store.
#[test]
fn the_shipped_limits_bound_a_wait_and_a_step() {
    let shipped = StoreOptions::default();
    assert_eq!(shipped.writer_wait, Duration::from_secs(2));
    assert_eq!(shipped.reclaim_batch, 4096);
    assert_eq!(shipped.map_size, 1 << 30);
    assert_eq!(shipped.max_map_size, usize::MAX);
}

/// Invalid limits fail before creating either a store or the group folder.
#[test]
fn invalid_limits_never_touch_the_store_directory() {
    let (parent, checkout_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let checkout = vlie_store::Checkout::new(checkout_dir.path());
    let direct = parent.path().join("direct");
    let group = parent.path().join("a".repeat(64));
    let salted = group.join("b".repeat(16));
    let valid = small();
    let invalid = [
        StoreOptions {
            writer_wait: Duration::MAX,
            ..valid
        },
        StoreOptions {
            map_size: 0,
            ..valid
        },
        StoreOptions {
            map_size: page_size(),
            ..valid
        },
        StoreOptions {
            map_size: valid.map_size + 1,
            ..valid
        },
        StoreOptions {
            map_size: usize::MAX,
            ..valid
        },
        StoreOptions {
            max_map_size: valid.map_size - 1,
            ..valid
        },
        StoreOptions {
            reclaim_batch: 0,
            ..valid
        },
        StoreOptions {
            reclaim_batch: usize::MAX,
            ..valid
        },
    ];
    for options in invalid {
        let invalid_input = |error| matches!(error, StoreError::Io(error) if error.kind() == std::io::ErrorKind::InvalidInput);
        assert!(
            invalid_input(options.open(&direct).unwrap_err()),
            "{options:?}"
        );
        assert!(
            invalid_input(options.open_worktree(&salted, &checkout).unwrap_err()),
            "{options:?}"
        );
        assert!(!direct.exists());
        assert!(!group.exists());
    }
    let options = StoreOptions {
        writer_wait: Duration::ZERO,
        reclaim_batch: 1,
        ..valid
    };
    let live = options.open(&direct).unwrap();
    assert!(options.open_worktree(&salted, &checkout).is_ok());
    let reopened = StoreOptions {
        writer_wait: Duration::MAX,
        ..options
    };
    assert!(reopened.open(&direct).is_err());
    assert!(!live.is_corrupt());
}

/// The limits belong to the live handle. A later opening gets that handle with
/// the limits it has, and a fresh one brings its own.
#[test]
fn a_live_store_keeps_the_limits_it_was_opened_with() {
    let dir = tempfile::tempdir().unwrap();
    let capped = StoreOptions {
        max_map_size: small().map_size,
        ..small()
    };
    let fill = |store: &Store| store.write(|w| w.put_raw(Table::Stubs, b"k", &vec![1; 1 << 20]));
    let store = capped.open(dir.path()).unwrap();
    let again = Store::shared(dir.path()).unwrap();
    assert!(fill(&again).is_err(), "the cap of the live handle holds");
    drop((store, again));
    fill(&Store::shared(dir.path()).unwrap()).unwrap();
}

/// A build finds the store of another build by these names, and locks it by
/// these files.
#[test]
fn an_open_store_has_the_files_and_records_of_its_format() {
    let (dir, store) = store();
    assert_eq!(STORE_FORMAT_VERSION, 4);
    assert_eq!(format_dir(dir.path()), dir.path().join("format-4"));
    let mut names: Vec<_> = std::fs::read_dir(format_dir(dir.path()))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "data.mdb",
            "lock.mdb",
            "publishers",
            "recovery.lock",
            "turnstile.lock",
            "waiters.lock",
            "writer.lock",
        ]
    );
    drop(store);
    raw::edit(dir.path(), |records| {
        assert_eq!(
            records.get("meta", b"format"),
            Some(4u32.to_le_bytes().to_vec())
        );
        let writer = records.get("meta", b"writer").unwrap();
        assert_eq!(writer, env!("CARGO_PKG_VERSION").as_bytes());
    });
}

/// A slow operation on one canonical directory must leave other directories
/// available for opens and inspection, and make its own directory's callers
/// wait for the handle it opens.
#[test]
fn a_slow_opening_holds_up_its_own_directory_alone() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let (opening, opened) = mpsc::channel();
    let (release, permit) = mpsc::channel::<()>();
    let permit = parking_lot::Mutex::new(permit);
    std::thread::scope(|scope| {
        let path = dir.path();
        let opener = scope.spawn(move || {
            let _watch = events::watch("vlie_store::registry", move |_| {
                opening.send(()).unwrap();
                permit.lock().recv().unwrap();
            });
            small().open(path).unwrap()
        });
        opened.recv_timeout(LONG).unwrap();

        small().open(other.path()).unwrap();
        assert!(format_dir(other.path()).is_dir());
        assert!(!inspect(other.path()).unwrap().missing);

        let (waited, waiting) = mpsc::channel();
        let waiter = scope.spawn(move || {
            let store = small().open(path).unwrap();
            waited.send(()).unwrap();
            store
        });
        assert!(
            waiting.recv_timeout(Duration::from_millis(50)).is_err(),
            "a second environment opened beside the first"
        );
        release.send(()).unwrap();
        let store = opener.join().unwrap();
        assert!(Arc::ptr_eq(&store, &waiter.join().unwrap()));
    });
}

/// Maintenance asked for while the store opens waits, and then finds it in
/// use.
#[test]
fn maintenance_waits_for_an_opening_to_end() {
    type Maintain = fn(&Path) -> Result<(), StoreError>;
    let maintain: [(Maintain, bool); 3] = [
        (
            |dir| inspect(dir).map(|status| assert!(!status.missing)),
            true,
        ),
        (|dir| compact(dir).map(drop), false),
        (clear, false),
    ];
    for (maintain, allowed) in maintain {
        let (dir, store) = store();
        drop(store);
        let (opening, opened) = mpsc::channel();
        let (release, permit) = mpsc::channel::<()>();
        let permit = parking_lot::Mutex::new(permit);
        std::thread::scope(|scope| {
            let path = dir.path();
            let opener = scope.spawn(move || {
                let _watch = events::watch("vlie_store::registry", move |_| {
                    opening.send(()).unwrap();
                    permit.lock().recv().unwrap();
                });
                small().open(path).unwrap()
            });
            opened.recv_timeout(LONG).unwrap();
            let (done, result) = mpsc::channel();
            scope.spawn(move || done.send(maintain(path)).unwrap());
            assert!(result.recv_timeout(Duration::from_millis(30)).is_err());
            release.send(()).unwrap();
            let _store = opener.join().unwrap();
            match result.recv_timeout(LONG).unwrap() {
                Ok(()) => assert!(allowed),
                Err(StoreError::ReadOnly { holder }) => {
                    assert!(!allowed);
                    assert_eq!(holder, std::process::id().to_string());
                }
                Err(error) => panic!("{error}"),
            }
        });
    }
}

#[test]
fn concurrent_last_drop_reopen_and_inspect_never_deadlock_or_duplicate() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let initial = Store::open_lease(path, LeaseKind::Session).unwrap();
    initial
        .store()
        .write(|w| w.put(Table::ItemTree, b"seed", &7u32))
        .unwrap();
    drop(initial);

    for round in 0..24u32 {
        let lease = Store::open_lease(path, LeaseKind::Session).unwrap();
        let barrier = std::sync::Barrier::new(3);
        std::thread::scope(|scope| {
            let opener = scope.spawn(|| {
                barrier.wait();
                let reopened = Store::open_lease(path, LeaseKind::Session).unwrap();
                let seed = reopened.store().get::<u32>(Table::ItemTree, b"seed");
                assert_eq!(seed, Some(7));
                reopened
                    .store()
                    .write(|w| w.put(Table::ItemTree, b"round", &round))
                    .unwrap();
                reopened
            });
            let inspector = scope.spawn(|| {
                barrier.wait();
                match inspect(path) {
                    Ok(status) => {
                        assert!(!status.missing);
                        assert!(!status.corrupt);
                    }
                    // Concurrent opener write legitimately holds `writer.lock`.
                    Err(StoreError::ReadOnly { .. }) => {}
                    Err(other) => {
                        panic!("unexpected inspect error during concurrent reopen: {other}")
                    }
                }
            });
            barrier.wait();
            // Race the last drop against concurrent reopen and inspect.
            drop(lease);
            let reopened = opener.join().unwrap();
            inspector.join().unwrap();
            assert_eq!(
                reopened.store().get::<u32>(Table::ItemTree, b"round"),
                Some(round)
            );
            drop(reopened);
        });
        assert!(!is_open(path));
    }
}

/// The tables exist in a store that opened once, so a peer's write delays no
/// later opening. It runs read-only until a write finds the lock free.
#[test]
fn a_store_with_its_tables_opens_read_only_beside_a_peers_write() {
    let (dir, store) = store();
    store
        .write(|w| w.put_raw(Table::Stubs, b"k", b"1"))
        .unwrap();
    let path = format_dir(dir.path());
    drop(store);

    let writer = peer::hold(&path, "writer.lock");
    let store = small().open(dir.path()).unwrap();
    assert!(store.is_read_only());
    assert_eq!(payload(&store, Table::Stubs, b"k"), Some(b"1".to_vec()));
    drop(writer);
    store
        .write(|w| w.put_raw(Table::Stubs, b"k", b"2"))
        .unwrap();
    assert!(!store.is_read_only());
}

/// A new store needs a write to exist, so its opening fails when a peer holds
/// the write lock for the whole wait, names the peer, and succeeds later. One
/// missing table makes a store new in that sense.
#[test]
fn a_store_without_its_tables_waits_for_the_write_lock() {
    for partly in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = format_dir(dir.path());
        std::fs::create_dir(&path).unwrap();
        if partly {
            raw::create_table(&path, "meta");
        }
        let writer = peer::hold(&path, "writer.lock");
        std::fs::write(path.join("writer.lock"), "4242\n").unwrap();
        let refused = small().open(dir.path());
        assert!(
            matches!(&refused, Err(StoreError::ReadOnly { holder }) if holder == "4242"),
            "{refused:?}"
        );
        assert!(!is_open(dir.path()));
        drop(writer);
        let store = small().open(dir.path()).unwrap();
        for table in Table::ALL {
            assert_eq!(payload(&store, table, b"k"), None);
        }
        assert!(!store.is_read_only());
    }
}

/// Creating the tables may need more than the first map, which grows as a
/// write's does, up to the largest one.
#[test]
fn a_map_too_small_for_the_tables_grows_while_they_are_created() {
    let tiny = StoreOptions {
        map_size: 2 * page_size(),
        ..small()
    };
    let dir = tempfile::tempdir().unwrap();
    let store = tiny.open(dir.path()).unwrap();
    store
        .write(|w| w.put_raw(Table::Stubs, b"k", b"1"))
        .unwrap();
    assert_eq!(payload(&store, Table::Stubs, b"k"), Some(b"1".to_vec()));

    let dir = tempfile::tempdir().unwrap();
    let capped = StoreOptions {
        max_map_size: tiny.map_size,
        ..tiny
    };
    let refused = capped.open(dir.path());
    assert!(
        matches!(
            refused,
            Err(StoreError::Lmdb(heed::Error::Mdb(heed::MdbError::MapFull)))
        ),
        "{refused:?}"
    );
    assert!(!is_open(dir.path()));
    small().open(dir.path()).unwrap();
}

/// A file where the store needs a directory, or the other way around, fails
/// the opening as an input and output error and leaves no handle behind. The
/// next opening after it is gone works.
#[test]
fn an_unusable_path_fails_the_opening_and_leaves_no_handle() {
    for name in [
        "recovery.lock",
        "writer.lock",
        "turnstile.lock",
        "waiters.lock",
        "publishers",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = format_dir(dir.path());
        std::fs::create_dir(&path).unwrap();
        let unusable = path.join(name);
        if name == "publishers" {
            std::fs::write(&unusable, b"").unwrap();
        } else {
            std::fs::create_dir(&unusable).unwrap();
        }
        let refused = small().open(dir.path());
        assert!(
            matches!(refused, Err(StoreError::Io(_))),
            "{name}: {refused:?}"
        );
        assert!(!is_open(dir.path()));
        if name == "publishers" {
            std::fs::remove_file(&unusable).unwrap();
        } else {
            std::fs::remove_dir(&unusable).unwrap();
        }
        small().open(dir.path()).unwrap();
    }

    let file = tempfile::NamedTempFile::new().unwrap();
    let refused = small().open(file.path());
    assert!(matches!(refused, Err(StoreError::Io(_))), "{refused:?}");
}

/// Recovery replaces files, so it waits until no live environment uses them.
#[test]
fn a_store_in_use_by_a_peer_is_not_rebuilt_under_it() {
    let (dir, store) = store();
    store
        .write(|w| w.put_raw(Table::Stubs, b"k", b"1"))
        .unwrap();
    let path = format_dir(dir.path());
    drop(store);
    std::fs::write(path.join("corrupt"), b"1").unwrap();
    let before = std::fs::read(path.join("data.mdb")).unwrap();

    let peer = peer::lock_file(&path, "recovery.lock");
    peer.try_lock_shared().unwrap();
    assert!(matches!(small().open(dir.path()), Err(StoreError::Io(_))));
    assert_eq!(std::fs::read(path.join("data.mdb")).unwrap(), before);
    assert!(path.join("corrupt").exists());

    drop(peer);
    let store = small().open(dir.path()).unwrap();
    assert_eq!(payload(&store, Table::Stubs, b"k"), None);
    assert!(!path.join("corrupt").exists());
}

/// A peer that recovers the store holds its lock exclusively, which fails an
/// opening at once.
#[test]
fn a_store_a_peer_recovers_is_not_opened() {
    let dir = tempfile::tempdir().unwrap();
    let path = format_dir(dir.path());
    std::fs::create_dir(&path).unwrap();
    let recovering = peer::hold(&path, "recovery.lock");
    assert!(Store::open_lease(dir.path(), LeaseKind::Session).is_err());
    drop(recovering);
    assert!(!is_open(dir.path()));
    Store::open_lease(dir.path(), LeaseKind::Session).unwrap();
}

/// A file that recovery can't remove leaves the store marked, so no build
/// reads what is left.
#[test]
fn a_recovery_that_fails_leaves_the_store_marked() {
    let dir = tempfile::tempdir().unwrap();
    let path = format_dir(dir.path());
    std::fs::create_dir_all(path.join("data.mdb")).unwrap();
    std::fs::write(path.join("corrupt"), b"1").unwrap();
    for _ in 0..2 {
        assert!(matches!(small().open(dir.path()), Err(StoreError::Io(_))));
        assert!(path.join("corrupt").exists());
    }
    std::fs::remove_dir(path.join("data.mdb")).unwrap();
    small().open(dir.path()).unwrap();
    assert!(!path.join("corrupt").exists());
}

/// Cut the data file of a closed store to `length` bytes, open it, and return
/// what the opening said.
fn open_cut_to(length: impl FnOnce(u64) -> u64) -> (tempfile::TempDir, StoreError) {
    let (dir, store) = store();
    store
        .write(|w| w.put_raw(Table::Stubs, b"k", &[7; 20_000]))
        .unwrap();
    let data = format_dir(dir.path()).join("data.mdb");
    drop(store);
    let file = std::fs::OpenOptions::new().write(true).open(&data).unwrap();
    file.set_len(length(file.metadata().unwrap().len()))
        .unwrap();
    let error = small().open(dir.path()).unwrap_err();
    assert!(!is_open(dir.path()));
    (dir, error)
}

/// A damaged header and a data file shorter than its latest commit fail the
/// opening that finds them, and the next one starts a new store.
#[test]
fn a_damaged_data_file_is_rebuilt_by_the_next_opening() {
    let header = |bytes: &[u8]| {
        let dir = tempfile::tempdir().unwrap();
        let path = format_dir(dir.path());
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("data.mdb"), bytes).unwrap();
        let error = small().open(dir.path()).unwrap_err();
        (dir, error)
    };
    for (what, (dir, error)) in [
        ("a foreign header", header(b"not an lmdb header")),
        ("a foreign page", header(&vec![7; 2 * page_size()])),
        ("a cut header", open_cut_to(|_| 100)),
        ("no table pages", open_cut_to(|_| 2 * page_size() as u64)),
        (
            "a lost last page",
            open_cut_to(|length| length - page_size() as u64),
        ),
        ("a cut last page", open_cut_to(|length| length - 1)),
    ] {
        assert!(
            matches!(
                error,
                StoreError::Corrupt { table: "data.mdb" }
                    | StoreError::Lmdb(heed::Error::Mdb(
                        heed::MdbError::Invalid | heed::MdbError::Corrupted
                    ))
            ),
            "{what}: {error:?}"
        );
        assert!(format_dir(dir.path()).join("corrupt").exists(), "{what}");
        let store = small().open(dir.path()).unwrap();
        assert!(!format_dir(dir.path()).join("corrupt").exists(), "{what}");
        assert_eq!(payload(&store, Table::Stubs, b"k"), None, "{what}");
        store
            .write(|w| w.put_raw(Table::Stubs, b"k", b"2"))
            .unwrap();
        assert_eq!(payload(&store, Table::Stubs, b"k"), Some(b"2".to_vec()));
    }
}

/// Zero every page of a closed store in turn. Whatever the page held, the next
/// use finds what was stored or sets the store aside, and a store set aside is
/// rebuilt. None stays damaged and in use.
#[test]
fn a_store_with_an_overwritten_page_is_read_right_or_rebuilt() {
    let dir = tempfile::tempdir().unwrap();
    let data = format_dir(dir.path()).join("data.mdb");
    let value = vec![5; 2 * page_size()];
    let key = |index: u32| index.to_be_bytes();
    let fill = |store: &Store| {
        store
            .write(|w| {
                (0..60).try_for_each(|index| w.put_raw(Table::Stubs, &key(index), &[1; 200]))?;
                w.put_raw(Table::Usage, b"long", &value)
            })
            .unwrap();
        // Leaves a list of free pages behind.
        store
            .write(|w| w.put_raw(Table::Stubs, &key(0), &[1; 200]))
            .unwrap();
    };
    fill(&small().open(dir.path()).unwrap());
    let whole = std::fs::read(&data).unwrap();
    let mut rebuilt = 0;
    for page in 0..whole.len() / page_size() {
        let mut damaged = whole.clone();
        damaged[page * page_size()..][..page_size()].fill(0);
        std::fs::write(&data, damaged).unwrap();
        let sound = small().open(dir.path()).is_ok_and(|store| {
            let found = (0..60).all(|index| {
                payload(&store, Table::Stubs, &key(index)).is_some_and(|read| read == [1; 200])
            }) && payload(&store, Table::Usage, b"long").as_ref() == Some(&value);
            let written = store.write(|w| w.put_raw(Table::Stubs, b"new", &value));
            assert_eq!(found && written.is_ok(), !store.is_corrupt(), "page {page}");
            found && written.is_ok()
        });
        if !sound {
            rebuilt += 1;
            let store = small().open(dir.path()).unwrap();
            assert_eq!(payload(&store, Table::Stubs, &key(0)), None, "page {page}");
            fill(&store);
        }
    }
    assert!(rebuilt > 5, "{rebuilt} pages were missed");
}
