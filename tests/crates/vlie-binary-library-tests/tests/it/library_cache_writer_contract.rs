// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use std::sync::Arc;
use vlie_binary_declarations::ClassStub;
use vlie_library_index::{cache_writer::*, disk_cache, symbol_cache::ArchiveValue};

#[test]
fn a_full_write_queue_refuses_work_without_waiting() {
    let dir = tempfile::tempdir().unwrap();
    let lease = disk_cache::open_library_store(dir.path()).unwrap();
    let queue = Queue::default();
    let message = || {
        Message::Archive(ArchiveWrite {
            location: None,
            hash: [0; 16],
            release: None,
            source_set: None,
            value: ArchiveValue::KotlinClasses(true),
            publisher: lease.publisher().unwrap(),
        })
    };
    for _ in 0..QUEUE_CAPACITY {
        assert!(queue.push(message()));
    }
    assert!(!queue.push(message()));
    let batch = queue.take_batch();
    assert_eq!(batch.len(), BATCH);
    assert!(queue.push(message()));
    queue.complete(batch.len());
    let (pending, accepted, completed) = queue.counts();
    assert_eq!(pending, QUEUE_CAPACITY - BATCH + 1);
    assert_eq!(accepted - completed, pending as u64);
}

/// REQ-3114: a queued stub reaches the cache once the writer flushes.
/// The test waits for the flush itself, because the exit-time deadline
/// of [`flush_stub_cache`] can pass first on a loaded machine.
#[test]
fn a_queued_stub_is_on_disk_after_a_flush() {
    let dir = tempfile::tempdir().unwrap();
    let lease = disk_cache::open_library_store(dir.path()).unwrap();
    let publisher = lease.publisher().unwrap();
    let stub = Arc::new(ClassStub::new(SmolStr::from("q.Queued")));
    assert!(queue(None, [7; 16], "q.Queued", stub.clone(), publisher));
    flush(None);
    let read = disk_cache::read_class_stub_from_cache([7; 16], "q.Queued", dir.path());
    assert_eq!(read.unwrap().as_ref(), Some(&*stub));
}

/// A delayed queued stub carrying a publisher lease acquired before
/// archive retirement is rejected on commit, and the retirement marker is
/// pruned once that lease finishes. After the marker is pruned, a stale
/// write carrying the archive's location identity is still rejected when
/// `archive:<location>` has moved on, while a write for the current hash
/// succeeds.
#[test]
fn delayed_queued_stub_stays_retired_and_prunes_marker_on_commit() {
    let dir = tempfile::tempdir().unwrap();
    let lease = disk_cache::open_library_store(dir.path()).unwrap();
    let jar_path = dir.path().join("dep.jar");
    let location = disk_cache::archive_location(&jar_path);
    let entry = |hash| vlie_salsa::JarEntry::new(jar_path.clone(), [hash; 16]);
    disk_cache::record_archives(dir.path(), &[entry(1)]).unwrap();

    let publisher = disk_cache::begin_library_publisher(dir.path()).unwrap();
    disk_cache::record_archives(dir.path(), &[entry(2)]).unwrap();
    let publishable = || {
        lease
            .store()
            .write(|w| w.archive_publishable(None, &[1; 16]))
            .unwrap()
    };
    assert!(!publishable(), "the retirement leaves a marker");

    let stub = Arc::new(ClassStub::new(SmolStr::from("q.Stale")));
    queue(Some(location), [1; 16], "q.Stale", stub.clone(), publisher);
    flush(None);
    assert!(
        disk_cache::read_class_stub_from_cache([1; 16], "q.Stale", dir.path())
            .unwrap()
            .is_none()
    );
    assert!(publishable(), "the marker is pruned");

    // Even after the marker is pruned, a stale snapshot or reused memo
    // write carrying `location` for old hash [1; 16] is rejected because
    // `archive:<location>` is registered to [2; 16].
    let fresh_stale = disk_cache::begin_library_publisher(dir.path()).unwrap();
    queue(
        Some(location),
        [1; 16],
        "q.StaleAfterPrune",
        stub.clone(),
        fresh_stale,
    );
    let fresh_live = disk_cache::begin_library_publisher(dir.path()).unwrap();
    queue(
        Some(location),
        [2; 16],
        "q.LiveCurrent",
        stub.clone(),
        fresh_live,
    );
    flush(None);
    assert!(
        disk_cache::read_class_stub_from_cache([1; 16], "q.StaleAfterPrune", dir.path())
            .unwrap()
            .is_none()
    );
    assert_eq!(
        disk_cache::read_class_stub_from_cache([2; 16], "q.LiveCurrent", dir.path())
            .unwrap()
            .as_ref(),
        Some(&*stub)
    );
}
