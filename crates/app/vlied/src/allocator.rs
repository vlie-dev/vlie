// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The engine's allocator, and what it counts.

use crate::streams::report;

/// Return `mimalloc`'s free pages to the operating system, which a
/// long-running server asks for after it drops memos (ADR-0871).
///
/// `mi_collect` reaches the calling thread's heap and the segments the heaps
/// of exited threads abandoned, not the free pages a live thread's heap
/// keeps, and `mimalloc` has no call that collects another thread's heap. The
/// shared analysis scheduler calls this on batch and background workers after
/// delivering their result, and deferred idle-tick purges after periodic edit
/// sweeps, maintenance, and idle sweeps and flushes request a purge on every
/// worker and on the coordinating thread.
pub fn purge() {
    // SAFETY: `mi_collect` takes no pointer and only walks `mimalloc`'s own
    // heaps, which is safe from any thread at any time.
    unsafe { libmimalloc_sys::mi_collect(true) }
}

/// `mimalloc`, plus a counter, so "is this workload allocation-bound?" can be
/// answered with a number instead of a guess.
///
/// The parallel-analysis plan proposes a bump arena per inferred body (item
/// C4), on the reasoning that inference allocates heavily into short-lived
/// scratch. That is plausible and expensive to act on — it means a new
/// dependency and rewriting several hundred allocation sites — and three
/// unmeasured predictions have already failed on this workload. Counting first
/// costs a few atomic increments and settles it.
///
/// With the `alloc-stats` feature enabled, `VLIE_ALLOC_STATS=1` prints the
/// totals on exit. Without that feature the counters compile away.
pub struct CountingAlloc(mimalloc::MiMalloc);

impl CountingAlloc {
    /// Construct the allocation-counting mimalloc adapter.
    pub const fn new() -> Self {
        Self(mimalloc::MiMalloc)
    }
}

impl Default for CountingAlloc {
    fn default() -> Self {
        Self::new()
    }
}

// SAFETY: every method forwards directly to `mimalloc`'s own implementation
// with the layout and pointer it was given, adding only relaxed counter
// arithmetic. The counters touch no allocator state, so the wrapper upholds
// exactly the contract the inner allocator does.
unsafe impl std::alloc::GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        // SAFETY: the caller upholds `alloc`'s contract for `layout`, and it is
        // passed on unchanged.
        let ptr = unsafe { self.0.alloc(layout) };
        vlie_runtime::alloc_stats::record_alloc(layout.size(), !ptr.is_null());
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        vlie_runtime::alloc_stats::record_dealloc(layout.size());
        // SAFETY: `ptr` came from this allocator's `alloc` with `layout`, as
        // the caller guarantees, and both are passed on unchanged.
        unsafe { self.0.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: std::alloc::Layout, new_size: usize) -> *mut u8 {
        // SAFETY: the caller upholds `realloc`'s contract for `ptr`, `layout`
        // and `new_size`, and all three are passed on unchanged.
        let resized = unsafe { self.0.realloc(ptr, layout, new_size) };
        vlie_runtime::alloc_stats::record_realloc(layout.size(), new_size, !resized.is_null());
        resized
    }
}

/// Print allocation totals when `VLIE_ALLOC_STATS=1`.
pub fn report_stats() {
    use vlie_runtime::alloc_stats;
    if std::env::var("VLIE_ALLOC_STATS").as_deref() != Ok("1") {
        return;
    }
    let count = alloc_stats::allocations();
    let bytes = alloc_stats::allocated_bytes();
    report(format_args!(
        "Allocations: {count} calls, {:.1} MiB requested, {:.0} B mean.",
        bytes as f64 / (1024.0 * 1024.0),
        if count == 0 {
            0.0
        } else {
            bytes as f64 / count as f64
        }
    ));
    // Spans overlap by design — a call resolution contains overload selection —
    // so these are shares of the total, never addends.
    for (name, span) in alloc_stats::spans() {
        if span.entries == 0 {
            continue;
        }
        report(format_args!(
            "  {name:<16} {:>12} allocs ({:>5.1}%) {:>12} retained ({:>5.1}% of span) over {:>8} entries",
            span.allocations,
            100.0 * span.allocations as f64 / count.max(1) as f64,
            span.retained,
            100.0 * span.retained as f64 / span.allocations.max(1) as f64,
            span.entries
        ));
    }
}
