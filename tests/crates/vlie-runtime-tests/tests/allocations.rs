// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What is counted of the memory that work allocates. The global allocator is
//! that of a whole binary, so these tests have one of their own. As in the
//! engine, it reports each call, and the `alloc-stats` feature decides whether
//! anything comes of that.

use vlie_test_support as _;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;

use vlie_runtime::alloc_stats::*;
use vlie_runtime::context::{Context, OncePerContext};

thread_local! {
    /// Bytes that this thread allocated and freed, one less the other.
    static HELD: Cell<isize> = const { Cell::new(0) };
}

struct Reporting;

// SAFETY: every method forwards to the system's allocator with what it was
// given, and only counts beside that. The counters allocate nothing.
unsafe impl GlobalAlloc for Reporting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds the contract for `layout`.
        let block = unsafe { System.alloc(layout) };
        record_alloc(layout.size(), !block.is_null());
        if !block.is_null() {
            HELD.set(HELD.get() + layout.size().cast_signed());
        }
        block
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        record_dealloc(layout.size());
        HELD.set(HELD.get() - layout.size().cast_signed());
        // SAFETY: the caller got `block` from `alloc` with `layout`.
        unsafe { System.dealloc(block, layout) }
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: the caller upholds the contract for all three.
        let resized = unsafe { System.realloc(block, layout, size) };
        record_realloc(layout.size(), size, !resized.is_null());
        if !resized.is_null() {
            HELD.set(HELD.get() + size.cast_signed() - layout.size().cast_signed());
        }
        resized
    }
}

#[global_allocator]
static ALLOCATOR: Reporting = Reporting;

/// A daemon serves callers for weeks. A value that is known to have been
/// reported to each of them must not keep what they held.
#[test]
fn ended_contexts_give_their_memory_back() {
    let once = OncePerContext::default();
    let before = HELD.get();
    for _ in 0..1000 {
        let _entered = Context::new(Arc::new([0_u8; 4096])).enter();
        assert!(once.is_first());
    }
    let held = HELD.get() - before;
    assert!(held < 16 * 4096, "{held} bytes are held for callers gone");
}

/// The names stand in the report of a measured run.
#[test]
fn every_phase_has_a_span_under_its_name() {
    let names: Vec<_> = spans().into_iter().map(|(name, _)| name).collect();
    assert_eq!(
        names,
        [
            "Supertypes",
            "Subtype",
            "Parse",
            "ItemTree",
            "Lower",
            "Inference",
            "Diagnostics",
            "TypeIntern",
            "EvalOne",
            "EvalPath",
            "ResolveNameInBody",
        ]
    );
}

/// An engine that wasn't built to count says so, and runs the work alone.
#[cfg(not(feature = "alloc-stats"))]
#[test]
fn a_build_without_the_feature_counts_nothing() {
    let text = measure_allocs(Phase::Parse, || "text".repeat(100));
    assert_eq!(text.len(), 400);
    record_alloc(8, true);
    record_realloc(8, 16, true);
    record_dealloc(4);
    assert_eq!((allocations(), allocated_bytes()), (0, 0));
    assert_eq!(live_bytes(), None);
    assert!(
        spans()
            .iter()
            .all(|(_, span)| *span == AllocSpan::default())
    );
}

/// Each test that measures a phase has one that no other test measures,
/// because a span sums what the whole process charges to it.
#[cfg(feature = "alloc-stats")]
mod counting {
    use std::hint::black_box;
    use std::sync::Barrier;

    use super::*;

    const MIB: usize = 1 << 20;
    /// More than any address space holds.
    const TOO_MUCH: usize = 1 << 62;

    fn span(name: &str) -> AllocSpan {
        let (_, span) = spans()
            .into_iter()
            .find(|(other, _)| *other == name)
            .unwrap();
        span
    }

    /// A block that grows and is then freed leaves nothing behind: a resize
    /// releases the old block as it makes the new one.
    #[test]
    fn a_resized_and_freed_block_is_not_retained() {
        measure_allocs(Phase::TypeIntern, || {
            record_alloc(4, true);
            record_realloc(4, 8, true);
            record_realloc(8, 16, true);
            record_dealloc(16);
        });
        let span = span("TypeIntern");
        assert_eq!(span.allocations, 3);
        assert_eq!(span.retained, 0);
    }

