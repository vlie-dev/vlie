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

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Nanoseconds spent inside stub decode paths since process start.
static DECODE_NANOS: AtomicU64 = AtomicU64::new(0);

/// Run `f`, charging its wall time to the stub-decode total.
///
/// Not reentrant by design: the callers are the two outermost decode entry
/// points, and nesting them would double-count. `cached_jar_class_index` is
/// called from `lookup_class_stub` only on the `.kotlin_builtins` path, where
/// it is the sole cost, so the outer call is not itself timed.
pub(crate) fn measure_decode<T>(f: impl FnOnce() -> T) -> T {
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

/// Reset the counter. For tests that assert on a single decode.
pub fn reset_stub_decode_elapsed() {
    DECODE_NANOS.store(0, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measure_decode_accumulates_and_resets() {
        reset_stub_decode_elapsed();
        assert_eq!(stub_decode_elapsed(), Duration::ZERO);

        let out = measure_decode(|| {
            std::thread::sleep(Duration::from_millis(5));
            41 + 1
        });

        assert_eq!(out, 42);
        let first = stub_decode_elapsed();
        assert!(
            first >= Duration::from_millis(5),
            "decode time must be charged to the counter, got {first:?}"
        );

        measure_decode(|| std::thread::sleep(Duration::from_millis(5)));
        assert!(
            stub_decode_elapsed() > first,
            "a second decode must add to the total, not replace it"
        );

        reset_stub_decode_elapsed();
        assert_eq!(stub_decode_elapsed(), Duration::ZERO);
    }
}
