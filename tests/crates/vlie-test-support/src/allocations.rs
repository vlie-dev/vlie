// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How often a piece of code allocates, for a test that bounds its work.
//!
//! A test can observe how allocation-heavy operations scale through
//! allocation counts. Exact work bounds use their own observable inputs.
//! A test binary that counts installs the allocator:
//!
//! ```
//! use vlie_test_support::allocations::{CountingAllocator, allocations_in};
//!
//! #[global_allocator]
//! static GLOBAL: CountingAllocator = CountingAllocator;
//!
//! let (values, allocations) = allocations_in(|| vec![Box::new(1), Box::new(2)]);
//! assert_eq!((values.len(), allocations), (2, 3));
//! ```

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

/// The system allocator, which counts the allocations of each thread.
pub struct CountingAllocator;

fn count() {
    // A thread that ends may allocate after its counter is gone.
    let _ = ALLOCATIONS.try_with(|allocations| allocations.set(allocations.get().wrapping_add(1)));
}

// SAFETY: each method passes its arguments on to `System` unchanged and
// returns what it gives. The counter is a thread-local cell without a
// destructor, so counting neither allocates nor unwinds.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller upholds the contract of `alloc` for `layout`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from `System` with `layout`, because every
        // allocation of this type does.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count();
        // SAFETY: as for `dealloc`, and the caller vouches for `new_size`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

/// What `run` returns, and how often it allocated or resized an allocation on
/// this thread.
///
/// # Panics
///
/// Panics when the binary didn't install [`CountingAllocator`], because
/// every count would then be zero and every bound would hold.
pub fn allocations_in<T>(run: impl FnOnce() -> T) -> (T, usize) {
    let probe = ALLOCATIONS.get();
    drop(std::hint::black_box(Box::new(0_u8)));
    assert!(
        ALLOCATIONS.get() != probe,
        "the test binary has to install `CountingAllocator`"
    );
    let before = ALLOCATIONS.get();
    let result = run();
    (result, ALLOCATIONS.get().wrapping_sub(before))
}
