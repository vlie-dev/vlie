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
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::counters::AnalysisPhase;

static ENABLED: AtomicBool = AtomicBool::new(false);
static TIMELINE_SERIAL: AtomicU64 = AtomicU64::new(0);

/// Self time per phase, in nanoseconds, indexed by [`AnalysisPhase::index`].
static SELF_NANOS: [AtomicU64; AnalysisPhase::ALL.len()] =
    [const { AtomicU64::new(0) }; AnalysisPhase::ALL.len()];

/// One open span on this thread.
struct Frame {
    serial: u64,
    phase: AnalysisPhase,
    started: Instant,
    /// Time spent in spans nested inside this one, which this span's own
    /// phase is not charged for.
    children: Duration,
}

/// A phase frame in its original timeline. Its serial distinguishes it
/// from later frames at the same stack depth.
pub struct PhaseFrame {
    timeline: u64,
    depth: usize,
    serial: u64,
}

/// Accounts for nested phases on one monotonic timeline. The caller supplies
/// the start and end instants and receives each completed frame's self time.
/// Each timeline owns the frames returned by its `start` method.
pub struct PhaseTimeline {
    identity: Option<u64>,
    frames: Vec<Frame>,
    serial: u64,
}

impl Default for PhaseTimeline {
    fn default() -> Self {
        Self {
            identity: TIMELINE_SERIAL
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |serial| {
                    serial.checked_add(1)
                })
                .ok(),
            frames: Vec::new(),
            serial: 0,
        }
    }
}

impl PhaseTimeline {
    /// Begin accounting for a phase. Returns `None` if the serial space has
    /// been exhausted, so a previously issued frame can never be reused.
    pub fn start(&mut self, phase: AnalysisPhase, now: Instant) -> Option<PhaseFrame> {
        self.serial = self.serial.checked_add(1)?;
        let frame = PhaseFrame {
            timeline: self.identity?,
            depth: self.frames.len(),
            serial: self.serial,
        };
        self.frames.push(Frame {
            serial: frame.serial,
            phase,
            started: now,
            children: Duration::ZERO,
        });
        Some(frame)
    }

    /// Finish an open frame, returning its phase and self time. If an outer
    /// frame ends early, its still-open children are discarded. Their stale
    /// handles cannot end any newly opened frame, and finishing an already
    /// closed frame returns no charge.
    pub fn finish(
        &mut self,
        frame: &PhaseFrame,
        now: Instant,
    ) -> Option<(AnalysisPhase, Duration)> {
        if self.identity != Some(frame.timeline) {
            return None;
        }
        let current = self.frames.get(frame.depth)?;
        if current.serial != frame.serial {
            return None;
        }
        self.frames.truncate(frame.depth + 1);
        let current = self.frames.pop()?;
        let elapsed = now.saturating_duration_since(current.started);
        let own = elapsed.saturating_sub(current.children);
        if let Some(parent) = self.frames.last_mut() {
            parent.children = parent.children.saturating_add(elapsed);
        }
        Some((current.phase, own))
    }
}

thread_local! {
    static STACK: RefCell<PhaseTimeline> = RefCell::new(PhaseTimeline::default());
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
        return PhaseSpan {
            frame: None,
            thread: PhantomData,
        };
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
    /// Identity of the opened span; `None` when spans are off or
    /// thread-local storage was already gone, and nothing was pushed.
    frame: Option<PhaseFrame>,
    /// A frame belongs to the stack of the thread that opened it.
    thread: PhantomData<Rc<()>>,
}

impl PhaseSpan {
    fn open(phase: AnalysisPhase) -> Self {
        let frame = STACK
            .try_with(|stack| stack.borrow_mut().start(phase, Instant::now()))
            .ok()
            .flatten();
        PhaseSpan {
            frame,
            thread: PhantomData,
        }
    }
}

impl Drop for PhaseSpan {
    fn drop(&mut self) {
        let Some(frame) = self.frame.take() else {
            return;
        };
        let _ = STACK.try_with(|stack| {
            let Some((phase, own)) = stack.borrow_mut().finish(&frame, Instant::now()) else {
                return;
            };
            SELF_NANOS[phase.index()].fetch_add(
                u64::try_from(own.as_nanos()).unwrap_or(u64::MAX),
                Ordering::Relaxed,
            );
        });
    }
}
