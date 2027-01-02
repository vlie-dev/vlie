// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Weak};

use vlie_runtime::archive_memo::ArchiveMemo;

/// A memo of values that tell whether they are still held.
struct Watched {
    memo: ArchiveMemo<u32, Arc<u32>>,
    values: parking_lot::Mutex<Vec<Weak<u32>>>,
}

impl Watched {
    fn new(capacity: usize) -> Self {
        Self {
            memo: ArchiveMemo::new(capacity),
            values: parking_lot::Mutex::default(),
        }
    }

    fn value(&self, value: u32) -> Arc<u32> {
        let value = Arc::new(value);
        self.values.lock().push(Arc::downgrade(&value));
        value
    }

    fn get(&self, key: u32) -> Arc<u32> {
        self.memo.get_or_init(key, || self.value(key))
    }

    /// The values that the memo keeps, when no caller holds one.
    fn kept(&self) -> Vec<u32> {
        let values = self.values.lock();
        values
            .iter()
            .filter_map(Weak::upgrade)
            .map(|value| *value)
            .collect()
    }
}

#[test]
fn archive_memo_does_not_retain_a_transient_result() {
    let memo = ArchiveMemo::new(1);
    assert_eq!(memo.get_or_init_if(1, || 2, |_| false), 2);
    assert_eq!(memo.get_or_init(1, || 3), 3);
    assert_eq!(memo.get_or_init(1, || 4), 3);
}

/// The key need not be cloned, and the value of a repeated lookup is the one
/// that the first built.
#[test]
fn archive_memo_evicts_the_oldest_idle_slot() {
    #[derive(PartialEq, Eq, Hash)]
    struct Key(u32);

    let memo = ArchiveMemo::new(2);
    let lookup = |id| memo.get_or_init(Key(id), || Arc::new(id));
    let first = lookup(1);
    let second = lookup(2);
    assert!(Arc::ptr_eq(&first, &lookup(1)));
    lookup(3);
    assert!(Arc::ptr_eq(&first, &lookup(1)), "used after the second");
    assert!(!Arc::ptr_eq(&second, &lookup(2)));
}

/// An archive that is being read keeps its slot however many others are looked
/// up meanwhile, and the oldest of those goes in its place.
#[test]
fn archive_memo_preserves_active_slots_at_capacity() {
    let watched = Watched::new(2);
    let slow = watched.memo.get_or_init(1, || {
        for key in 2..6 {
            watched.get(key);
        }
        assert_eq!(watched.kept(), [5], "the other slot is being built");
        watched.value(1)
    });
    assert!(Arc::ptr_eq(&slow, &watched.get(1)));
    drop(slow);
    assert_eq!(watched.kept(), [5, 1]);
}

/// More callers than slots: each keeps its own, and the last to end leaves no
/// more than the capacity behind.
#[test]
fn archive_memo_exceeds_its_capacity_only_while_slots_are_in_use() {
    let watched = Watched::new(1);
    let (watched, building) = (&watched, &Barrier::new(4));
    std::thread::scope(|scope| {
        for key in 0..4 {
            scope.spawn(move || {
                let value = watched.memo.get_or_init(key, || {
                    building.wait();
                    watched.value(key)
                });
                assert_eq!(*value, key);
            });
        }
    });
    assert_eq!(watched.kept().len(), 1);
}

#[test]
fn a_memo_without_capacity_keeps_nothing() {
    let watched = Watched::new(0);
    assert_eq!(*watched.get(1), 1);
    assert_eq!(*watched.get(1), 1);
    assert_eq!(watched.values.lock().len(), 2, "built twice");
    assert!(watched.kept().is_empty());
}

#[test]
fn archive_memo_shares_concurrent_misses_under_eviction_pressure() {
    let memo: ArchiveMemo<u32, Arc<u32>> = ArchiveMemo::new(1);
    let started = Barrier::new(2);
    let joined = Barrier::new(2);
    std::thread::scope(|scope| {
        let first = scope.spawn(|| {
            memo.get_or_init(1, || {
                started.wait();
                joined.wait();
                Arc::new(7)
            })
        });
        started.wait();
        // Takes the place of the slot above, if that were up for eviction.
        memo.get_or_init(2, || Arc::new(8));
        let same = scope.spawn(|| {
            joined.wait();
            memo.get_or_init(1, || panic!("duplicate archive build"))
        });
        assert!(Arc::ptr_eq(&first.join().unwrap(), &same.join().unwrap()));
    });
}

