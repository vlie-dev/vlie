// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Who keeps an environment open, and that nothing else does.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use vlie_store::{Checkout, LeaseKind, Store, StoreError, Table};

use crate::support::{events, format_dir, is_open};

/// Each lease keeps the environment open by itself, and so does each copy.
#[test]
fn every_kind_of_lease_and_its_copies_keep_the_store_open() {
    let dir = tempfile::tempdir().unwrap();
    for kind in [LeaseKind::Session, LeaseKind::Worktree] {
        let session = Store::open_lease(dir.path(), kind).unwrap();
        let store = Arc::downgrade(session.store());
        let copy = session.clone();
        assert!(Arc::ptr_eq(session.store(), copy.store()));
        assert!(format!("{session:?}").contains(&format!("kind: {kind:?}")));
        assert!(format!("{copy:?}").contains(&format!("kind: {kind:?}")));
        let reader = copy.reader();
        drop((session, copy));
        let second = reader.clone();
        assert!(Arc::ptr_eq(reader.store(), second.store()));
        drop(reader);
        let owned = Arc::clone(second.store()).into_lease(kind);
        drop(second);
        assert!(format!("{owned:?}").contains(&format!("kind: {kind:?}")));
        assert!(Arc::ptr_eq(owned.store(), &store.upgrade().unwrap()));
        let publisher = owned.publisher().unwrap();
        drop(owned);
        assert!(Arc::ptr_eq(publisher.store(), &store.upgrade().unwrap()));
        assert!(is_open(dir.path()));
        drop(publisher);
        assert!(store.upgrade().is_none(), "the last lease is gone");
        assert!(!is_open(dir.path()));
    }
}

/// A finished read gives its slot back while its thread is still alive.
#[test]
fn sequential_reads_on_different_threads_reuse_one_reader_slot() {
    let (_dir, store) = crate::support::store();
    store
        .write(|w| w.put(Table::ItemTree, b"key", &42u32))
        .unwrap();
    let (_watch, slots) = events::observe("vlie_store::reader", "reader_slots");
    let read = || assert_eq!(store.get::<u32>(Table::ItemTree, b"key"), Some(42));
    read();
    let dispatch = tracing::dispatcher::get_default(Clone::clone);
    // The first thread stays alive throughout the second read. LMDB
    // reports the high-water mark, so even a short-lived second slot
    // would still be visible after the worker finishes.
    std::thread::scope(|scope| {
        scope.spawn(|| tracing::dispatcher::with_default(&dispatch, read));
    });
    assert_eq!(slots.load(Ordering::Relaxed), 1);
}

#[test]
fn worktree_and_configuration_churn_keeps_open_environments_bounded_by_live_leases() {
    let cache = tempfile::tempdir().unwrap();
    let worktrees = tempfile::tempdir().unwrap();
    let group = cache.path().join(format!("{:064x}", 0x1234_5678u64));
    let mut retired = Vec::new();

    // Keep one anchor worktree open while churning 16 distinct worktrees and
    // configuration salts.
    let anchor_root = worktrees.path().join("anchor");
    std::fs::create_dir(&anchor_root).unwrap();
    let anchor_checkout = Checkout::new(&anchor_root);
    let anchor_dir = group.join(format!("{:016x}", 0u64));
    let anchor_lease = Store::open_worktree(&anchor_dir, &anchor_checkout).unwrap();
    assert!(format!("{anchor_lease:?}").contains("kind: Worktree"));
    assert_eq!(Arc::strong_count(anchor_lease.store()), 1);

    for step in 1..=16u64 {
        let wt_root = worktrees.path().join(format!("wt-{step}"));
        std::fs::create_dir(&wt_root).unwrap();
        let checkout = Checkout::new(&wt_root);
        let salted = group.join(format!("{step:016x}"));
        let lease = Store::open_worktree(&salted, &checkout).unwrap();
        lease
            .store()
            .write(|w| w.put(Table::ItemTree, &step.to_be_bytes(), &step))
            .unwrap();
        let weak = Arc::downgrade(lease.store());
        assert!(is_open(&anchor_dir));
        assert!(is_open(&salted));
        drop(lease);
        assert!(
            weak.upgrade().is_none(),
            "idle environment for step {step} must retire once its lease drops"
        );
        assert!(!is_open(&salted));
        retired.push(weak);
    }

    assert!(retired.iter().all(|weak| weak.upgrade().is_none()));
    // Re-opening anchor prunes the older salted directories in the same process
    // because retired handles released their OS recovery leases.
    for salt in 100..=104u64 {
        let salted = group.join(format!("{salt:016x}"));
        let lease = Store::open_worktree(&salted, &anchor_checkout).unwrap();
        drop(lease);
        assert!(!is_open(&salted));
    }
    assert!(
        !group.join(format!("{:016x}", 100u64)).exists(),
        "retired salted store should be pruned once its recovery lease is released"
    );
    let anchor_weak = Arc::downgrade(anchor_lease.store());
    drop(anchor_lease);
    assert!(anchor_weak.upgrade().is_none());
    assert!(!is_open(&anchor_dir));
}

