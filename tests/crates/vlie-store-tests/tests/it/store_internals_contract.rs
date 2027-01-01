// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of one store in one process.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use vlie_store::test_utils::{PublisherRegistry, encode_seq_record, is_publisher_lease_file};
use vlie_store::*;

const INITIAL_MAP_SIZE: usize = 1 << 20;

fn store() -> (tempfile::TempDir, Arc<Store>) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::shared_with_map_size_for_test(dir.path(), INITIAL_MAP_SIZE).unwrap();
    (dir, store)
}

#[test]
fn sequential_reads_on_different_threads_reuse_one_reader_slot() {
    let (_dir, store) = store();
    store
        .write(|w| w.put(Table::ItemTree, b"key", &42u32))
        .unwrap();
    let (_observer, slots) =
        super::store_observations::observe("vlie_store::reader", "reader_slots");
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
fn review_map_growth_fails_when_capacity_cannot_double() {
    assert_eq!(doubled_map_size(1024).unwrap(), 2048);
    assert!(matches!(
        doubled_map_size(usize::MAX),
        Err(StoreError::Lmdb(heed::Error::Mdb(heed::MdbError::MapFull)))
    ));
}

/// A slow operation on one canonical directory must leave other directories
/// available for opens and inspection.
#[test]
fn review_store_open_is_independent_of_another_directory() {
    use std::sync::mpsc::{self, Receiver, Sender};
    use tracing_subscriber::prelude::*;

    struct HoldOpen {
        ready: Sender<()>,
        release: parking_lot::Mutex<Receiver<()>>,
    }
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for HoldOpen {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _: tracing_subscriber::layer::Context<'_, S>,
        ) {
            if event.metadata().target() == "vlie_store::registry" {
                self.ready.send(()).unwrap();
                self.release.lock().recv().unwrap();
            }
        }
    }
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let (ready, opened) = mpsc::channel();
    let (release, permit) = mpsc::channel();
    let opening = std::thread::spawn(move || {
        let subscriber = tracing_subscriber::registry().with(HoldOpen {
            ready,
            release: parking_lot::Mutex::new(permit),
        });
        tracing::subscriber::with_default(subscriber, || Store::shared(first.path()).unwrap());
    });
    opened.recv_timeout(Duration::from_secs(30)).unwrap();
    let (tx, rx) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let store = Store::shared(second.path()).unwrap();
        tx.send(store.path().is_dir()).unwrap();
    });
    let other_opened = rx.recv_timeout(Duration::from_secs(30));
    release.send(()).unwrap();
    opening.join().unwrap();
    thread.join().unwrap();
    assert!(other_opened.unwrap());
}

/// A malformed version marker may never be used as a table-wide prefix.
#[test]
fn review_malformed_version_record_quarantines_store_before_pruning() {
    let (_dir, store) = store();
    for version in 1..=4 {
        store.use_table_version(Table::Stubs, version).unwrap();
        store
            .write(|w| w.put(Table::Stubs, b"entry", &version))
            .unwrap();
    }
    let prefix = format!("{META_USED}{}:", Table::Stubs.name());
    store
        .write(|w| {
            store
                .test_meta()
                .put(w.test_txn(), prefix.as_bytes(), &0u64.to_le_bytes())?;
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        store.use_table_version(Table::Stubs, 5),
        Err(StoreError::Corrupt { .. })
    ));
    assert!(store.is_corrupt());
}

/// A malformed timestamp is corruption even when its version suffix is valid.
#[test]
fn malformed_version_timestamp_quarantines_store_before_pruning() {
    for value in [vec![], vec![0; 7], vec![0; 9]] {
        let (_dir, store) = store();
        for version in 1..=4u32 {
            store.use_table_version(Table::Stubs, version).unwrap();
            store
                .write(|w| w.put(Table::Stubs, b"entry", &version))
                .unwrap();
        }
        let prefix = format!("{META_USED}{}:", Table::Stubs.name());
        let key = [prefix.as_bytes(), &1u32.to_be_bytes()].concat();
        store
            .write(|w| {
                store.test_meta().put(w.test_txn(), &key, &value)?;
                Ok(())
            })
            .unwrap();
        assert!(
            matches!(
                store.use_table_version(Table::Stubs, 5),
                Err(StoreError::Corrupt { table: "meta" })
            ),
            "timestamp length {}",
            value.len()
        );
        assert!(store.is_corrupt(), "timestamp length {}", value.len());
    }
}

