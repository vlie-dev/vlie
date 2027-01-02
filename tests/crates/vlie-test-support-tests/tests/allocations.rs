// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The counting allocator. A binary of its own, because it installs a
//! global allocator.

use vlie_test_support as _;
use vlie_test_support::allocations::{CountingAllocator, allocations_in};

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

#[test]
fn allocations_of_the_measured_code_alone_are_counted() {
    // This heap allocation precedes the measured region.
    let kept = Vec::from([1_u8, 2]);
    assert_eq!(allocations_in(|| kept.len()), (2, 0));
    let (boxes, count) = allocations_in(|| [Box::new(1), Box::new(2), Box::new(3)]);
    assert_eq!((boxes.len(), count), (3, 3));
    let (_, other_thread) = allocations_in(|| {
        std::thread::scope(|scope| {
            scope.spawn(|| (0..10_000).map(Box::new).collect::<Vec<_>>());
        });
    });
    assert!(other_thread < 1_000, "{other_thread} allocations");
}

#[test]
fn growing_an_allocation_counts() {
    let mut text = String::with_capacity(1);
    let ((), count) = allocations_in(|| text.push_str("longer than one byte"));
    assert_eq!(count, 1);
    assert_eq!(text, "longer than one byte");
}

#[test]
fn shrinking_an_allocation_counts() {
    let mut values = Vec::with_capacity(64);
    values.push(1_u8);
    let ((), count) = allocations_in(|| values.shrink_to_fit());
    assert_eq!(count, 1);
    assert_eq!(values, [1]);
}
