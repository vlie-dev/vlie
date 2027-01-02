// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use vlie_bench_harness::budgets::Budget;
use vlie_bench_harness::facts::schema::Pos;
use vlie_bench_harness::outcome::{Outcome, Tally};
use vlie_bench_harness::record::Bound;
use vlie_bench_harness::soak::{
    COMPLETION_EVERY, EDITS, PACE, WINDOW, space_edit, within_memory_budget,
};
use vlie_bench_harness::stats::{Distribution, Tail};

/// Each row's threshold is the figure its requirement states, and whether the
/// requirement says "within" (reaching it passes) or "under".
#[test]
fn every_budget_holds_its_requirements_threshold() {
    use Budget::*;
    for (name, budget, limit, bound) in [
        ("REQ-9881", Syntax, 20, Bound::at_most(0.02)),
        ("REQ-9882", Semantics, 50, Bound::at_most(0.05)),
        ("REQ-1478", WarmHover, 50, Bound::below(0.05)),
        ("REQ-1345", Typing, 50, Bound::at_most(0.05)),
        ("REQ-3900", PrivateReferences, 20, Bound::below(0.02)),
        ("REQ-1339", PackageReferences, 50, Bound::below(0.05)),
        ("REQ-1340", PublicReferences, 200, Bound::below(0.2)),
        ("REQ-1338", ColdPublicReferences, 5000, Bound::below(5.0)),
        ("REQ-8385", SemanticTokens, 20, Bound::below(0.02)),
        ("REQ-1380", ColdFullTokens, 30, Bound::at_most(0.03)),
        ("REQ-1381", CachedDeltaTokens, 5, Bound::at_most(0.005)),
        ("REQ-1365", Hover, 100, Bound::at_most(0.1)),
        ("REQ-3902", Formatting, 100, Bound::below(0.1)),
        ("REQ-9894", ColdStart, 1000, Bound::at_most(1.0)),
        ("REQ-9883", Keystroke, 5, Bound::at_most(0.005)),
        ("REQ-4014", MemoryGrowth, 10, Bound::at_most(10.0)),
    ] {
        assert_eq!(budget.limit(), limit, "{name}");
        assert_eq!(budget.bound(), bound, "{name}");
    }
    assert_eq!(Budget::Hover.seconds(), 0.1);
}

#[test]
fn a_bound_admits_its_limit_only_when_inclusive() {
    for (value, at_most, below) in [(0.9, true, true), (1.0, true, false), (1.1, false, false)] {
        assert_eq!(Bound::at_most(1.0).admits(value), at_most, "{value}");
        assert_eq!(Bound::below(1.0).admits(value), below, "{value}");
    }
    assert!(!Bound::at_most(1.0).admits(f64::NAN));
}

#[test]
fn a_tally_counts_each_outcome_and_prints_them_in_one_order() {
    let mut tally = Tally::default();
    assert_eq!(tally.to_string(), "passed 0/0");
    assert_eq!((tally.total(), tally.count(Outcome::Failed)), (0, 0));
    for outcome in Outcome::ALL.into_iter().rev() {
        tally.add(outcome);
    }
    tally.add(Outcome::Failed);
    assert_eq!(tally.count(Outcome::Failed), 2);
    assert_eq!(tally.total(), 10);
    assert_eq!(
        tally.to_string(),
        "passed 1/10, failed 2, stale 1, timeout 1, error 1, crashed 1, \
         not offered 1, cached 1, no site 1"
    );
}

#[test]
fn outcomes_keep_their_record_names() {
    let names: Vec<String> = Outcome::ALL
        .iter()
        .map(|o| serde_json::to_string(o).unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "passed",
            "failed",
            "stale",
            "timeout",
            "error",
            "crashed",
            "not-offered",
            "cached",
            "no-site"
        ]
        .map(|n| format!("\"{n}\""))
    );
}

#[test]
fn a_p95_needs_twenty_samples_and_a_p99_a_hundred() {
    for (count, p95, p99) in [
        (19, Tail::Max(19.0), Tail::Max(19.0)),
        (20, Tail::Estimate(19.0), Tail::Max(20.0)),
        (99, Tail::Estimate(95.0), Tail::Max(99.0)),
        (100, Tail::Estimate(95.0), Tail::Estimate(99.0)),
    ] {
        let run: Vec<f64> = (1..=count).rev().map(f64::from).collect();
        let d = Distribution::pooled(&[run]).unwrap();
        assert_eq!((d.p95, d.p99), (p95, p99), "count: {count}");
    }
}

#[test]
fn a_median_is_the_sample_at_the_rounded_up_rank() {
    for (samples, p50) in [
        (vec![7.0], 7.0),
        (vec![2.0, 1.0], 1.0),
        (vec![3.0, 1.0, 2.0], 2.0),
        (vec![4.0, 3.0, 2.0, 1.0], 2.0),
    ] {
        let d = Distribution::pooled(std::slice::from_ref(&samples)).unwrap();
        assert_eq!(d.p50, p50, "samples: {samples:?}");
    }
}

#[test]
fn samples_that_are_not_finite_are_not_pooled() {
    let runs = [vec![f64::INFINITY, 2.0], vec![f64::NAN, 1.0]];
    let d = Distribution::pooled(&runs).unwrap();
    assert_eq!((d.count, d.max), (2, 2.0));
    assert_eq!(Distribution::pooled(&[]), None);
}

/// REQ-4014: the last window may hold up to 10% more than the first.
#[test]
fn memory_growth_is_admitted_up_to_ten_percent() {
    for (first, last, within) in [
        (100, 100, true),
        (100, 110, true),
        (100, 111, false),
        (100, 1, true),
        (0, 0, false),
        (0, 5, false),
        (5, 0, false),
        (u64::MAX, u64::MAX, true),
        (u64::MAX / 2, u64::MAX, false),
    ] {
        assert_eq!(
            within_memory_budget(first, last),
            within,
            "first {first}, last {last}"
        );
    }
}

#[test]
fn an_even_edit_inserts_a_space_and_the_next_removes_it() {
    assert_eq!(space_edit(0, 3), (Pos(3, 0), Pos(3, 0), " "));
    assert_eq!(space_edit(1, 3), (Pos(3, 0), Pos(3, 1), ""));
    assert_eq!(space_edit(4998, 0), (Pos(0, 0), Pos(0, 0), " "));
}

/// REQ-3964: 5,000 edits 150 ms apart, in ten windows.
#[test]
fn the_soak_schedule_is_the_required_one() {
    assert_eq!((EDITS, WINDOW, COMPLETION_EVERY), (5000, 500, 10));
    assert_eq!(PACE, Duration::from_millis(150));
}