/// Live inspection must report malformed metadata as corruption, without
/// publishing partial table counts or version timestamps.
#[test]
fn inspect_reports_malformed_version_metadata_as_corrupt() {
    for (suffix, value) in [
        (vec![], 0u64.to_le_bytes().to_vec()),
        (1u32.to_be_bytes().to_vec(), vec![0; 7]),
    ] {
        let (dir, store) = store();
        store.use_table_version(Table::Stubs, 1).unwrap();
        store
            .write(|w| w.put(Table::Stubs, b"entry", &1u32))
            .unwrap();
        let prefix = format!("{META_USED}{}:", Table::Stubs.name());
        let key = [prefix.as_bytes(), &suffix].concat();
        store
            .write(|w| {
                store.test_meta().put(w.test_txn(), &key, &value)?;
                Ok(())
            })
            .unwrap();
        let status = inspect(dir.path()).unwrap();
        assert!(
            status.corrupt,
            "suffix length {}, timestamp length {}",
            suffix.len(),
            value.len()
        );
        assert!(
            status.tables.is_empty(),
            "suffix length {}, timestamp length {}",
            suffix.len(),
            value.len()
        );
        assert!(
            status.writer_version.is_none() && status.last_compaction.is_none(),
            "suffix length {}, timestamp length {}",
            suffix.len(),
            value.len()
        );
        assert!(
            store.is_corrupt(),
            "suffix length {}, timestamp length {}",
            suffix.len(),
            value.len()
        );
    }
}

#[test]
fn compaction_prunes_obsolete_versions_without_discarding_current_entries() {
    let (_dir, store) = store();
    // Simulate records left by declarations that could not run maintenance.
    for version in 1..=5u32 {
        store.test_select_version(Table::Stubs, version);
        let mut used = format!("{META_USED}{}:", Table::Stubs.name()).into_bytes();
        used.extend_from_slice(&version.to_be_bytes());
        store
            .write(|writer| {
                store.test_meta().put(
                    writer.test_txn(),
                    &used,
                    &u64::from(version).to_le_bytes(),
                )?;
                writer.put(Table::Stubs, b"k", &version)
            })
            .unwrap();
    }
    store.compact().unwrap();
    assert_eq!(store.get::<u32>(Table::Stubs, b"k"), Some(5));
    store.test_select_version(Table::Stubs, 1);
    assert_eq!(store.get::<u32>(Table::Stubs, b"k"), None);
    store.test_select_version(Table::Stubs, 2);
    assert_eq!(store.get::<u32>(Table::Stubs, b"k"), Some(2));
}

#[test]
fn a_write_larger_than_the_map_grows_it() {
    let (_dir, store) = store();
    let (_observer, map_size) =
        super::store_observations::observe("vlie_store::mapping", "map_size");
    let chunk = vec![0xA5u8; 512 * 1024];
    for i in 0u32..8 {
        store
            .write(|w| w.put_raw(Table::Stubs, &i.to_le_bytes(), &chunk))
            .unwrap();
    }
    let grown = map_size.load(Ordering::Relaxed);
    assert!(grown != u64::MAX && grown > INITIAL_MAP_SIZE as u64);
    assert_eq!(
        store.get_with(Table::Stubs, &7u32.to_le_bytes(), |b| b.len()),
        Some(chunk.len())
    );
}

