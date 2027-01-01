// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::process::Command;

use super::support::vlie_corpus_bin;

/// The comparison command's observable result. All fields are read from
/// its stdout, including its lists of failing and missing units.
struct ComparedOutput {
    baseline_mismatches: usize,
    candidate_mismatches: usize,
    newly_failing: Vec<(String, String)>,
    missing: Vec<(String, String)>,
    success: bool,
}

fn compare_reports(baseline: &str, candidate: &str) -> ComparedOutput {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("base.json"), baseline).unwrap();
    std::fs::write(dir.path().join("candidate.json"), candidate).unwrap();
    let output = Command::new(vlie_corpus_bin())
        .current_dir(dir.path())
        .args(["corpus", "compare", "base.json", "candidate.json"])
        .output()
        .expect("run corpus compare");
    assert!(matches!(output.status.code(), Some(0 | 1)), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let mut lines = stdout.lines();
    let mismatch_line = lines.next().unwrap();
    let (before, after) = mismatch_line
        .strip_prefix("mismatches: ")
        .and_then(|line| line.split_once(" -> "))
        .expect("mismatch counts");
    let after = after.split_once(" (net ").unwrap().0;
    fn listed<'a>(
        lines: &mut impl Iterator<Item = &'a str>,
        header: &str,
    ) -> Vec<(String, String)> {
        let count = lines
            .next()
            .and_then(|line| line.strip_prefix(header))
            .expect("comparison list count")
            .parse::<usize>()
            .unwrap();
        (0..count)
            .map(|_| {
                let line = lines.next().unwrap().strip_prefix("  ").unwrap();
                let (path, unit) = line.split_once(" :: ").unwrap_or((line, ""));
                (path.to_string(), unit.to_string())
            })
            .collect()
    }
    let newly_failing = listed(&mut lines, "newly failing units: ");
    let missing = listed(
        &mut lines,
        "baseline files or units missing from the candidate: ",
    );
    assert!(lines.next().is_none(), "{stdout}");
    ComparedOutput {
        baseline_mismatches: before.parse().unwrap(),
        candidate_mismatches: after.parse().unwrap(),
        newly_failing,
        missing,
        success: output.status.success(),
    }
}

fn report(totals: (usize, usize), projects: &str) -> String {
    let (panics, failed) = totals;
    format!(
        r#"{{"schema_version":4,"totals":{{"read_errors":0,"panics":{panics},"failed_units":{failed},"hir_unexpected_missing":0,"hir_arena_violations":0}},"projects":[{projects}]}}"#
    )
}

