// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Process-global allocation counters, and scoped attribution for them.
//!
//! The global allocator lives in the binary crate, so it reports here through
//! [`record_alloc`], [`record_realloc`] and [`record_dealloc`]; library crates
//! attribute what a span of work allocates with [`measure_allocs`].
//!
//! There are two sets of counters: process-wide atomics for the totals, and
//! thread-local counts that spans are attributed from. A span measures an
//! interval on one thread, so charging it from a global counter would fold in
//! every other worker's allocations.

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

static ALLOC_COUNT: AtomicU64 = AtomicU64::new(0);
static ALLOC_BYTES: AtomicU64 = AtomicU64::new(0);
/// Bytes allocated and not yet freed, across every thread.
///
/// Signed because a thread may free memory another thread's allocation
/// counted, and the two updates can land in either order.
static LIVE_BYTES: AtomicI64 = AtomicI64::new(0);

#[cfg(feature = "alloc-stats")]
thread_local! {
    /// This thread's own allocation and deallocation counts.
    ///
    /// Spans are attributed from these, never from the process-wide totals. A
    /// span measures an interval on *one* thread, so reading a global counter
    /// across it charges the span with whatever every other thread allocated
    /// during the same wall-clock window.
    ///
    /// A `Cell` rather than an atomic — only this thread touches it, so the
    /// counting is a plain load-add-store and is cheaper than the relaxed
    /// atomics it sits beside.
    static LOCAL_ALLOCS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static LOCAL_DEALLOCS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// This thread's allocation count, or `None` during thread teardown.
///
/// Returns `None` once thread-local storage has been destroyed, which happens
/// while a thread is exiting and can still allocate. A span that cannot read the
/// counter records nothing rather than recording a wrong number.
#[cfg(feature = "alloc-stats")]
#[inline]
fn local_allocations() -> Option<u64> {
    LOCAL_ALLOCS.try_with(|c| c.get()).ok()
}

#[cfg(feature = "alloc-stats")]
#[inline]
fn local_deallocations() -> Option<u64> {
    LOCAL_DEALLOCS.try_with(|c| c.get()).ok()
}

/// Record one allocation request of `size` bytes and whether it succeeded.
///
/// Called from the global allocator. Relaxed ordering on the process-wide
/// totals: these are statistics, and no other memory is published through them.
/// The thread-local counter beside them is what spans read.
#[cfg(feature = "alloc-stats")]
#[inline]
pub fn record_alloc(size: usize, succeeded: bool) {
    ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
    ALLOC_BYTES.fetch_add(size as u64, Ordering::Relaxed);
    if succeeded {
        LIVE_BYTES.fetch_add(size as i64, Ordering::Relaxed);
        let _ = LOCAL_ALLOCS.try_with(|c| c.set(c.get() + 1));
    }
}

/// No-op form: with the feature off the global allocator adds nothing.
#[cfg(not(feature = "alloc-stats"))]
#[inline(always)]
pub fn record_alloc(_size: usize, _succeeded: bool) {}

/// Allocation requests issued since process start, including failures.
#[inline]
pub fn allocations() -> u64 {
    ALLOC_COUNT.load(Ordering::Relaxed)
}

/// Record one deallocation of `size` bytes.
#[cfg(feature = "alloc-stats")]
#[inline]
pub fn record_dealloc(size: usize) {
    LIVE_BYTES.fetch_sub(size as i64, Ordering::Relaxed);
    let _ = LOCAL_DEALLOCS.try_with(|c| c.set(c.get() + 1));
}

/// No-op form.
#[cfg(not(feature = "alloc-stats"))]
#[inline(always)]
pub fn record_dealloc(_size: usize) {}

/// Record a reallocation from `old_size` to `new_size` bytes.
///
/// Counted as one request for `new_size` bytes. On success the call also
/// releases the old block, so the live figure moves by the difference alone
/// and a span counts one allocation and one deallocation. On failure, the old
/// block remains live.
#[cfg(feature = "alloc-stats")]
#[inline]
pub fn record_realloc(old_size: usize, new_size: usize, succeeded: bool) {
    ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
    ALLOC_BYTES.fetch_add(new_size as u64, Ordering::Relaxed);
    if succeeded {
        LIVE_BYTES.fetch_add(new_size as i64 - old_size as i64, Ordering::Relaxed);
        let _ = LOCAL_ALLOCS.try_with(|c| c.set(c.get() + 1));
        let _ = LOCAL_DEALLOCS.try_with(|c| c.set(c.get() + 1));
    }
}

/// No-op form.
#[cfg(not(feature = "alloc-stats"))]
#[inline(always)]
pub fn record_realloc(_old_size: usize, _new_size: usize, _succeeded: bool) {}

/// Bytes allocated and not yet freed, or `None` when the counters are off.
///
/// The figure a retained-memory measurement differences: read it before and
/// after computing a query on one thread with nothing else running, and the
/// delta is what the query's memo keeps.
pub fn live_bytes() -> Option<i64> {
    if cfg!(feature = "alloc-stats") {
        Some(LIVE_BYTES.load(Ordering::Relaxed))
    } else {
        None
    }
}

/// Bytes requested since process start.
#[inline]
pub fn allocated_bytes() -> u64 {
    ALLOC_BYTES.load(Ordering::Relaxed)
}

/// A named span of attributed allocation.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct AllocSpan {
    /// Allocations charged to this span.
    pub allocations: u64,
    /// Allocations charged to this span that were still live when it ended —
    /// the part a bump arena could not reclaim.
    pub retained: u64,
    /// Times the span was entered.
    pub entries: u64,
}