#[test]
fn concurrent_live_readers_and_other_format_versions_survive_idle_handle_retirement() {
    let base = tempfile::tempdir().unwrap();
    let active_dir = base.path().join("active");

    // Open a real live LMDB environment in an alternate store format directory
    // beside the current format to verify different format versions coexist.
    let other_format = active_dir.join("format-999");
    std::fs::create_dir_all(&other_format).unwrap();
    let other_env = {
        let mut opts = heed::EnvOpenOptions::new();
        opts.map_size(1 << 20).max_dbs(2);
        // SAFETY: isolated test directory with no concurrent recovery.
        unsafe { opts.open(&other_format).unwrap() }
    };
    let wtxn = other_env.write_txn().unwrap();
    let heed::CommitOrAbort::Commit(other_db) = other_env
        .create_databases_and_commit(wtxn, |opener, txn| {
            let db = opener
                .database_options()
                .types::<heed::types::Bytes, heed::types::Bytes>()
                .name("other")
                .create(txn)?;
            db.put(txn, b"ver", b"format-999-live")?;
            Ok::<_, heed::Error>(heed::CommitOrAbort::<_, ()>::Commit(db))
        })
        .unwrap()
    else {
        unreachable!()
    };

    let session = Store::open_lease(&active_dir, LeaseKind::Session).unwrap();
    session
        .store()
        .write(|w| w.put(Table::ItemTree, b"live", &42u32))
        .unwrap();
    let reader_a = session.reader();
    let reader_b = Store::shared(&active_dir).unwrap().reader_lease();
    assert!(format!("{session:?}").contains("kind: Session"));
    assert!(Arc::ptr_eq(session.store(), reader_a.store()));
    assert!(Arc::ptr_eq(session.store(), reader_b.store()));
    assert_eq!(Arc::strong_count(session.store()), 3);

    let active_weak = Arc::downgrade(session.store());
    // Dropping the session lease leaves concurrent readers valid.
    drop(session);
    assert!(active_weak.upgrade().is_some());

    struct StopGuard<'a>(&'a AtomicBool);
    impl Drop for StopGuard<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }

    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let _stop_on_exit = StopGuard(&stop);
        let r1 = scope.spawn(|| {
            while !stop.load(Ordering::Acquire) {
                assert_eq!(
                    reader_a.store().get::<u32>(Table::ItemTree, b"live"),
                    Some(42)
                );
            }
        });
        let r2 = scope.spawn(|| {
            while !stop.load(Ordering::Acquire) {
                assert_eq!(
                    reader_b.store().get::<u32>(Table::ItemTree, b"live"),
                    Some(42)
                );
            }
        });
        let r_other = scope.spawn(|| {
            while !stop.load(Ordering::Acquire) {
                let rtxn = other_env.read_txn().unwrap();
                assert_eq!(
                    other_db.get(&rtxn, b"ver").unwrap(),
                    Some(&b"format-999-live"[..])
                );
            }
        });

        for i in 0..12u32 {
            let idle_dir = base.path().join(format!("idle-{i}"));
            let idle = Store::open_lease(&idle_dir, LeaseKind::Session).unwrap();
            idle.store()
                .write(|w| w.put(Table::ItemTree, b"k", &i))
                .unwrap();
            let weak = Arc::downgrade(idle.store());
            drop(idle);
            assert!(weak.upgrade().is_none());
            assert!(!is_open(&idle_dir));
        }
        assert!(is_open(&active_dir));
        stop.store(true, Ordering::Release);
        r1.join().unwrap();
        r2.join().unwrap();
        r_other.join().unwrap();
    });

    let rtxn = other_env.read_txn().unwrap();
    assert_eq!(
        other_db.get(&rtxn, b"ver").unwrap(),
        Some(&b"format-999-live"[..])
    );
    drop(rtxn);
    drop(other_env);

    drop(reader_a);
    assert!(active_weak.upgrade().is_some());
    drop(reader_b);
    assert!(active_weak.upgrade().is_none());
    assert!(!is_open(&active_dir));
}