/// A caller that waited for a build of another input builds from its own when
/// that result was for its builder alone.
#[test]
fn archive_memo_does_not_share_another_callers_transient_result() {
    let memo = ArchiveMemo::new(1);
    let started = Barrier::new(2);
    std::thread::scope(|scope| {
        let transient = scope.spawn(|| {
            memo.get_or_init_if(
                1,
                || {
                    started.wait();
                    2
                },
                |_| false,
            )
        });
        started.wait();
        assert_eq!(memo.get_or_init_if(1, || 3, |value| *value == 3), 3);
        assert_eq!(transient.join().unwrap(), 2);
    });
    assert_eq!(memo.get_or_init(1, || 4), 3);
}

/// A build may look up another archive, and the decision to keep its result
/// may too, because neither runs under the lock of the registry.
#[test]
fn a_build_and_its_admission_can_use_the_memo() {
    let memo = ArchiveMemo::new(4);
    let sum = memo.get_or_init_if(
        1,
        || memo.get_or_init(2, || 20) + 1,
        |value| *value == memo.get_or_init(3, || 21),
    );
    assert_eq!(sum, 21);
    assert_eq!(
        [1, 2, 3].map(|key| memo.get_or_init(key, || 0)),
        [21, 20, 21]
    );
}

#[test]
fn archive_memo_unwind_releases_the_capacity_allowance() {
    let watched = Watched::new(1);
    watched.memo.get_or_init(1, || {
        let failed = catch_unwind(AssertUnwindSafe(|| {
            watched
                .memo
                .get_or_init(2, || -> Arc<u32> { panic!("archive read unwound") });
        }));
        assert!(failed.is_err());
        assert_eq!(*watched.get(2), 2, "the next caller builds it");
        watched.value(1)
    });
    assert_eq!(watched.kept(), [1]);
}

/// Every caller that waits on a build that unwinds gets to build in turn.
#[test]
fn a_waiting_caller_survives_the_unwind_of_the_builder() {
    let memo = ArchiveMemo::new(1);
    let builds = AtomicUsize::new(0);
    let entered = Barrier::new(3);
    let results = std::thread::scope(|scope| {
        let callers = [(); 3].map(|()| {
            scope.spawn(|| {
                entered.wait();
                catch_unwind(AssertUnwindSafe(|| {
                    memo.get_or_init(1, || {
                        assert_ne!(builds.fetch_add(1, Ordering::SeqCst), 0, "the first fails");
                        5
                    })
                }))
            })
        });
        callers.map(|caller| caller.join().unwrap().ok())
    });
    assert_eq!(builds.load(Ordering::SeqCst), 2);
    assert_eq!(results.iter().filter(|result| result.is_none()).count(), 1);
    assert_eq!(results.iter().flatten().collect::<Vec<_>>(), [&5, &5]);
}

/// Against a list of the keys in the order of their last use: a lookup builds
/// exactly when its key is not among the last `capacity` distinct ones, or when
/// the last build of it was transient.
#[test]
fn archive_memo_agrees_with_a_list_of_recent_keys() {
    for seed in 1..=64_u64 {
        let mut state = seed;
        let mut random = move |below: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % below
        };
        let capacity = random(5) as usize;
        let memo = ArchiveMemo::new(capacity);
        let mut recent: Vec<(u64, Option<u32>)> = Vec::new();
        for step in 0..200_u32 {
            let (key, retain) = (random(8), random(4) != 0);
            let value = memo.get_or_init_if(key, || step, |_| retain);

            let known = recent
                .iter()
                .position(|(other, _)| *other == key)
                .and_then(|at| recent.remove(at).1);
            assert_eq!(
                value,
                known.unwrap_or(step),
                "seed {seed}, step {step}, key {key}"
            );
            recent.push((key, known.or(retain.then_some(step))));
            if recent.len() > capacity {
                recent.remove(0);
            }
        }
    }
}
