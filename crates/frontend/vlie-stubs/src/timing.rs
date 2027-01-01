// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Process-global accounting for time spent decoding bytecode stubs.
//!
//! `vlie check` reports a per-phase breakdown, but decoding the classpath is
//! *lazy*: a jar is indexed, and a `.class` parsed, only when analysis first
//! asks for a type it declares. That work therefore lands inside the analysis
//! phase and is invisible in it — on a cold `~/.cache/vlie/stubs` it can be
//! most of the number. hikaricp analyzes 3.6× slower per line than disruptor
//! on *simpler* code while carrying 3.6× the jars, which is the shape of a
//! classpath cost being misreported as an analysis cost.
//!
//! Rather than force decoding eagerly — which would change what the phase
//! measures instead of explaining it — the decode paths report their own time
//! here, and the CLI subtracts it. See
//! `project/specs/SPC-0830-performance-measurement-tools.md`.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Nanoseconds spent inside stub decode paths since process start.
static DECODE_NANOS: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// Whether this thread is a prefetch worker warming archives ahead of demand.
    static BACKGROUND: Cell<bool> = const { Cell::new(false) };
}

/// Restores the thread's previous background flag, also when `f` unwinds.
struct BackgroundGuard(bool);

impl Drop for BackgroundGuard {
    fn drop(&mut self) {
        BACKGROUND.with(|flag| flag.set(self.0));
    }
}

/// Exclude concurrent prefetch work from the analysis-side decode total.
pub(crate) fn in_background<T>(f: impl FnOnce() -> T) -> T {
    let _restore = BackgroundGuard(BACKGROUND.replace(true));
    f()
}

/// Run `f`, charging its wall time to the stub-decode total.
///
/// Not reentrant by design: the callers are the two outermost decode entry
/// points, and nesting them would double-count. `cached_jar_class_index` is
/// called from `lookup_class_stub` only on the `.kotlin_builtins` path, where
/// it is the sole cost, so the outer call is not itself timed.
pub(crate) fn measure_decode<T>(f: impl FnOnce() -> T) -> T {
    if BACKGROUND.get() {
        return f();
    }
    let started = Instant::now();
    let out = f();
    DECODE_NANOS.fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
    out
}

/// Total time charged to stub decoding so far in this process.
///
/// This is a sum of intervals, not a wall-clock span. Single-threaded they are
/// the same thing. Once analysis runs on a pool (see the parallel-analysis
/// plan, track D), concurrent decodes will overlap and this total will exceed
/// the wall time the phase actually took — at which point it becomes a measure
/// of decode *effort*, and reporting it as a share of wall time needs
/// revisiting alongside D4.
pub fn stub_decode_elapsed() -> Duration {
    Duration::from_nanos(DECODE_NANOS.load(Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_decode_is_not_charged_to_analysis() {
        assert!(!BACKGROUND.get());
        in_background(|| {
            assert!(in_background(|| measure_decode(|| BACKGROUND.get())));
            assert!(BACKGROUND.get());
        });
        assert!(!BACKGROUND.get());
        let result = std::panic::catch_unwind(|| in_background(|| panic!("cancelled")));
        assert!(result.is_err());
        assert!(!BACKGROUND.get());
    }
}
