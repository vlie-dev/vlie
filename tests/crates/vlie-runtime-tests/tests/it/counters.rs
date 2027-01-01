// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;
use vlie_runtime::counters::{AnalysisPhase, WorkCount, delta};

/// `record_check` indexes by discriminant, which is only sound while the
/// enum and `ALL` list the kinds in the same order.
#[test]
fn every_kind_indexes_its_own_slot() {
    for (index, &kind) in DiagnosticKind::ALL.iter().enumerate() {
        assert_eq!(kind as usize, index, "{} is out of order", kind.name());
    }
}

#[test]
fn phase_names_round_trip() {
    for phase in AnalysisPhase::ALL {
        assert_eq!(AnalysisPhase::from_name(phase.name()), Some(phase));
        assert_eq!(AnalysisPhase::ALL[phase.index()], phase);
    }
}

#[test]
fn delta_subtracts_by_name() {
    let count = |name, value| WorkCount {
        phase: AnalysisPhase::Parsing,
        name,
        value,
    };
    let before = [count("a", 3), count("b", 1)];
    let after = [count("a", 5), count("b", 1), count("c", 2)];

    let values: Vec<u64> = delta(&before, &after).iter().map(|c| c.value).collect();

    assert_eq!(values, [2, 0, 2]);
}
