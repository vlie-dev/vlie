// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use vlie_xtask::ci::coverage::{
    combine::{CrateEvidence, CrateReport, Report, SCHEMA, Unit, UnitCrate},
    comparison::{Status, Unavailable, compare},
    model::{Count, Figures},
};
use vlie_xtask_verify::verify::coverage_plan::Mode;

fn evidence(name: &str, covered: u64) -> CrateEvidence {
    let count = Count { covered, total: 10 };
    CrateEvidence {
        dir: format!("crates/{name}"),
        tests: BTreeMap::from([(
            "companion".to_owned(),
            Some(BTreeSet::from([format!("it::{name}")])),
        )]),
        report: CrateReport {
            total: Figures {
                lines: count,
                regions: count,
                functions: count,
            },
            modules: BTreeMap::new(),
        },
    }
}

fn report(mode: Mode, entries: &[(&str, u64)]) -> Report {
    let mut unit = Unit::default();
    let mut comparison_crates = BTreeMap::new();
    for &(name, covered) in entries {
        let measured = evidence(name, covered);
        unit.total.add(measured.report.total);
        unit.crates.insert(
            name.to_owned(),
            UnitCrate {
                report: measured.report.clone(),
                tests: 0,
                seconds: 0.0,
            },
        );
        comparison_crates.insert(name.to_owned(), measured);
    }
    Report {
        schema: SCHEMA,
        commit: "commit".to_owned(),
        tree: "tree".to_owned(),
        mode,
        unit,
        gold: None,
        integration_tests: BTreeMap::new(),
        comparison_crates,
        gold_inputs: BTreeMap::new(),
        damaged_profiles: BTreeMap::new(),
    }
}

#[test]
fn a_fall_compares_only_the_identical_crate_subset() {
    let before = report(Mode::Full, &[("a", 8), ("other", 1)]);
    let now = report(Mode::Changed, &[("a", 5)]);
    let comparison = compare(&now, Some(&before));
    assert_eq!(comparison.status(), Status::Fell);
    assert_eq!(
        comparison.current.lines,
        Count {
            covered: 5,
            total: 10
        }
    );
    assert_eq!(
        comparison.baseline.lines,
        Count {
            covered: 8,
            total: 10
        }
    );
    assert!(comparison.label().contains("lines 50.00% (-30.00 pp)"));
    assert!(comparison.label().contains("1/1 crates comparable"));
}

#[test]
fn a_rise_and_the_same_are_distinguished() {
    let before = report(Mode::Full, &[("a", 8)]);
    let rose = compare(&report(Mode::Changed, &[("a", 9)]), Some(&before));
    assert_eq!(rose.status(), Status::Rose);
    assert!(rose.label().contains("lines 90.00% (+10.00 pp)"));
    let same = compare(&report(Mode::Changed, &[("a", 8)]), Some(&before));
    assert_eq!(same.status(), Status::Same);
    assert!(same.label().contains("lines 80.00% (+0.00 pp)"));
}

#[test]
fn a_new_crate_is_named_and_cannot_turn_partial_equality_into_same() {
    let before = report(Mode::Full, &[("a", 8)]);
    let now = report(Mode::Changed, &[("a", 8), ("new", 0)]);
    let comparison = compare(&now, Some(&before));
    assert_eq!(comparison.unavailable["new"], Unavailable::NewCrate);
    assert_eq!(comparison.status(), Status::Unavailable);
    assert!(comparison.label().contains("1/2 crates comparable"));
    assert_eq!(comparison.current.lines.total, 10);
}

#[test]
fn matching_test_counts_with_different_identities_are_not_comparable() {
    let before = report(Mode::Full, &[("a", 8)]);
    let mut now = report(Mode::Changed, &[("a", 8)]);
    now.comparison_crates.get_mut("a").unwrap().tests.insert(
        "companion".to_owned(),
        Some(BTreeSet::from(["it::another".to_owned()])),
    );
    let comparison = compare(&now, Some(&before));
    assert_eq!(comparison.unavailable["a"], Unavailable::DifferentTests);
    assert_eq!(comparison.status(), Status::Unavailable);
    assert!(comparison.label().contains("no comparable crates"));
}

#[test]
fn moved_renamed_and_unknown_crates_are_named_as_not_comparable() {
    let before = report(Mode::Full, &[("moved", 8), ("old", 8), ("unknown", 8)]);
    let mut now = report(
        Mode::Changed,
        &[("moved", 8), ("renamed", 8), ("unknown", 8)],
    );
    now.comparison_crates.get_mut("moved").unwrap().dir = "other/moved".to_owned();
    now.comparison_crates.get_mut("renamed").unwrap().dir = "crates/old".to_owned();
    now.comparison_crates
        .get_mut("unknown")
        .unwrap()
        .tests
        .insert("companion".to_owned(), None);
    let comparison = compare(&now, Some(&before));
    assert_eq!(comparison.unavailable["moved"], Unavailable::MovedOrRenamed);
    assert_eq!(
        comparison.unavailable["renamed"],
        Unavailable::MovedOrRenamed
    );
    assert_eq!(comparison.unavailable["unknown"], Unavailable::UnknownTests);
    assert_eq!(comparison.status(), Status::Unavailable);
}

#[test]
fn a_missing_or_partial_baseline_never_reports_same() {
    let now = report(Mode::Changed, &[("a", 8)]);
    let partial = report(Mode::Changed, &[("a", 8)]);
    let mut legacy = report(Mode::Full, &[("a", 8)]);
    legacy.schema = SCHEMA - 1;
    for before in [None, Some(&partial), Some(&legacy)] {
        let comparison = compare(&now, before);
        assert_eq!(comparison.unavailable["a"], Unavailable::NoBaseline);
        assert_eq!(comparison.status(), Status::Unavailable);
    }
}

#[test]
fn a_fall_in_one_crate_is_visible_even_when_another_rises() {
    let before = report(Mode::Full, &[("a", 5), ("b", 5)]);
    let now = report(Mode::Changed, &[("a", 4), ("b", 8)]);
    let comparison = compare(&now, Some(&before));
    assert_eq!(comparison.status(), Status::Fell);
    assert_eq!(comparison.current.lines.covered, 12);
    assert_eq!(comparison.baseline.lines.covered, 10);
}
