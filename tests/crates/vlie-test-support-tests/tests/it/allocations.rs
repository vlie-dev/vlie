// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The allocator that counts what a call allocates.

use std::hint::black_box;

use vlie_test_support::allocations::{CountingAllocator, allocated_by};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

#[test]
fn a_call_is_charged_for_what_it_asks_for() {
    let (kept, bytes) = allocated_by(|| black_box(Vec::<u8>::with_capacity(4096)));
    assert_eq!((kept.capacity(), bytes), (4096, 4096));
    let (zeroed, bytes) = allocated_by(|| black_box(vec![0_u8; 1000]));
    assert_eq!((zeroed.len(), bytes), (1000, 1000));
    let ((), bytes) = allocated_by(|| ());
    assert_eq!(bytes, 0);
}

#[test]
fn growing_a_buffer_counts_each_new_size() {
    let mut buffer = Vec::<u8>::with_capacity(100);
    let ((), bytes) = allocated_by(|| {
        buffer.reserve_exact(200);
        buffer.reserve_exact(300);
    });
    black_box(&buffer);
    assert_eq!(bytes, 500);
}

#[test]
fn a_call_is_charged_for_its_own_thread_alone() {
    let (sender, receiver) = std::sync::mpsc::channel::<()>();
    let (done, finished) = std::sync::mpsc::channel::<u64>();
    let other = std::thread::spawn(move || {
        receiver.recv().expect("the start");
        let (_, bytes) = allocated_by(|| black_box(Vec::<u8>::with_capacity(1 << 20)));
        done.send(bytes).expect("a receiver");
    });
    let (theirs, ours) = allocated_by(|| {
        sender.send(()).expect("a thread");
        finished.recv().expect("its count")
    });
    other.join().expect("the thread");
    assert!(theirs >= 1 << 20, "{theirs}");
    assert!(ours < 1 << 20, "{ours}");
}
