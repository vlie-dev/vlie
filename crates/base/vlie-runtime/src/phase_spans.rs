// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Time per analysis phase, charged to the innermost phase on each thread.
//!
//! Salsa runs the phases lazily and interleaved: inferring a body forces its
//! file's parse, the parse forces lexing, and a semantic check forces
//! inference. A timer around each entry point would count the parse inside the
//! inference that forced it. So each thread keeps a stack of open spans, and a
//! span that closes charges its parent with its whole duration as child time;
//! a phase's total is the sum of its spans' self time, which never counts the
//! same instant twice.
//!
//! Off by default, like the `alloc-stats` spans beside it, because two clock
//! reads and a stack push per span are measurable on paths entered millions of
//! times. With spans off, [`phase_span`] costs one relaxed load. `vlie check`
//! turns them on under `VLIE_PHASES=1`.
//!
//! Totals sum every worker's self time, so above one worker they are thread
//! time, not wall time, and a worker blocked on a query another worker is
//! computing charges the wait to its own open phase. Phase timings are compared
//! at `--jobs 1` for that reason (REQ-3917).

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::counters::AnalysisPhase;

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Self time per phase, in nanoseconds, indexed by [`AnalysisPhase::index`].
static SELF_NANOS: [AtomicU64; AnalysisPhase::ALL.len()] =
    [const { AtomicU64::new(0) }; AnalysisPhase::ALL.len()];

/// One open span on this thread.
struct Frame {
    phase: AnalysisPhase,
    started: Instant,
    /// Time spent in spans nested inside this one, which this span's own
    /// phase is not charged for.
    children: Duration,
}

thread_local! {
    static STACK: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
}

/// Turn phase spans on for the rest of the process.
pub fn enable() {
    ENABLED.store(true, Ordering::Relaxed);
}

/// Whether phase spans are on.
#[inline]
pub fn is_enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Run `f`, charging the time it takes, minus the time of any span nested
/// inside it, to `phase`.
#[inline]
pub fn phase_span<T>(phase: AnalysisPhase, f: impl FnOnce() -> T) -> T {
    let _span = enter(phase);
    f()
}

/// Open a span of `phase` that closes when the returned guard drops, for a
/// function whose whole body is one span.
#[inline]
pub fn enter(phase: AnalysisPhase) -> PhaseSpan {
    if !is_enabled() {
        return PhaseSpan { depth: None };
    }
    PhaseSpan::open(phase)
}

/// Self time charged to each phase so far, in [`AnalysisPhase::ALL`] order.
pub fn phase_times() -> [(AnalysisPhase, Duration); AnalysisPhase::ALL.len()] {
    AnalysisPhase::ALL.map(|phase| {
        (
            phase,
            Duration::from_nanos(SELF_NANOS[phase.index()].load(Ordering::Relaxed)),
        )
    })
}

/// An open phase span, closed when dropped, so a span unwound by a Salsa
/// cancellation still leaves the stack balanced.
#[must_use = "a span closes when this guard drops"]
pub struct PhaseSpan {
    /// Stack depth before this span was pushed; `None` when spans are off or
    /// thread-local storage was already gone, and nothing was pushed.
    depth: Option<usize>,
}

impl PhaseSpan {
    fn open(phase: AnalysisPhase) -> Self {
        let depth = STACK
            .try_with(|stack| {
                let mut stack = stack.borrow_mut();
                let depth = stack.len();
                stack.push(Frame {
                    phase,
                    started: Instant::now(),
                    children: Duration::ZERO,
                });
                depth
            })
            .ok();
        PhaseSpan { depth }
    }
}

impl Drop for PhaseSpan {
    fn drop(&mut self) {
        let Some(depth) = self.depth else {
            return;
        };
        let _ = STACK.try_with(|stack| {
            let mut stack = stack.borrow_mut();
            // Spans close in LIFO order, so anything above `depth` is a span
            // whose guard was never dropped; discard it rather than charge it.
            stack.truncate(depth + 1);
            let Some(frame) = stack.pop() else {
                return;
            };
            let elapsed = frame.started.elapsed();
            let own = elapsed.saturating_sub(frame.children);
            SELF_NANOS[frame.phase.index()].fetch_add(
                u64::try_from(own.as_nanos()).unwrap_or(u64::MAX),
                Ordering::Relaxed,
            );
            if let Some(parent) = stack.last_mut() {
                parent.children += elapsed;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A nested span's time is charged to the nested phase alone, so the
    /// outer phase's total is its own time and the two never overlap.
    #[test]
    fn nested_time_goes_to_the_innermost_phase() {
        enable();
        let before = phase_times();
        phase_span(AnalysisPhase::Inference, || {
            phase_span(AnalysisPhase::Parsing, || {
                std::thread::sleep(Duration::from_millis(20));
            });
        });
        let after = phase_times();

        let grew = |phase: AnalysisPhase| after[phase.index()].1 - before[phase.index()].1;
        assert!(grew(AnalysisPhase::Parsing) >= Duration::from_millis(20));
        assert!(grew(AnalysisPhase::Inference) < Duration::from_millis(20));
    }
}
