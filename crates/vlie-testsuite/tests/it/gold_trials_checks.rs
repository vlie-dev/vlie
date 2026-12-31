// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `diagnostics` binary checks each Java fixture for the agreement of the
//! two judgements of reachability in one trial, whatever part of the fixtures
//! a run selects.

use std::collections::BTreeSet;

use vlie_common::Language;
use vlie_gold::GoldWriter;
use vlie_gold::layer::{Selection, collect_fixtures, trial_name, workspace_root};

use crate::gold_trials::{Check, EditMode, EditedFixtures, GoldTrial, gold_trials};

/// Every Java fixture of the diagnostics tree, by its trial name.
fn java_fixtures() -> Vec<String> {
    let mut names: Vec<String> = collect_fixtures(&workspace_root().join("tests/diagnostics/java"))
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
    assert!(error.to_string().contains("unknown-header-key"), "{error}");
}

/// `text` as UTF-16, little-endian, with its byte order mark.
fn utf16(text: &str) -> Vec<u8> {
    std::iter::once(0xfeff)
        .chain(text.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[test]
fn an_edit_stated_in_any_encoding_is_chosen() {
    let dir = tempfile::tempdir().expect("a directory");
    let header = "//! options: -encoding UTF-16\n";
    let edit = "// ===== after edit =====\nclass B {}\n";
    let stated = dir.path().join("Stated.java");
    std::fs::write(&stated, utf16(&format!("{header}class A {{}}\n{edit}"))).expect("written");
    let plain = dir.path().join("Plain.java");
    std::fs::write(&plain, utf16(&format!("{header}class A {{}}\n"))).expect("written");

    let mut fixtures = EditedFixtures::new(EditMode::Stated);
    assert!(fixtures.include(&stated, 1));
    assert!(!fixtures.include(&plain, 2));

    // The sample takes the first fixture of its theme and each stated edit.
    let mut sampled = EditedFixtures::new(EditMode::Sample);
    assert!(sampled.include(&plain, 1));
    assert!(!sampled.include(&plain, 2));
    assert!(sampled.include(&stated, 3));
}

#[test]
#[should_panic(expected = "Missing.java")]
fn an_unreadable_fixture_fails_the_choice_of_edits() {
    let dir = tempfile::tempdir().expect("a directory");
    EditedFixtures::new(EditMode::Stated).include(&dir.path().join("Missing.java"), 1);
}

#[test]
#[should_panic(expected = "the selection holds no fixture")]
fn a_selection_that_holds_no_fixture_is_refused() {
    gold_trials(EditMode::None, &std::iter::empty().collect());
}

/// A listed fixture that was renamed would otherwise go untested unseen.
#[test]
#[should_panic(expected = "tests/diagnostics/java/00-lexical/NoSuchFixture.java")]
fn a_listed_name_that_is_no_fixture_is_refused_beside_one_that_is() {
    let known = java_fixtures().swap_remove(0);
    let unknown = "tests/diagnostics/java/00-lexical/NoSuchFixture.java".to_owned();
    gold_trials(EditMode::None, &[known, unknown].into_iter().collect());
}
