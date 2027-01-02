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
    let after_insert = Instant::now();
    let hour = Duration::from_secs(3600);
    assert_eq!(memo.evict_cold(hour, after_insert), 0);
    assert_eq!(memo.size(), 3);
    // Advance real time so a subsequent read of one class updates its shard's
    // timestamp past `after_insert`, keeping the entire archive warm at
    // `after_insert + hour` even though the other shards are cold by then.
    while Instant::now().saturating_duration_since(after_insert) < Duration::from_millis(15) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(memo.get(hash, "memo/cold/A.class").is_some());
    let after_read = Instant::now();
    assert_eq!(memo.evict_cold(hour, after_insert + hour), 0);
    assert_eq!(memo.size(), 3);
    assert_eq!(memo.evict_cold(hour, after_read + hour), 3);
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
    // Populate 257 entries hashing to `index` via the public API so the shard
    // rotates its 256-entry current generation into `previous`, filling both
    // generations.
    let mut inserted = 0usize;
    for n in 0u32.. {
        let candidate = if inserted == 0 {
            path.to_owned()
        } else {
            format!("Rot{n}.class")
        };
        if StubMemo::shard_index(&jar, &candidate) != index {
            continue;
        }
        let stub = decoded(Arc::new(ClassStub::new(SmolStr::new(&candidate))));
        memo.insert(jar, &candidate, stub);
        inserted += 1;
        if inserted == 257 {
            break;
        }
    }
    assert_eq!(memo.size(), 257);
    memo.clear();
    assert_eq!(memo.size(), 0);
    assert!(memo.get(jar, path).is_none());
    assert!(flight.shares_lock(&memo.flight(jar, path)));
    drop(flight);
    // Verify `FlightRegistry` (`Registration::drop`) removes dead `Weak` entries
    // and drops the retained key both on normal drop and during unwinding.
    let registry: FlightRegistry<Arc<str>> = FlightRegistry::new();
    let key: Arc<str> = Arc::from("A.class");
    let first = registry.flight(Arc::clone(&key));
    let second = registry.flight(Arc::clone(&key));
    assert!(first.shares_lock(&second));
    assert_eq!(registry.len(), 1);
    drop(first);
    assert_eq!(
        registry.len(),
        1,
        "entry stays live while second caller holds flight"
    );
    drop(second);
    assert!(
        registry.is_empty(),
        "expired flight entry must be removed on drop"
    );
    assert_eq!(
        Arc::strong_count(&key),
        1,
        "key must not leak in flight registry"
    );
    let unwind_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _unwinding = registry.flight(Arc::clone(&key));
        assert_eq!(registry.len(), 1);
        panic!("simulated decoder unwind");
    }));
    assert!(unwind_result.is_err());
    assert!(
        registry.is_empty(),
        "expired flight entry must be removed on unwind"
    );
    assert_eq!(Arc::strong_count(&key), 1);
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
/// entries in the shards it looked at before, and concurrent eviction is
/// all-or-nothing across shards.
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
    let after_insert = Instant::now();
    let hour = Duration::from_secs(3600);
    while Instant::now().saturating_duration_since(after_insert) < Duration::from_millis(15) {
        std::thread::sleep(Duration::from_millis(5));
    }
    // Reading only the entry in the last shard refreshes the archive across
    // all shards, including shard 0.
    assert!(memo.get(jar, &last_path).is_some());
    assert_eq!(memo.evict_cold(hour, after_insert + hour), 0);
    assert_eq!(memo.size(), 2);

    // Channel-synchronized concurrent reads and eviction at `t_cold + hour`:
    // if the reader hits shard `last` before eviction reaches it, `evict_cold`
    // must keep the whole archive (`evicted == 0`); if eviction runs first,
    // both shards leave atomically (`evicted == 2`) and the reader observes `None`.
    // Channel closure guarantees the reader exits immediately even if an assertion panics.
    let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<bool>();
    std::thread::scope(|scope| {
        let memo_ref = &memo;
        let last_ref = &last_path;
        let reader = scope.spawn(move || {
            while go_rx.recv().is_ok() {
                let hit = memo_ref.get(jar, last_ref).is_some();
                if done_tx.send(hit).is_err() {
                    break;
                }
            }
        });
        for _ in 0..32 {
            if memo.size() == 0 {
                for path in [&first_path, &last_path] {
                    let stub = decoded(Arc::new(ClassStub::new(SmolStr::new(path))));
                    memo.insert(jar, path, stub);
                }
            }
            let t_cold = Instant::now();
            while Instant::now() <= t_cold {
                std::thread::yield_now();
            }
            go_tx.send(()).unwrap();
            let evicted = memo.evict_cold(hour, t_cold + hour);
            let hit = done_rx.recv().unwrap();
            assert!(evicted == 0 || evicted == 2, "partial eviction: {evicted}");
            assert_eq!(memo.size(), 2 - evicted, "partial memo size after eviction");
            assert!(
                !(hit && evicted == 2),
                "a read refreshing shard {last} before eviction must keep the whole archive"
            );
        }
        drop(go_tx);
        reader.join().unwrap();
    });
    if memo.size() == 0 {
        for path in [&first_path, &last_path] {
            let stub = decoded(Arc::new(ClassStub::new(SmolStr::new(path))));
            memo.insert(jar, path, stub);
        }
    }
    assert_eq!(
        memo.evict_cold(hour, Instant::now() + hour + Duration::from_secs(1)),
        2
    );
    assert_eq!(memo.size(), 0);
}