    /// The other tests of the process allocate at the same time, and far less
    /// than the blocks here.
    #[test]
    fn the_totals_follow_what_is_requested_and_what_is_live() {
        let now = || (allocations(), allocated_bytes(), live_bytes().unwrap());
        let near = |value: i64, expected: usize| {
            value.abs_diff(expected.cast_signed() as i64) < MIB as u64
        };
        let start = now();
        let mut block = Vec::<u8>::with_capacity(64 * MIB);
        let allocated = now();
        assert!(allocated.0 > start.0);
        assert!(allocated.1 - start.1 >= 64 * MIB as u64);
        assert!(near(allocated.2 - start.2, 64 * MIB));
        block.reserve_exact(96 * MIB);
        let resized = now();
        assert!(resized.0 > allocated.0);
        assert!(resized.1 - allocated.1 >= 96 * MIB as u64, "the new size");
        assert!(near(resized.2 - start.2, 96 * MIB));
        drop(black_box(block));
        let freed = now();
        assert!(near(freed.2 - start.2, 0));
        assert!(freed.1 >= resized.1, "what was requested stays so");
    }

    /// A refused request was made, and nothing is live from it. The block that
    /// was to grow is.
    #[test]
    fn a_refused_allocation_is_a_request_and_no_block() {
        let kept = measure_allocs(Phase::EvalPath, || {
            let before = (allocations(), live_bytes().unwrap());
            assert!(Vec::<u8>::new().try_reserve_exact(TOO_MUCH).is_err());
            let mut kept = vec![1_u8; 8];
            assert!(kept.try_reserve_exact(TOO_MUCH).is_err());
            assert!(allocations() >= before.0 + 3);
            assert!(live_bytes().unwrap() - before.1 < (64 * MIB) as i64);
            kept
        });
        let span = span("EvalPath");
        assert_eq!((span.allocations, span.retained), (1, 1));
        assert_eq!(kept, [1; 8]);
    }

    /// What is freed within a span is charged to it and not retained. A span
    /// that frees what was there before retains nothing, and no less.
    #[test]
    fn a_span_retains_what_outlives_it() {
        let kept = measure_allocs(Phase::Parse, || {
            drop(black_box(Box::new(1)));
            black_box(Box::new(2))
        });
        let once = AllocSpan {
            allocations: 2,
            retained: 1,
            entries: 1,
        };
        assert_eq!(span("Parse"), once);
        measure_allocs(Phase::Parse, || drop(kept));
        assert_eq!(span("Parse"), AllocSpan { entries: 2, ..once });
    }

    #[test]
    fn a_span_counts_the_spans_of_other_phases_within() {
        measure_allocs(Phase::Diagnostics, || {
            drop(black_box(Box::new(1)));
            measure_allocs(Phase::Subtype, || drop(black_box(Box::new(2))));
        });
        assert_eq!(span("Diagnostics").allocations, 2);
        assert_eq!(span("Subtype").allocations, 1);
    }

    /// Workers allocate at the same time. A span is one thread's.
    #[test]
    fn a_span_is_charged_for_its_own_thread_alone() {
        let (start, end) = (&Barrier::new(2), &Barrier::new(2));
        std::thread::scope(|scope| {
            scope.spawn(move || {
                start.wait();
                for value in 0..100 {
                    drop(black_box(Box::new(value)));
                }
                end.wait();
            });
            measure_allocs(Phase::Lower, || {
                start.wait();
                drop(black_box(Box::new(1)));
                end.wait();
            });
        });
        assert_eq!(span("Lower").allocations, 1);
    }

    /// A thread still frees and allocates while it ends, after most of what
    /// belongs to it is gone.
    #[test]
    fn an_ending_thread_is_still_counted() {
        struct Last(Arc<Barrier>);
        impl Drop for Last {
            fn drop(&mut self) {
                measure_allocs(Phase::ItemTree, || drop(black_box(Box::new(1))));
                self.0.wait();
            }
        }
        thread_local! {
            static LAST: std::cell::OnceCell<Last> = const { std::cell::OnceCell::new() };
        }
        let dropped = Arc::new(Barrier::new(2));
        let last = Last(dropped.clone());
        let thread = std::thread::spawn(move || {
            LAST.with(|slot| assert!(slot.set(last).is_ok()));
        });
        dropped.wait();
        thread.join().unwrap();
        assert_eq!(span("ItemTree").allocations, 1);
    }
}
