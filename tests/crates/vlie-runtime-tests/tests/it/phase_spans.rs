// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

use vlie_runtime::counters::AnalysisPhase;
use vlie_runtime::phase_spans::{
    PhaseTimeline, enable, enter, is_enabled, phase_span, phase_times,
};
use vlie_runtime_tests::{is_child, run_again};

fn at(start: Instant, milliseconds: u64) -> Instant {
    start + Duration::from_millis(milliseconds)
}

fn charge(phase: AnalysisPhase, milliseconds: u64) -> Option<(AnalysisPhase, Duration)> {
    Some((phase, Duration::from_millis(milliseconds)))
}

/// Spans are off until they are asked for. A span that was opened before then
/// is no span.
#[test]
fn spans_are_off_until_they_are_enabled() {
    if !is_child() {
        run_again("phase_spans::spans_are_off_until_they_are_enabled", |_| {});
        return;
    }
    assert!(!is_enabled());
    let early = enter(AnalysisPhase::Parsing);
    assert_eq!(phase_span(AnalysisPhase::Parsing, || 7), 7);
    enable();
    assert!(is_enabled());
    drop(early);
    assert!(phase_times().iter().all(|(_, time)| time.is_zero()));
}

/// A nested span's time is charged to the nested phase alone.
#[test]
fn nested_time_goes_to_the_innermost_phase() {
    use AnalysisPhase::{Inference, Parsing};

    let start = Instant::now();
    let mut timeline = PhaseTimeline::default();
    let outer = timeline.start(Inference, start).unwrap();
    let inner = timeline.start(Parsing, at(start, 4)).unwrap();
    assert_eq!(timeline.finish(&inner, at(start, 12)), charge(Parsing, 8));
    assert_eq!(timeline.finish(&outer, at(start, 14)), charge(Inference, 6));
}

/// A phase that forces itself again is charged once for each instant.
#[test]
fn a_phase_inside_itself_is_charged_once() {
    use AnalysisPhase::Resolution;
    let start = Instant::now();
    let mut timeline = PhaseTimeline::default();
    let outer = timeline.start(Resolution, start).unwrap();
    let inner = timeline.start(Resolution, at(start, 2)).unwrap();
    assert_eq!(timeline.finish(&inner, at(start, 6)), charge(Resolution, 4));
    assert_eq!(
        timeline.finish(&outer, at(start, 10)),
        charge(Resolution, 6)
    );
}

#[test]
fn the_phases_are_reported_in_pipeline_order() {
    assert_eq!(phase_times().map(|(phase, _)| phase), AnalysisPhase::ALL);
}

/// The real guard closes during unwinding and leaves the next phase independent.
#[test]
fn an_unwound_span_is_closed() {
    use AnalysisPhase::{Flow, Lexing};
    if !is_child() {
        run_again("phase_spans::an_unwound_span_is_closed", |_| {});
        return;
    }
    enable();
    // Observe at least one monotonic clock tick inside each real guard.
    let tick = || {
        let started = Instant::now();
        while started.elapsed().is_zero() {
            std::hint::spin_loop();
        }
    };
    let unwound = std::panic::catch_unwind(|| {
        let _span = enter(Flow);
        tick();
        panic!("cancelled");
    });
    assert!(unwound.is_err());
    let after_unwind = phase_times();
    assert!(!after_unwind[Flow.index()].1.is_zero());
    assert!(after_unwind[Lexing.index()].1.is_zero());
    assert_eq!(
        phase_span(Lexing, || {
            tick();
            42
        }),
        42
    );
    let after_next = phase_times();
    assert_eq!(after_next[Flow.index()], after_unwind[Flow.index()]);
    assert!(after_next[Lexing.index()].1 > after_unwind[Lexing.index()].1);
}

/// A stale inner frame cannot close a new frame at the same stack depth.
#[test]
fn a_guard_dropped_after_its_outer_span_leaves_the_others_open() {
    use AnalysisPhase::{Collection, Inference, ItemTree, Parsing, SemanticChecks};

    let start = Instant::now();
    let mut timeline = PhaseTimeline::default();
    let outermost = timeline.start(Collection, start).unwrap();
    let outer = timeline.start(SemanticChecks, at(start, 1)).unwrap();
    let stale = timeline.start(ItemTree, at(start, 2)).unwrap();
    assert_eq!(
        timeline.finish(&outer, at(start, 3)),
        charge(SemanticChecks, 2)
    );
    let parent = timeline.start(Inference, at(start, 4)).unwrap();
    let child = timeline.start(Parsing, at(start, 5)).unwrap();
    assert_eq!(timeline.finish(&stale, at(start, 6)), None);
    assert_eq!(timeline.finish(&child, at(start, 8)), charge(Parsing, 3));
    assert_eq!(
        timeline.finish(&parent, at(start, 10)),
        charge(Inference, 3)
    );
    assert_eq!(
        timeline.finish(&outermost, at(start, 14)),
        charge(Collection, 6)
    );
}

#[test]
fn a_frame_belongs_only_to_its_timeline() {
    use AnalysisPhase::Parsing;
    let start = Instant::now();
    let mut first = PhaseTimeline::default();
    let mut second = PhaseTimeline::default();
    let foreign = first.start(Parsing, start).unwrap();
    let local = second.start(Parsing, start).unwrap();
    assert_eq!(second.finish(&foreign, at(start, 1)), None);
    assert_eq!(second.finish(&local, at(start, 2)), charge(Parsing, 2));
    assert_eq!(second.finish(&local, at(start, 3)), None);
    assert_eq!(first.finish(&foreign, at(start, 3)), charge(Parsing, 3));
}

/// A query can still run while its thread ends, when the spans of the thread
/// are gone. It runs unmeasured.
#[test]
fn a_span_opened_while_its_thread_ends_runs_its_work() {
    struct Last(std::sync::mpsc::Sender<u32>);
    impl Drop for Last {
        fn drop(&mut self) {
            let result = phase_span(AnalysisPhase::Lexing, || 7);
            self.0.send(result).unwrap();
        }
    }
    thread_local! {
        static LAST: std::cell::OnceCell<Last> = const { std::cell::OnceCell::new() };
    }
    enable();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        LAST.with(|last| assert!(last.set(Last(sender)).is_ok()));
        phase_span(AnalysisPhase::Lexing, || ());
    })
    .join()
    .unwrap();
    assert_eq!(receiver.recv().unwrap(), 7);
}