#[test]
fn maintenance_reports_held_writer_and_corruption() {
    let (dir, store) = store();
    let locks = vlie_store::lock::WriteLocks::open(store.path()).unwrap();
    let locked = locks.acquire(Duration::ZERO).ok().unwrap();
    for result in [
        inspect(dir.path()).map(|_| ()),
        compact(dir.path()).map(|_| ()),
    ] {
        assert!(
            matches!(result, Err(StoreError::ReadOnly { holder }) if holder == std::process::id().to_string())
        );
    }
    drop(locked);
    let corruption: Result<(), StoreError> =
        store.read(|_| Err(StoreError::Corrupt { table: "test" }));
    assert!(corruption.is_err());
    assert!(inspect(dir.path()).unwrap().corrupt);
    drop(store);
    assert!(matches!(
        compact(dir.path()),
        Err(StoreError::Corrupt { .. })
    ));
    assert!(inspect(dir.path()).unwrap().corrupt);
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
    assert_eq!(anchor_lease.kind(), LeaseKind::Worktree);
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
        assert!(Store::live_reader(&anchor_dir).is_some());
        assert!(Store::live_reader(&salted).is_some());
        drop(lease);
        assert!(
            weak.upgrade().is_none(),
            "idle environment for step {step} must retire once its lease drops"
        );
        assert!(Store::live_reader(&salted).is_none());
        retired.push(weak);
    }

    assert!(retired.iter().all(|weak| weak.upgrade().is_none()));
    // Re-opening anchor prunes the older salted directories in the same process
    // because retired handles released their OS recovery leases.
    for salt in 100..=104u64 {
        let salted = group.join(format!("{salt:016x}"));
        let lease = Store::open_worktree(&salted, &anchor_checkout).unwrap();
        drop(lease);
        assert!(Store::live_reader(&salted).is_none());
    }
    assert!(
        !group.join(format!("{:016x}", 100u64)).exists(),
        "retired salted store should be pruned once its recovery lease is released"
    );
    let anchor_weak = Arc::downgrade(anchor_lease.store());
    drop(anchor_lease);
    assert!(anchor_weak.upgrade().is_none());
    assert!(Store::live_reader(&anchor_dir).is_none());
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
    let reader_b = Store::live_reader(&active_dir).expect("live store yields a reader lease");
    assert_eq!(session.kind(), LeaseKind::Session);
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
            assert!(Store::live_reader(&idle_dir).is_none());
        }
        assert!(Store::live_reader(&active_dir).is_some());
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
    assert!(Store::live_reader(&active_dir).is_none());
}

#[test]
fn failed_open_and_failed_write_leave_no_lease_behind() {
    let base = tempfile::tempdir().unwrap();

    // 1. Failed open due to exclusive recovery lock held by another holder.
    let locked_dir = base.path().join("locked");
    let locked_format = format_path(&locked_dir);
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
    assert!(Store::live_reader(&locked_dir).is_none());
    drop(exclusive);

    // 2. Failed open due to corrupt LMDB header leaves no lease or registry entry.
    let corrupt_dir = base.path().join("corrupt");
    let corrupt_format = format_path(&corrupt_dir);
    std::fs::create_dir_all(&corrupt_format).unwrap();
    std::fs::write(corrupt_format.join("data.mdb"), b"not an lmdb header").unwrap();
    assert!(Store::open_lease(&corrupt_dir, LeaseKind::Session).is_err());
    assert!(Store::live_reader(&corrupt_dir).is_none());
    // The next open recovers cleanly.
    let recovered = Store::open_lease(&corrupt_dir, LeaseKind::Session).unwrap();
    let recovered_weak = Arc::downgrade(recovered.store());
    assert!(Store::live_reader(&corrupt_dir).is_some());
    drop(recovered);
    assert!(recovered_weak.upgrade().is_none());
    assert!(Store::live_reader(&corrupt_dir).is_none());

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
    assert!(Store::live_reader(&writable_dir).is_none());
}

/// The actual minimum publisher epoch this process exposes to peer stores.
fn publisher_sequence(store: &Store) -> u64 {
    let prefix = format!("p-{}-", std::process::id());
    let records: Vec<_> = std::fs::read_dir(store.path().join("publishers"))
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with(&prefix) && name.ends_with(".seq")
        })
        .collect();
    assert_eq!(records.len(), 1);
    let bytes = std::fs::read(records[0].path()).unwrap();
    assert_eq!(bytes.len(), 16);
    let seq = u64::from_le_bytes(bytes[..8].try_into().unwrap());
    assert_eq!(u64::from_le_bytes(bytes[8..].try_into().unwrap()), !seq);
    seq
}

