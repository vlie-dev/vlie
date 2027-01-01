// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;
use vlie_runtime::counters::AnalysisPhase;
use vlie_runtime::phase_spans::{enable, phase_span, phase_times};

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
