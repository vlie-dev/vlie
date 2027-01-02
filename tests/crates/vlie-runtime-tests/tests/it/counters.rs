// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;
use vlie_runtime::counters::{
    AnalysisPhase, Counter, WorkCount, check_executions, delta, record_check, record_stage,
};

/// `record_check` indexes by discriminant, which is only sound while the
/// enum and `ALL` list the kinds in the same order.
#[test]
fn every_kind_indexes_its_own_slot() {
    for (index, &kind) in DiagnosticKind::ALL.iter().enumerate() {
        assert_eq!(kind as usize, index, "{} is out of order", kind.name());
    }
}

/// The names stand in reports and in the recorded counts of CI, and the order
/// is the one that reports list.
#[test]
fn phases_are_listed_in_pipeline_order_under_their_names() {
    let names = AnalysisPhase::ALL.map(AnalysisPhase::name);
    assert_eq!(
        names,
        [
            "lexing",
            "parsing",
            "item-tree",
            "resolution",
            "inference",
            "flow",
            "semantic-checks",
            "collection",
        ]
    );
    for (index, phase) in AnalysisPhase::ALL.into_iter().enumerate() {
        assert_eq!(phase.index(), index);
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

fn work(phase: AnalysisPhase, name: &'static str, value: u64) -> WorkCount {
    WorkCount { phase, name, value }
}

/// Snapshots of another build can list the counters in another order, and a
/// count never goes below zero.
#[test]
fn delta_finds_a_counter_wherever_it_stood_before() {
    let (parsing, flow) = (AnalysisPhase::Parsing, AnalysisPhase::Flow);
    let before = [
        work(parsing, "gone", 9),
        work(flow, "b", 1),
        work(parsing, "a", 3),
        work(flow, "c", 7),
    ];
    let after = [
        work(parsing, "a", 5),
        work(flow, "b", 4),
        work(flow, "c", 6),
        work(parsing, "new", 2),
    ];
    assert_eq!(
        delta(&before, &after),
        [
            work(parsing, "a", 2),
            work(flow, "b", 3),
            work(flow, "c", 0),
            work(parsing, "new", 2),
        ]
    );
    assert_eq!(delta(&[], &after), after);
    assert!(delta(&before, &[]).is_empty());
}

#[test]
fn a_counter_sums_what_every_thread_adds() {
    let counter = Counter::default();
    assert_eq!(counter.get(), 0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..1000 {
                    counter.incr();
                }
                counter.add(5);
                counter.add(0);
            });
        }
    });
    assert_eq!(counter.get(), 4 * 1005);
}

/// The counters that a layer's crate declares.
mod layer {
    vlie_runtime::work_counters! {
        TOKENS (Lexing) => "tokens", "Tokens produced.";
        NODES (Parsing) => "nodes", "Nodes built.";
    }
}

#[test]
fn a_snapshot_lists_the_declared_counters_in_order() {
    let before = layer::snapshot();
    layer::NODES.add(3);
    layer::TOKENS.incr();
    assert_eq!(
        delta(&before, &layer::snapshot()),
        [
            work(AnalysisPhase::Lexing, "tokens", 1),
            work(AnalysisPhase::Parsing, "nodes", 3),
        ]
    );
}

/// The first two descriptors that `configurable` picks.
fn two(configurable: bool) -> [DiagnosticKind; 2] {
    let mut kinds = DiagnosticKind::ALL
        .iter()
        .copied()
        .filter(|kind| kind.configurable() == configurable);
    [kinds.next().unwrap(), kinds.next().unwrap()]
}

/// A stage counts for the checks that always run. One that a setting can turn
/// off counts for itself, when it runs.
#[test]
fn a_stage_counts_the_checks_that_no_setting_turns_off() {
    let (fixed, optional) = (two(false), two(true));
    let kinds = [fixed[0], fixed[1], optional[0], optional[1]];
    let counts = || kinds.map(check_executions);
    let start = counts();
    let since = || {
        let now = counts();
        [0, 1, 2, 3].map(|index| now[index] - start[index])
    };
    record_stage(&[fixed[0], optional[0]], 5);
    assert_eq!(since(), [5, 0, 0, 0]);
    record_stage(&[fixed[0], optional[0]], 0);
    record_stage(&[], 9);
    assert_eq!(since(), [5, 0, 0, 0]);
    record_check(optional[0]);
    record_check(fixed[1]);
    record_check(fixed[1]);
    assert_eq!(since(), [5, 2, 1, 0]);
}