fn unit(name: &str, failing: bool) -> String {
    let failure = if failing { r#""x""# } else { "null" };
    format!(r#"{{"name":"{name}","roundtrip_failure":{failure},"structural_failures":[]}}"#)
}

fn project(path: &str, units: &[String], hir_panics: &[&str]) -> String {
    let panics: Vec<String> = hir_panics
        .iter()
        .map(|u| format!(r#"{{"unit":"{u}"}}"#))
        .collect();
    format!(
        r#"{{"path":"{path}","units":[{}],"unit_panics":[],"hir_panics":[{}],"hir_unexpected_missing":0,"hir_arena_violations":0,"skipped_reason":null}}"#,
        units.join(","),
        panics.join(",")
    )
}

fn with_units(failed: &[&str], passing: &[&str]) -> String {
    let units: Vec<String> = failed
        .iter()
        .map(|n| unit(n, true))
        .chain(passing.iter().map(|n| unit(n, false)))
        .collect();
    report((0, failed.len()), &project("java/P.java", &units, &[]))
}

#[test]
fn fewer_failures_without_new_ones_pass() {
    let c = compare_reports(&with_units(&["a", "b"], &[]), &with_units(&["a"], &["b"]));
    assert_eq!((c.baseline_mismatches, c.candidate_mismatches), (2, 1));
    assert!(c.success);
}

#[test]
fn newly_failing_unit_fails_even_with_net_reduction() {
    let c = compare_reports(
        &with_units(&["a", "b"], &["c"]),
        &with_units(&["c"], &["a", "b"]),
    );
    assert_eq!(
        c.newly_failing,
        [("java/P.java".to_string(), "c".to_string())]
    );
    assert!(!c.success);
}

#[test]
fn equal_nonzero_mismatches_are_not_a_reduction() {
    let c = compare_reports(&with_units(&["a"], &[]), &with_units(&["a"], &[]));
    assert!(!c.success);
}

#[test]
fn clean_reports_have_nothing_to_reduce() {
    let c = compare_reports(&with_units(&[], &["a"]), &with_units(&[], &["a"]));
    assert!(c.success);
}

#[test]
fn hir_panic_labels_resolve_to_their_unit() {
    // Unit `a/b` panics in functions f and g; only function z panics later.
    let units = [unit("a/b", false)];
    let baseline = report((2, 0), &project("k/A.kt", &units, &["a/b/f", "a/b/g"]));
    let candidate = report((1, 0), &project("k/A.kt", &units, &["a/b/z"]));
    let c = compare_reports(&baseline, &candidate);
    assert!(c.newly_failing.is_empty(), "{:?}", c.newly_failing);
    assert!(c.success);
}

#[test]
fn hir_violation_carried_by_a_unit_adds_no_project_key() {
    let hir_unit = r#"{"name":"A","roundtrip_failure":null,"structural_failures":["hir_unexpected_missing: m"]}"#;
    let with_violation = |count: u32| {
        format!(
            r#"{{"path":"k/P.kt","units":[{hir_unit}],"unit_panics":[],"hir_panics":[],"hir_unexpected_missing":{count},"hir_arena_violations":0,"skipped_reason":null}}"#
        )
    };
    let c = compare_reports(
        &report((0, 4), &with_violation(1)),
        &report((0, 1), &with_violation(1)),
    );
    assert!(c.newly_failing.is_empty(), "{:?}", c.newly_failing);
}

#[test]
fn uncarried_hir_violation_is_keyed_to_the_project() {
    let bare = r#"{"path":"k/P.kt","units":[],"unit_panics":[],"hir_panics":[],"hir_unexpected_missing":1,"hir_arena_violations":0,"skipped_reason":null}"#;
    let c = compare_reports(&with_units(&[], &[]), &report((0, 0), bare));
    assert_eq!(
        c.newly_failing,
        [("k/P.kt".to_string(), "<hir>".to_string())]
    );
}

#[test]
fn a_passing_baseline_unit_missing_from_the_candidate_fails() {
    let c = compare_reports(
        &with_units(&["a"], &["b", "c"]),
        &with_units(&[], &["a", "b"]),
    );
    assert_eq!(c.missing, [("java/P.java".to_string(), "c".to_string())]);
    assert!(!c.success);
}

#[test]
fn a_project_missing_from_two_clean_reports_fails() {
    let both = report(
        (0, 0),
        &[
            project("java/P.java", &[unit("p", false)], &[]),
            project("java/Q.java", &[unit("q", false)], &[]),
        ]
        .join(","),
    );
    let one = report((0, 0), &project("java/P.java", &[unit("p", false)], &[]));
    let c = compare_reports(&both, &one);
    assert_eq!(c.missing, [("java/Q.java".to_string(), String::new())]);
    assert!(!c.success);
}

#[test]
fn a_repaired_project_level_failure_is_not_missing() {
    let project = |hir: u32, skipped: &str| {
        let units = if skipped == "null" {
            unit("u", false)
        } else {
            String::new()
        };
        format!(
            r#"{{"path":"k/P.kt","units":[{units}],"unit_panics":[],"hir_panics":[],"hir_unexpected_missing":{hir},"hir_arena_violations":0,"skipped_reason":{skipped}}}"#
        )
    };
    let clean = report((0, 0), &project(0, "null"));
    for broken in [project(1, "null"), project(0, r#""read error: denied""#)] {
        let c = compare_reports(&report((0, 1), &broken), &clean);
        assert!(c.missing.is_empty(), "{:?}", c.missing);
        assert!(c.success);
    }
}

#[test]
fn a_new_javac_false_positive_fails_even_with_net_reduction() {
    let with_outcome = |failing: bool, outcome: &str| {
        let project = project("java/P.java", &[unit("a", failing)], &[]).replacen(
            r#""skipped_reason""#,
            &format!(r#""javac":{{"outcome":"{outcome}"}},"skipped_reason""#),
            1,
        );
        report((0, usize::from(failing)), &project)
    };
    let c = compare_reports(
        &with_outcome(true, "agree"),
        &with_outcome(false, "false_positive"),
    );
    assert_eq!(c.candidate_mismatches, 1);
    assert_eq!(
        c.newly_failing,
        [("java/P.java".to_string(), "<javac>".to_string())]
    );
    assert!(!c.success);
}

#[test]
fn failing_baseline_unit_missing_from_the_candidate_fails() {
    let other = report(
        (0, 0),
        &project("java/Other.java", &[unit("o", false)], &[]),
    );
    let c = compare_reports(&with_units(&["a"], &[]), &other);
    assert_eq!(c.missing, [("java/P.java".to_string(), String::new())]);
    assert!(!c.success);
}
