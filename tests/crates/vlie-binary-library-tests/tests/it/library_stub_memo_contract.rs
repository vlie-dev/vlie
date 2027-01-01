// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use tempfile::TempDir;

use super::library_query_cache_identity::{jar_of_classes, minimal_class};
use smol_str::SmolStr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use vlie_binary_declarations::ClassStub;
use vlie_library_index::queries::load_class_stub_cached;
use vlie_library_index::stub_memo::*;

fn decoded(stub: Arc<ClassStub>) -> Decoded {
    Decoded { stub, stored: true }
}

/// The memo learns that a stub it holds unstored was stored, and
/// remembers it when the stub changes generation or comes in again.
#[test]
fn a_stored_stub_stays_stored() {
    let mut shard = StubMemoShard::default();
    let jar = [7; 16];
    let stub = Arc::new(ClassStub::new(SmolStr::new("a")));
    let unstored = Decoded {
        stub: stub.clone(),
        stored: false,
    };
    shard.insert_with_cap(jar, "a.class", unstored.clone(), 1);
    assert!(!shard.get(jar, "a.class").unwrap().stored);
    shard.insert_with_cap(jar, "a.class", decoded(stub.clone()), 1);
    shard.insert_with_cap(jar, "a.class", unstored, 1);
    shard.insert_with_cap(jar, "b.class", decoded(stub), 1);
    assert!(shard.get(jar, "a.class").unwrap().stored);
}

#[test]
fn only_cold_archives_leave_the_stub_memo() {
    let dir = TempDir::new().unwrap();
    let names = ["memo/cold/A", "memo/cold/B", "memo/cold/C"];
    let classes: Vec<_> = names.iter().map(|name| minimal_class(name)).collect();
    let class_paths = names.map(|name| format!("{name}.class"));
    let entries: Vec<_> = class_paths
        .iter()
        .zip(&classes)
        .map(|(path, class)| (path.as_str(), class.as_slice()))
        .collect();
    let (path, hash) = jar_of_classes(dir.path(), &entries);
    let path = path.to_string_lossy();
    // A memo of its own, which no test beside this one reads or clears.
    let memo = StubMemo::new();
    for class_path in &class_paths {
        let stub = load_class_stub_cached(&path, hash, class_path).unwrap();
        memo.insert(hash, class_path, decoded(stub));
    }
    let hour = Duration::from_secs(3600);
    let now = Instant::now();
    assert_eq!(memo.evict_cold(hour, now), 0);
    assert_eq!(memo.size(), 3);
    // A read an hour later keeps the whole archive.
    let idx = StubMemo::shard_index(&hash, "memo/cold/A.class");
    memo.test_shard(idx)
        .lock()
        .test_record_read(hash, now + hour);
    assert_eq!(memo.evict_cold(hour, now + hour), 0);
    assert_eq!(memo.evict_cold(hour, now + hour + hour), 3);
    assert_eq!(memo.size(), 0);
}

/// The bounded two-generation stub memo promotes warm entries from the
/// previous generation and evicts entries older than two generations once
/// capacity is exceeded (ADR-0874).
#[test]
fn stub_memo_shard_promotes_previous_generation_and_bounds_entries() {
    let mut shard = StubMemoShard::default();
    let jar = [7u8; 16];
    let stub = |name: &str| decoded(Arc::new(ClassStub::new(SmolStr::new(name))));

    shard.insert_with_cap(jar, "a.class", stub("a"), 2);
    shard.insert_with_cap(jar, "b.class", stub("b"), 2);
    // Third insert rotates {a, b} into `previous` and places c in `current`.
    shard.insert_with_cap(jar, "c.class", stub("c"), 2);
    assert!(shard.get(jar, "a.class").is_some(), "a promoted to current");
    // Now `current` holds {c, a} (len 2). Next insert rotates {c, a} into
    // `previous`, dropping `b` which was never touched.
    shard.insert_with_cap(jar, "d.class", stub("d"), 2);
    assert!(shard.get(jar, "b.class").is_none(), "unpromoted b evicted");
    assert!(
        shard.get(jar, "c.class").is_some(),
        "c survives in previous"
    );
    assert!(shard.get(jar, "d.class").is_some(), "d present in current");
}

#[test]
fn stub_memo_compaction_preserves_flights_and_clears_both_generations() {
    let memo = StubMemo::new();
    let jar = [7; 16];
    let path = "A.class";
    let index = StubMemo::shard_index(&jar, path);
    let flight = memo.flight(jar, path);
    {
        let mut shard = memo.test_shard(index).lock();
        for name in ["A.class", "B.class", "C.class"] {
            let stub = decoded(Arc::new(ClassStub::new(SmolStr::new(name))));
            shard.insert_with_cap(jar, name, stub, 2);
        }
    }
    assert_eq!(memo.size(), 3);
    memo.clear();
    assert_eq!(memo.size(), 0);
    assert!(memo.get(jar, path).is_none());
    assert!(flight.shares_lock(&memo.flight(jar, path)));
    drop(flight);
    assert!(memo.test_shard(index).lock().flight_count() == 0);
}

#[test]
fn a_read_time_leaves_with_the_last_entry_of_its_archive() {
    let mut shard = StubMemoShard::default();
    let stub = || decoded(Arc::new(ClassStub::new(SmolStr::new("a"))));
    for jar in 0..10u8 {
        shard.insert_with_cap([jar; 16], "a.class", stub(), 1);
    }
    let mut timed: Vec<_> = shard.use_times().keys().map(|jar| jar[0]).collect();
    timed.sort_unstable();
    assert_eq!(timed, [8, 9], "the current and the previous generation");
}

/// A read of a shard the eviction has yet to reach keeps the archive's
/// entries in the shards it looked at before.
#[test]
fn a_read_during_an_eviction_keeps_the_whole_archive() {
    let memo = StubMemo::new();
    let jar = [7; 16];
    let last = STUB_MEMO_SHARDS - 1;
    let in_shard = |idx| {
        (0..)
            .map(|n| format!("A{n}.class"))
            .find(|path| StubMemo::shard_index(&jar, path) == idx)
            .unwrap()
    };
    let (first_path, last_path) = (in_shard(0), in_shard(last));
    for path in [&first_path, &last_path] {
        let stub = decoded(Arc::new(ClassStub::new(SmolStr::new(path))));
        memo.insert(jar, path, stub);
    }
    let hour = Duration::from_secs(3600);
    let now = Instant::now() + hour;
    std::thread::scope(|scope| {
        let mut reading = memo.test_shard(last).lock();
        let eviction = scope.spawn(|| memo.evict_cold(hour, now));
        // The eviction holds the first shard while it waits for the last.
        while memo.test_shard(0).try_lock().is_some() {
            std::thread::yield_now();
        }
        reading.test_record_read(jar, now);
        drop(reading);
        assert_eq!(eviction.join().unwrap(), 0);
    });
    assert_eq!(memo.size(), 2);
}