#[test]
fn delayed_publisher_keeps_retired_content_rejected_and_marker_prunes_once_lease_ends() {
    let (_dir, store) = store();
    let loc = [1u8; 16];
    let (h1, h2, h3, h4, h5) = ([10u8; 16], [20u8; 16], [30u8; 16], [40u8; 16], [50u8; 16]);
    let stub_key = |h: &[u8; 16]| archive_key(h, "p/A.class");

    // Register h1 and publish its stub.
    store.write(|w| w.update_archives(&[(loc, h1)])).unwrap();
    store
        .publisher_lease()
        .unwrap()
        .publish(|w| w.put(Table::Stubs, &stub_key(&h1), &1u32))
        .unwrap();
    assert_eq!(store.get::<u32>(Table::Stubs, &stub_key(&h1)), Some(1));

    // A rolled-back retirement transaction must not advance `retire-seq`.
    let rollback_pub = store.publisher_lease().unwrap();
    let rollback_seq = publisher_sequence(&store);
    let rollback: Result<(), StoreError> = store.write(|w| {
        w.update_archives(&[(loc, h2)])?;
        Err(StoreError::Encoding("rollback update_archives".into()))
    });
    assert!(rollback.is_err());
    let after_rollback_pub = store.publisher_lease().unwrap();
    drop(rollback_pub);
    assert_eq!(
        publisher_sequence(&store),
        rollback_seq,
        "rolled-back update_archives must not advance retire-seq"
    );
    drop(after_rollback_pub);

    // A publisher starts before h1 is retired.
    let delayed = store.publisher_lease().unwrap();
    let delayed_seq = publisher_sequence(&store);
    store.write(|w| w.update_archives(&[(loc, h2)])).unwrap();
    assert_eq!(store.get::<u32>(Table::Stubs, &stub_key(&h1)), None);
    assert_eq!(
        store.retired_archive_count().unwrap(),
        1,
        "marker must stay while pre-retirement publisher lease is held"
    );

    // A newer publisher starts after retirement; it cannot keep h1's marker alive
    // once `delayed` finishes.
    let fresh = store.publisher_lease().unwrap();
    assert_eq!(publisher_sequence(&store), delayed_seq);

    // The delayed publisher attempts to publish h1: retired content stays retired
    // and its marker is pruned in the same write transaction once `delayed` ends.
    let was_retired = delayed
        .publish(|w| {
            let retired = w.archive_retired(&h1)?;
            if !retired {
                w.put(Table::Stubs, &stub_key(&h1), &99u32)?;
            }
            Ok(retired)
        })
        .unwrap();
    assert!(was_retired, "delayed publisher must observe h1 as retired");
    assert_eq!(store.get::<u32>(Table::Stubs, &stub_key(&h1)), None);
    assert_eq!(
        store.retired_archive_count().unwrap(),
        0,
        "marker must be pruned once no pre-retirement publisher lease remains"
    );
    assert!(publisher_sequence(&store) > delayed_seq);
    drop(fresh);

    // Give-up path: a publisher that drops without publishing still lets online
    // compaction prune the retirement marker.
    let abandoned = store.publisher_lease().unwrap();
    store.write(|w| w.update_archives(&[(loc, h3)])).unwrap();
    assert_eq!(store.retired_archive_count().unwrap(), 1);
    drop(abandoned);
    store.compact().unwrap();
    assert_eq!(
        store.retired_archive_count().unwrap(),
        0,
        "online compaction must prune eligible retirement markers"
    );

    // Cross-process peer publisher epoch tracking under `publishers/`:
    // Peer 1 starts at seq 0 before retirement; Peer 2 starts after retirement.
    // Once Peer 1 ends, the marker prunes even while Peer 2 remains live.
    let pub_dir = store.path().join("publishers");
    let peer1_lock_path = pub_dir.join("p-99991-peer1.lock");
    let peer1_seq_path = pub_dir.join("p-99991-peer1.seq");
    let peer1_lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&peer1_lock_path)
        .unwrap();
    peer1_lock.try_lock().unwrap();
    std::fs::write(&peer1_seq_path, encode_seq_record(0)).unwrap();

    store.write(|w| w.update_archives(&[(loc, h4)])).unwrap();
    assert_eq!(
        store.retired_archive_count().unwrap(),
        1,
        "pre-retirement peer publisher must keep marker alive"
    );
    assert_eq!(store.prune_retired_archives().unwrap(), 0);

    // Peer 2 starts AFTER h4's retirement (at current seq).
    let current_seq = store.read_retire_seq_strict().unwrap();
    let peer2_lock_path = pub_dir.join("p-99992-peer2.lock");
    let peer2_seq_path = pub_dir.join("p-99992-peer2.seq");
    let peer2_lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&peer2_lock_path)
        .unwrap();
    peer2_lock.try_lock().unwrap();
    std::fs::write(&peer2_seq_path, encode_seq_record(current_seq)).unwrap();

    // Peer 1 finishes (or crashes and releases its OS lock); marker prunes
    // immediately even though Peer 2 is still live!
    peer1_lock.unlock().unwrap();
    drop(peer1_lock);
    assert_eq!(
        store.prune_retired_archives().unwrap(),
        1,
        "overlapping post-retirement peer must not pin older retirement markers"
    );
    assert_eq!(store.retired_archive_count().unwrap(), 0);
    assert!(
        !peer1_lock_path.exists() && !peer1_seq_path.exists(),
        "dead peer lease files must be reclaimed automatically"
    );
    peer2_lock.unlock().unwrap();
    drop(peer2_lock);
    let _ = store.prune_retired_archives().unwrap();

    // Legacy empty `retired:` marker is treated as sequence 1: kept while a
    // seq-0 peer is active and pruned once that peer ends.
    let legacy_key = [b"retired:".as_slice(), &h5].concat();
    let seq0_lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(pub_dir.join("p-99993-legacy.lock"))
        .unwrap();
    seq0_lock.try_lock().unwrap();
    std::fs::write(pub_dir.join("p-99993-legacy.seq"), encode_seq_record(0)).unwrap();
    store
        .write(|w| {
            store.test_meta().put(w.test_txn(), &legacy_key, &[])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(store.prune_retired_archives().unwrap(), 0);
    assert_eq!(store.retired_archive_count().unwrap(), 1);
    seq0_lock.unlock().unwrap();
    drop(seq0_lock);
    assert_eq!(store.prune_retired_archives().unwrap(), 1);
    assert_eq!(store.retired_archive_count().unwrap(), 0);
}

#[test]
fn malformed_retirement_metadata_fails_as_corrupt() {
    let (_dir1, store1) = store();
    store1
        .write(|w| {
            store1
                .test_meta()
                .put(w.test_txn(), b"retire-seq", b"bad")?;
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        store1.publisher_lease(),
        Err(StoreError::Corrupt { table: "meta" })
    ));
    assert!(store1.is_corrupt());

    let (_dir2, store2) = store();
    let bad_retired = [b"retired:".as_slice(), &[9u8; 16]].concat();
    store2
        .write(|w| {
            store2.test_meta().put(w.test_txn(), &bad_retired, b"123")?;
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        store2.prune_retired_archives(),
        Err(StoreError::Corrupt { table: "meta" })
    ));
    assert!(store2.is_corrupt());
}

#[test]
fn retirement_markers_stay_bounded_across_repeated_retirement_and_publication() {
    let (_dir, store) = store();
    let loc = [7u8; 16];
    let digest = |round: u32| -> [u8; 16] {
        let mut bytes = [0u8; 16];
        bytes[..4].copy_from_slice(&round.to_be_bytes());
        bytes
    };

    store
        .write(|w| w.update_archives(&[(loc, digest(0))]))
        .unwrap();
    let mut max_markers = 0usize;
    for round in 1..=50u32 {
        let prev = digest(round - 1);
        let next = digest(round);
        let delayed = store.publisher_lease().unwrap();
        store.write(|w| w.update_archives(&[(loc, next)])).unwrap();
        let during = store.retired_archive_count().unwrap();
        max_markers = max_markers.max(during);
        assert!(
            during <= 1,
            "at most one active retirement marker expected in round {round}, saw {during}"
        );
        // Delayed write for retired `prev` is rejected and prunes its marker.
        let rejected = delayed
            .publish(|w| {
                let retired = w.archive_retired(&prev)?;
                if !retired {
                    w.put(Table::Stubs, &archive_key(&prev, "p/Old.class"), &round)?;
                }
                Ok(retired)
            })
            .unwrap();
        assert!(rejected);
        assert_eq!(store.retired_archive_count().unwrap(), 0);

        // Fresh publisher writes `next` cleanly.
        store
            .publisher_lease()
            .unwrap()
            .publish(|w| {
                assert!(!w.archive_retired(&next)?);
                w.put(Table::Stubs, &archive_key(&next, "p/New.class"), &round)
            })
            .unwrap();
        assert_eq!(
            store.get::<u32>(Table::Stubs, &archive_key(&next, "p/New.class")),
            Some(round)
        );
    }
    assert_eq!(max_markers, 1);
    assert_eq!(store.retired_archive_count().unwrap(), 0);
}

/// REQ-1155: a publisher registering after `update_archives` scans active
/// leases and before `txn.commit()` still reads the pre-retirement `retire-seq`,
/// observes the retirement marker, cannot resurrect retired content, and lets
/// the marker prune once its lease ends.
#[test]
fn publisher_registering_between_update_archives_scan_and_commit_sees_retirement() {
    let (_dir, store) = store();
    let loc = [3u8; 16];
    let (h1, h2) = ([11u8; 16], [22u8; 16]);
    let key = archive_key(&h1, "p/Raced.class");
    store.write(|w| w.update_archives(&[(loc, h1)])).unwrap();
    store
        .publisher_lease()
        .unwrap()
        .publish(|w| w.put(Table::Stubs, &key, &1u32))
        .unwrap();

    // Register a publisher AFTER `w.update_archives` has scanned `publishers/`
    // (seeing no active publishers!) and BEFORE `txn.commit()` runs.
    let mut raced_publisher = None;
    store
        .write(|w| {
            w.update_archives(&[(loc, h2)])?;
            // `publisher_lease` takes no `writer.lock` and reads the committed
            // `retire-seq` (0), strictly before this uncommitted retirement (1).
            raced_publisher = Some(store.publisher_lease()?);
            Ok(())
        })
        .unwrap();
    let raced = raced_publisher.expect("racing publisher acquired");
    assert_eq!(publisher_sequence(&store), 0);
    assert_eq!(
        store.retired_archive_count().unwrap(),
        1,
        "retiring transaction must record marker even when no publisher existed during its scan"
    );

    // An unrelated prune while `raced` is still held must keep the marker alive!
    assert_eq!(store.prune_retired_archives().unwrap(), 0);
    assert_eq!(store.retired_archive_count().unwrap(), 1);

    // When `raced` attempts to publish `h1`, it sees `h1` retired and prunes
    // the marker in its commit transaction.
    let publishable = raced
        .publish(|w| {
            let ok = w.archive_publishable(Some(&loc), &h1)?;
            if ok {
                w.put(Table::Stubs, &key, &99u32)?;
            }
            Ok(ok)
        })
        .unwrap();
    assert!(
        !publishable,
        "racing publisher must not resurrect retired content"
    );
    assert_eq!(store.get::<u32>(Table::Stubs, &key), None);
    assert_eq!(store.retired_archive_count().unwrap(), 0);
}

/// Opening a store stages and locks `t-*.lock` before renaming to `p-*.lock`,
/// so concurrent peer scans can never unlink a live opener's lock file.
#[test]
fn publisher_registry_open_racing_peer_scans_never_loses_liveness_lock() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let anchor = Store::open_lease(base, LeaseKind::Session).unwrap();
    let pub_dir = anchor.store().path().join("publishers");

    // A staged `t-*.lock` file is recognized for retention but ignored by peer
    // scans so an opener's unlocked staging file can never be deleted.
    let staged_name = "t-99999-staging.lock";
    assert!(is_publisher_lease_file(staged_name));
    let staged_path = pub_dir.join(staged_name);
    std::fs::write(&staged_path, b"").unwrap();
    let _ = anchor.store().prune_retired_archives().unwrap();
    assert!(
        staged_path.exists(),
        "peer scan must never unlink a staged t-*.lock file"
    );
    std::fs::remove_file(&staged_path).unwrap();

    // Race repeated `PublisherRegistry::open` calls against concurrent peer
    // pruning scans on the same format directory.
    let stop = AtomicBool::new(false);
    struct StopGuard<'a>(&'a AtomicBool);
    impl Drop for StopGuard<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }
    std::thread::scope(|scope| {
        let _guard = StopGuard(&stop);
        let scanner = scope.spawn(|| {
            while !stop.load(Ordering::Acquire) {
                let _ = anchor.store().prune_retired_archives();
            }
        });
        for _ in 0..32 {
            let reg = PublisherRegistry::open(anchor.store().path()).unwrap();
            // The renamed `p-*.lock` file must exist on disk while live and
            // must not have been unlinked by the concurrent scanner.
            let entries: Vec<_> = std::fs::read_dir(&pub_dir)
                .unwrap()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().ends_with(".lock"))
                .collect();
            assert!(
                entries.len() >= 2,
                "both anchor and racing opener lock files must remain live on disk"
            );
            reg.release_files();
        }
        stop.store(true, Ordering::Release);
        scanner.join().unwrap();
    });
    drop(anchor);
}
