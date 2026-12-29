// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The engine's allocator, and what it counts.

use crate::streams::report;

/// Parsing, HIR lowering and type inference are allocation-dominated: every
/// phase builds and drops large graphs of small, short-lived nodes. The system
/// allocator is a poor fit for that shape, and a worse one once analysis runs
/// on several threads, where its cross-thread contention shows up exactly where
/// parallel speedup is supposed to appear. `mimalloc` is sized for many small
/// allocations with per-thread heaps, so the gain grows with the thread count
/// instead of shrinking.
#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc(mimalloc::MiMalloc);

/// Return `mimalloc`'s free pages to the operating system, which a
/// long-running server asks for after it drops memos (ADR-0871).
///
/// `mi_collect` reaches the calling thread's heap and the segments the heaps
/// of exited threads abandoned, not the free pages a live thread's heap
/// keeps, and `mimalloc` has no call that collects another thread's heap. The
/// shared analysis scheduler calls this on its workers when work ends,
/// and maintenance and idle flushes request a purge on every worker and
/// on the coordinating thread.
pub(crate) fn purge() {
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
/// `VLIE_ALLOC_STATS=1` prints the totals on exit; otherwise the counters are
/// written and never read, which is a relaxed atomic add per allocation.
struct CountingAlloc(mimalloc::MiMalloc);

// SAFETY: every method forwards directly to `mimalloc`'s own implementation
// with the layout and pointer it was given, adding only relaxed counter
// arithmetic. The counters touch no allocator state, so the wrapper upholds
// exactly the contract the inner allocator does.
unsafe impl std::alloc::GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        vlie_common::alloc_stats::record_alloc(layout.size());
        // SAFETY: the caller upholds `alloc`'s contract for `layout`, and it is
        // passed on unchanged.
        unsafe { self.0.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        vlie_common::alloc_stats::record_dealloc(layout.size());
        // SAFETY: `ptr` came from this allocator's `alloc` with `layout`, as
        // the caller guarantees, and both are passed on unchanged.
        unsafe { self.0.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: std::alloc::Layout, new_size: usize) -> *mut u8 {
        vlie_common::alloc_stats::record_realloc(layout.size(), new_size);
        // SAFETY: the caller upholds `realloc`'s contract for `ptr`, `layout`
        // and `new_size`, and all three are passed on unchanged.
        unsafe { self.0.realloc(ptr, layout, new_size) }
    }
}

/// Print allocation totals when `VLIE_ALLOC_STATS=1`.
pub(crate) fn report_stats() {
    use vlie_common::alloc_stats;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::alloc::{GlobalAlloc, Layout};

    #[test]
    fn allocation_statistics_are_opt_in_and_finite() {
        const CHILD: &str = "VLIE_TEST_ALLOC_REPORT";
        if std::env::var_os(CHILD).is_some() {
            report_stats();
            return;
        }
        for enabled in [false, true] {
            let mut command = std::process::Command::new(std::env::current_exe().unwrap());
            command
                .args([
                    "--exact",
                    "allocator::tests::allocation_statistics_are_opt_in_and_finite",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env_remove("VLIE_ALLOC_STATS");
            if enabled {
                command.env("VLIE_ALLOC_STATS", "1");
            }
            let output = command.output().unwrap();
            assert!(output.status.success(), "{output:?}");
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(stderr.contains("Allocations:"), enabled, "{stderr}");
            assert!(!stderr.contains("NaN"), "{stderr}");
        }
    }

    #[test]
    fn allocation_resize_preserves_alignment_and_contents() {
        let layout = Layout::from_size_align(32, 64).unwrap();
        let enlarged = Layout::from_size_align(128, 64).unwrap();
        let allocator = CountingAlloc(mimalloc::MiMalloc);
        // SAFETY: both layouts have nonzero sizes and valid alignment.
        // Each pointer is checked before use and passed only to its own
        // allocator with its current layout.
        unsafe {
            let ptr = allocator.alloc_zeroed(layout);
            assert!(!ptr.is_null());
            assert!(ptr.addr().is_multiple_of(layout.align()));
            assert_eq!(std::slice::from_raw_parts(ptr, layout.size()), &[0; 32]);
            ptr.write_bytes(0x5a, layout.size());
            let resized = allocator.realloc(ptr, layout, enlarged.size());
            if resized.is_null() {
                allocator.dealloc(ptr, layout);
                panic!("the small resize failed");
            }
            assert!(resized.addr().is_multiple_of(enlarged.align()));
            assert_eq!(
                std::slice::from_raw_parts(resized, layout.size()),
                &[0x5a; 32]
            );
            allocator.dealloc(resized, enlarged);
        }
    }

    #[test]
    fn purge_on_each_worker_preserves_live_allocations() {
        std::thread::scope(|scope| {
            for value in 0..4u8 {
                scope.spawn(move || {
                    let live = vec![value; 4096];
                    drop(vec![value; 8192]);
                    purge();
                    assert!(live.iter().all(|byte| *byte == value));
                });
            }
        });
        purge();
    }
}
