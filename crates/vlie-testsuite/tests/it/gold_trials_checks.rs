// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `diagnostics` binary checks each Java fixture for the agreement of the
//! two judgements of reachability in one trial, whatever part of the fixtures
//! a run selects.

use std::collections::BTreeSet;

use vlie_common::Language;
use vlie_gold::GoldWriter;
use vlie_gold::layer::{Selection, collect_fixtures, trial_name, workspace_root};

use crate::gold_trials::{Check, EditMode, GoldTrial, gold_trials};

/// Every Java fixture of the diagnostics tree, by its trial name.
fn java_fixtures() -> Vec<String> {
    let mut names: Vec<String> =
        collect_fixtures(&workspace_root().join("tests/diagnostics/java"))
            .iter()
            .filter(|fixture| fixture.extension().is_some_and(|e| e == "java"))
            .map(|fixture| trial_name(fixture))
            .collect();
    names.sort();
    assert!(!names.is_empty(), "no Java gold fixtures found");
    names
}

/// The fixture of each trial that runs the agreement check, sorted, so one
/// checked twice stands twice.
fn checked_for_agreement(trials: &[GoldTrial]) -> Vec<String> {
    let mut names: Vec<String> = trials
        .iter()
        .filter(|trial| trial.check == Check::Diagnostics { reachability: true })
        .map(|trial| trial_name(&trial.fixture))
        .collect();
    names.sort();
    names
}

#[test]
fn each_java_fixture_is_checked_for_agreement_once_whatever_edits_run() {
    let java = java_fixtures();
    for mode in [
        EditMode::Full,
        EditMode::Sample,
        EditMode::Stated,
        EditMode::None,
    ] {
        let trials = gold_trials(mode, &Selection::all());
        assert_eq!(checked_for_agreement(&trials), java, "{mode:?}");
        let names: BTreeSet<&str> = trials.iter().map(|trial| trial.name.as_str()).collect();
        assert_eq!(names.len(), trials.len(), "{mode:?} names a trial twice");
    }
}

#[test]
fn a_selection_checks_its_own_java_fixtures_for_agreement() {
    let java = java_fixtures();
    let all: BTreeSet<String> = gold_trials(EditMode::None, &Selection::all())
        .iter()
        .map(|trial| trial_name(&trial.fixture))
        .collect();
    let mut checked = Vec::new();
    for part in 0..3 {
        let listed: BTreeSet<String> = all.iter().skip(part).step_by(3).cloned().collect();
        let trials = gold_trials(EditMode::Full, &listed.iter().cloned().collect());
        let of_part = checked_for_agreement(&trials);
        let expected: Vec<String> = java
            .iter()
            .filter(|name| listed.contains(*name))
            .cloned()
            .collect();
        assert_eq!(of_part, expected, "part {part}");
        checked.extend(of_part);
    }
    checked.sort();
    assert_eq!(checked, java);
}

#[test]
fn a_malformed_fixture_header_leaves_nothing_to_check() {
    let error = GoldWriter::try_new(
        "//! unknown-header-key: 1\nclass Malformed {}\n",
        "Malformed.java",
        Language::Java,
    )
    .err()
    .expect("a malformed header must fail the fixture instead of passing it");
    assert!(
        error.to_string().contains("unknown-header-key"),
        "{error}"
    );
}
