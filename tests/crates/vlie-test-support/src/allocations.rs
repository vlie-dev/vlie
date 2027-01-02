// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Counting what a call allocates, so a test sees from outside that the cost
//! of an operation grows with its input and not with the square of it.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static ALLOCATED: Cell<u64> = const { Cell::new(0) };
}

/// The system allocator, counting the bytes each thread asks for. A test
/// binary installs it with `#[global_allocator]` and reads the count of one
/// call with [`allocated_by`]. Each thread has a count of its own, so the
/// tests of one process don't disturb each other.
pub struct CountingAllocator;

fn count(bytes: usize) {
    // A thread that ends frees memory after its locals are gone.
    let _ = ALLOCATED.try_with(|total| total.set(total.get() + bytes as u64));
}

// SAFETY: every method hands its arguments to `System` unchanged and returns
// what `System` returns. Counting touches a `Cell` in a thread-local that is
// initialized at compile time and has no destructor, so it never allocates.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: the caller upholds the contract of `GlobalAlloc::alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: the caller upholds the contract of `GlobalAlloc::alloc_zeroed`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count(new_size);
        // SAFETY: the caller upholds the contract of `GlobalAlloc::realloc`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the caller upholds the contract of `GlobalAlloc::dealloc`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

/// Runs `call` and returns its result with the bytes this thread asked for
/// meanwhile, a reallocation counted with its whole new size.
///
/// # Panics
///
/// Panics when the binary didn't install [`CountingAllocator`], because every
/// bound would hold then.
pub fn allocated_by<T>(call: impl FnOnce() -> T) -> (T, u64) {
    let read = || ALLOCATED.with(Cell::get);
    let probe = read();
    drop(std::hint::black_box(Box::new(0_u64)));
    assert_ne!(
        read(),
        probe,
        "the test binary doesn't install `CountingAllocator`"
    );
    let before = read();
    let result = call();
    (result, read() - before)
}
