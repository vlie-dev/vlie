// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Process-global allocation counters, and scoped attribution for them.
//!
//! `vlie check` on vavr issues ~169 million allocations totalling ~55.9 GiB for
//! 4.7 MiB of source — roughly 1,300 per line of code, and about 12,000×
//! amplification. At a typical 10–20 ns per allocate/free pair that is a third
//! to two thirds of analysis time, which makes it the largest single known
//! cost.
//!
//! A total is not a diagnosis, though. These counters exist so the question
//! "*where*" gets an integer answer rather than a plausible story: the pattern
//! that has worked repeatedly on this codebase is to count the thing, not to
//! time it or to reason about it. Ratios computed from unrelated totals are not
//! evidence — "286 allocations per subtype check" was arithmetic, and the
//! subtype checker contains three allocation-shaped calls.
//!
//! The global allocator lives in the binary crate, so it registers itself here
//! via [`record_alloc`]; library crates read the counter through [`allocations`]
//! and attribute spans with [`measure_allocs`].
//!
//! Two counters, deliberately: process-wide atomics for the totals, and a
//! thread-local pair that spans are attributed from. A span measures an interval
//! on one thread, so charging it from a global counter would fold in every other
//! worker's allocations — under a 16-worker pool that reported one span at 688%
//! of the process total.

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

static ALLOC_COUNT: AtomicU64 = AtomicU64::new(0);
static ALLOC_BYTES: AtomicU64 = AtomicU64::new(0);
static DEALLOC_COUNT: AtomicU64 = AtomicU64::new(0);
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
    /// during the same wall-clock window: a 16-worker run once reported the
    /// `Inference` span at 688% of the process total, which is the signature of
    /// that mistake rather than of anything real.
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

/// Deallocations observed since process start.
///
/// The gap between this and [`allocations`] over a bounded span is what decides
/// whether a bump arena can help there: an arena reclaims memory that dies with
/// the span, and can do nothing for memory the span *returns*. `InferenceResult`
/// is a tracked query's return value holding five `ArenaMap`s, an `FxHashMap`,
/// an `FxHashSet` and a `Vec<Diagnostic>` — all retained — so the split between
/// scratch and retained is the whole question for #503.
#[inline]
pub fn deallocations() -> u64 {
    DEALLOC_COUNT.load(Ordering::Relaxed)
}

/// Record one deallocation of `size` bytes.
#[cfg(feature = "alloc-stats")]
#[inline]
pub fn record_dealloc(size: usize) {
    DEALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
    LIVE_BYTES.fetch_sub(size as i64, Ordering::Relaxed);
    let _ = LOCAL_DEALLOCS.try_with(|c| c.set(c.get() + 1));
}

/// No-op form.
#[cfg(not(feature = "alloc-stats"))]
#[inline(always)]
pub fn record_dealloc(_size: usize) {}

/// Record a reallocation from `old_size` to `new_size` bytes.
///
/// Counted as one request for `new_size` bytes. On success, the live
/// figure moves by the difference alone as the old block is released in
/// the same call. On failure, the old block remains live.
#[cfg(feature = "alloc-stats")]
#[inline]
pub fn record_realloc(old_size: usize, new_size: usize, succeeded: bool) {
    ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
    ALLOC_BYTES.fetch_add(new_size as u64, Ordering::Relaxed);
    if succeeded {
        LIVE_BYTES.fetch_add(new_size as i64 - old_size as i64, Ordering::Relaxed);
        let _ = LOCAL_ALLOCS.try_with(|c| c.set(c.get() + 1));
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
    CALL_RESOLUTION / CallResolution =>
        "Resolving a call signature, including candidate collection.",
    OVERLOAD / Overload => "Overload applicability and most-specific selection.",
    SUPERTYPES / Supertypes => "Walking a type's parameterized supertype closure.",
    SUBTYPE / Subtype => "One subtype check.",
    PARSE / Parse => "Full parse of one file into a green tree.",
    ITEM_TREE / ItemTree => "Extracting one file's item tree.",
    LOWER / Lower => "Lowering one function body to HIR.",
    INFERENCE / Inference => "Inferring one function body, end to end.",
    DIAGNOSTICS / Diagnostics => "The whole diagnostic catalog for one file.",
    TYPE_INTERN / TypeIntern => "Interning one `Type` — including building its argument slice.",
    TYPE_KIND_READ / TypeKindRead => "Reading a `Type`'s kind, which clones it today.",
    EVAL_ONE / EvalOne => "Evaluating one expression node in the worklist walk.",
    EVAL_PATH / EvalPath => "Resolving one bare-name path expression.",
    RESOLVE_NAME_IN_BODY / ResolveNameInBody =>
        "One `resolve_name_in_body` lookup: the scope-and-supertype walk for a bare name.",
    INFER_EXPR / InferExpr => "Inferring one expression, recursively.",
    SUBSTITUTE / Substitute => "Substituting type parameters in one type.",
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
/// points should be wrapped. Cross-phase nesting is expected and intended: a
/// call resolution legitimately contains overload selection, so their totals
/// overlap and must not be summed.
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