#[test]
fn failed_open_and_failed_write_leave_no_lease_behind() {
    let base = tempfile::tempdir().unwrap();

    // 1. Failed open due to exclusive recovery lock held by another holder.
    let locked_dir = base.path().join("locked");
    let locked_format = format_dir(&locked_dir);
    std::fs::create_dir_all(&locked_format).unwrap();
    let exclusive = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(locked_format.join("recovery.lock"))
        .unwrap();
    exclusive.try_lock().unwrap();
    assert!(Store::open_lease(&locked_dir, LeaseKind::Session).is_err());
    drop(exclusive);
    assert!(!is_open(&locked_dir));

    // 2. Failed open due to corrupt LMDB header leaves no lease or registry entry.
    let corrupt_dir = base.path().join("corrupt");
    let corrupt_format = format_dir(&corrupt_dir);
    std::fs::create_dir_all(&corrupt_format).unwrap();
    std::fs::write(corrupt_format.join("data.mdb"), b"not an lmdb header").unwrap();
    assert!(Store::open_lease(&corrupt_dir, LeaseKind::Session).is_err());
    assert!(!is_open(&corrupt_dir));
    // The next open recovers cleanly.
    let recovered = Store::open_lease(&corrupt_dir, LeaseKind::Session).unwrap();
    let recovered_weak = Arc::downgrade(recovered.store());
    assert!(is_open(&corrupt_dir));
    drop(recovered);
    assert!(recovered_weak.upgrade().is_none());
    assert!(!is_open(&corrupt_dir));

    // 3. Failed write, failed publisher commit, and foreign publisher lease
    //    leave no lease behind.
    let writable_dir = base.path().join("writable");
    let lease = Store::open_lease(&writable_dir, LeaseKind::Session).unwrap();
    let publisher = lease.publisher().unwrap();
    assert!(Arc::ptr_eq(lease.store(), publisher.store()));
    assert_eq!(Arc::strong_count(lease.store()), 2);
    let failed: Result<(), StoreError> =
        publisher.publish(|_| Err(StoreError::Encoding("injected write failure".into())));
    assert!(matches!(failed, Err(StoreError::Encoding(_))));
    assert_eq!(Arc::strong_count(lease.store()), 1);

    let other_dir = base.path().join("other");
    let other_lease = Store::open_lease(&other_dir, LeaseKind::Session).unwrap();
    let foreign_pub = other_lease.publisher().unwrap();
    assert!(Arc::ptr_eq(other_lease.store(), foreign_pub.store()));
    assert_eq!(Arc::strong_count(other_lease.store()), 2);
    let mismatch = lease
        .store()
        .publish_with_leases(vec![foreign_pub], |_| Ok(()));
    assert!(matches!(mismatch, Err(StoreError::Encoding(_))));
    assert_eq!(
        Arc::strong_count(other_lease.store()),
        1,
        "rejected foreign publisher lease must still be dropped cleanly"
    );
    drop(other_lease);

    let weak = Arc::downgrade(lease.store());
    drop(lease);
    assert!(weak.upgrade().is_none());
    assert!(!is_open(&writable_dir));
}
