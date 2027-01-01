// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_runtime::archive_memo::ArchiveMemo;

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
    assert!(Arc::ptr_eq(&first, &lookup(1)));
    assert!(!Arc::ptr_eq(&second, &lookup(2)));

    // Make the oldest slot active. Eviction must skip it and
    // remove the next idle entry without cloning either key.
    let pinned = memo.lease(Key(1));
    let idle = lookup(2);
    lookup(3);
    assert!(Arc::ptr_eq(&first, &lookup(1)));
    assert!(!Arc::ptr_eq(&idle, &lookup(2)));
    drop(pinned);
    assert_eq!(memo.slot_count(), 2);
}

#[test]
fn archive_memo_preserves_active_slots_at_capacity() {
    let memo: ArchiveMemo<u32, u32> = ArchiveMemo::new(1);
    let active = memo.lease(1);
    let other = memo.lease(2);
    assert_eq!(memo.slot_count(), 2);
    let same = memo.lease(1);
    assert!(active.shares_slot_with(&same));
    drop(other);
    assert_eq!(memo.slot_count(), 1);
    assert!(active.shares_slot_with(&memo.lease(1)));
    drop(same);
    drop(active);
    assert_eq!(memo.slot_count(), 1);
}

#[test]
fn archive_memo_shares_concurrent_misses_under_eviction_pressure() {
    use std::sync::Barrier;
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
        let other = memo.lease(2);
        let same = scope.spawn(|| {
            let lease = memo.lease(1);
            joined.wait();
            lease
                .get_or_init_if(|| panic!("duplicate archive build"), |_| true)
        });
        assert!(Arc::ptr_eq(&first.join().unwrap(), &same.join().unwrap()));
        drop(other);
    });
    assert_eq!(memo.slot_count(), 1);
}

#[test]
fn archive_memo_does_not_share_another_callers_transient_result() {
    let memo = ArchiveMemo::new(1);
    // Another caller still holds its slot after building a transient
    // value. It must not be visible to the next caller of the key.
    let first = memo.lease(1);
    assert_eq!(first.get_or_init_if(|| 2, |_| false), 2);
    assert_eq!(memo.get_or_init_if(1, || 3, |value| *value == 3), 3);
    assert_eq!(memo.get_or_init(1, || 4), 3);
}

#[test]
fn archive_memo_unwind_releases_the_capacity_allowance() {
    let memo = ArchiveMemo::new(1);
    let active = memo.lease(1);
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        memo.get_or_init(2, || -> u32 { panic!("archive read unwound") });
    }));
    assert!(failed.is_err());
    assert_eq!(memo.slot_count(), 1);
    assert_eq!(memo.get_or_init(2, || 2), 2);
    drop(active);
    assert_eq!(memo.slot_count(), 1);
}