macro_rules! spans {
    ($($slot:ident / $name:ident => $doc:literal),+ $(,)?) => {
        $(
            static $slot: (AtomicU64, AtomicU64, AtomicU64) =
                (AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0));
        )+

        /// Which phase a measured span belongs to.
        #[derive(Copy, Clone, Debug, PartialEq, Eq)]
        pub enum Phase { $(#[doc = $doc] $name,)+ }

        impl Phase {
            #[cfg(feature = "alloc-stats")]
            fn slot(self) -> &'static (AtomicU64, AtomicU64, AtomicU64) {
                match self { $(Phase::$name => &$slot,)+ }
            }
        }

        /// Read every span.
        pub fn spans() -> Vec<(&'static str, AllocSpan)> {
            vec![$((
                stringify!($name),
                AllocSpan {
                    allocations: $slot.0.load(Ordering::Relaxed),
                    entries: $slot.1.load(Ordering::Relaxed),
                    retained: $slot.2.load(Ordering::Relaxed),
                },
            ),)+]
        }
    };
}

spans! {
    SUPERTYPES / Supertypes => "Walking a type's parameterized supertype closure.",
    SUBTYPE / Subtype => "One subtype check.",
    PARSE / Parse => "Full parse of one file into a green tree.",
    ITEM_TREE / ItemTree => "Extracting one file's item tree.",
    LOWER / Lower => "Lowering one function body to HIR.",
    INFERENCE / Inference => "Inferring one function body, end to end.",
    DIAGNOSTICS / Diagnostics => "The whole diagnostic catalog for one file.",
    TYPE_INTERN / TypeIntern => "Interning one `Type` — including building its argument slice.",
    EVAL_ONE / EvalOne => "Evaluating one expression node in the worklist walk.",
    EVAL_PATH / EvalPath => "Resolving one bare-name path expression.",
    RESOLVE_NAME_IN_BODY / ResolveNameInBody =>
        "One `resolve_name_in_body` lookup: the scope-and-supertype walk for a bare name.",
}

/// Run `f`, charging the allocations it makes to `phase`.
///
/// Compiled away entirely unless the `alloc-stats` feature is on. The counting
/// itself is two relaxed atomics per allocation and two atomic loads per span,
/// on paths entered tens of millions of times per run — measured at ~2.7% — so
/// leaving it always-on would tax every future benchmark with the cost of the
/// instrument. Enable it to attribute, not to run.
///
/// Nested spans of the same phase would double-count, so only outermost entry
/// points should be wrapped. Cross-phase nesting is expected and intended:
/// inferring a body contains its subtype checks, so their totals overlap and
/// must not be summed.
///
/// **Valid under a thread pool.** Attribution is taken from this thread's own
/// counters, so a span charges only what the thread running it allocated; the
/// per-phase totals are then the sum across every worker that entered the span,
/// which is the number wanted. Only the *process* totals are global.
///
/// `retained` is this thread's gross minus this thread's frees. Memory
/// allocated on one worker and freed on another therefore shows as retained by
/// the allocating span, which is the honest reading — that memory did outlive
/// the span that made it.
#[cfg(feature = "alloc-stats")]
pub fn measure_allocs<T>(phase: Phase, f: impl FnOnce() -> T) -> T {
    let (Some(alloc_before), Some(dealloc_before)) = (local_allocations(), local_deallocations())
    else {
        // Thread-local storage is gone (thread teardown). Run the work; record
        // nothing rather than a number taken from the wrong counters.
        return f();
    };
    let out = f();
    let (Some(alloc_after), Some(dealloc_after)) = (local_allocations(), local_deallocations())
    else {
        return out;
    };
    let gross = alloc_after.saturating_sub(alloc_before);
    let freed = dealloc_after.saturating_sub(dealloc_before);
    let slot = phase.slot();
    slot.0.fetch_add(gross, Ordering::Relaxed);
    slot.1.fetch_add(1, Ordering::Relaxed);
    // Whatever the span allocated and did not free is still live when it ends.
    // Nested spans of *other* phases are included, which is the same overlap
    // the gross figure already carries.
    slot.2
        .fetch_add(gross.saturating_sub(freed), Ordering::Relaxed);
    out
}

/// No-op form: with the feature off this inlines to a direct call to `f`.
#[cfg(not(feature = "alloc-stats"))]
#[inline(always)]
pub fn measure_allocs<T>(_phase: Phase, f: impl FnOnce() -> T) -> T {
    f()
}

#[cfg(all(test, feature = "alloc-stats"))]
mod tests {
    use super::*;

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
        let (_, span) = spans()
            .into_iter()
            .find(|(name, _)| *name == "TypeIntern")
            .unwrap();
        assert_eq!(span.allocations, 3);
        assert_eq!(span.retained, 0);
    }
}
