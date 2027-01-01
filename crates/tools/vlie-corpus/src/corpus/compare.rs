// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie-corpus corpus compare`: compares two `corpus-report.json` files.
//!
//! The candidate report passes only when no unit fails that did not fail in
//! the baseline, no file or unit of the baseline is missing from the
//! candidate, and the mismatch count is lower than the baseline's. Two
//! reports without any mismatch pass, because there is nothing to reduce
//! (`REQ-7918`).

use std::fs;
use std::io::Write as _;
use std::path::Path;

use anyhow::{Context, Result};
use rustc_hash::FxHashSet;

use super::check::javac::JavacOutcome;
use super::check::report::READ_ERROR;
use super::check::{StoredProject, StoredReport};

/// One unit, keyed by its project path and unit name. An empty unit name
/// stands for the whole file.
type UnitKey = (String, String);

/// Name standing for a project's HIR violations that no unit entry carries.
const HIR_SCOPE: &str = "<hir>";

/// Name standing for a parse error on a Java file `javac` accepts.
const JAVAC_SCOPE: &str = "<javac>";

/// How many missing units the text output lists.
const LISTED: usize = 25;

/// The outcome of comparing a candidate report against a baseline.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Comparison {
    pub(crate) baseline_mismatches: usize,
    pub(crate) candidate_mismatches: usize,
    /// Units failing in the candidate that did not fail in the baseline, sorted.
    pub(crate) newly_failing: Vec<UnitKey>,
    /// Units of the baseline, passing or failing, that the candidate does not
    /// cover, sorted. A file that is missing with all its units is one entry.
    pub(crate) missing: Vec<UnitKey>,
}

impl Comparison {
    /// The one pass/fail decision: `Err` names the first broken rule.
    pub(crate) fn verdict(&self) -> Result<()> {
        if !self.newly_failing.is_empty() {
            anyhow::bail!(
                "corpus comparison failed: {} unit(s) newly fail",
                self.newly_failing.len()
            );
        }
        if !self.missing.is_empty() {
            anyhow::bail!(
                "corpus comparison failed: {} file(s) or unit(s) of the baseline are missing \
                 from the candidate; run both checks on the same files",
                self.missing.len()
            );
        }
        let (before, after) = (self.baseline_mismatches, self.candidate_mismatches);
        if after >= before && (before, after) != (0, 0) {
            anyhow::bail!(
                "corpus comparison failed: mismatches went from {before} to {after}, not a net reduction"
            );
        }
        Ok(())
    }
}

/// The mismatch count: every broken invariant that makes `corpus check` fail.
fn mismatches(report: &StoredReport) -> usize {
    let totals = &report.totals;
    totals.failed_units
        + totals.panics
        + totals.read_errors
        + totals.hir_unexpected_missing
        + totals.hir_arena_violations
        + report
            .projects
            .iter()
            .filter(|p| is_false_positive(p))
            .count()
}

fn is_false_positive(project: &StoredProject) -> bool {
    let outcome = project.javac.as_ref().map(|javac| javac.outcome);
    outcome == Some(JavacOutcome::FalsePositive)
}

/// The unit a HIR panic label names: the longest unit name equal to the label
/// or followed by `/<function>` (unit names may themselves contain `/`).
fn owning_unit<'a>(project: &'a StoredProject, label: &'a str) -> &'a str {
    let checked = project.units.iter().map(|unit| unit.name.as_str());
    let panicked = project.unit_panics.iter().map(|panic| panic.unit.as_str());
    checked
        .chain(panicked)
        .filter(|name| {
            label == *name
                || label
                    .strip_prefix(name)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
        .max_by_key(|name| name.len())
        .unwrap_or(label)
}

/// Every file and unit a report covers, and every key that fails in it.
fn units_of(report: &StoredReport) -> (FxHashSet<UnitKey>, FxHashSet<UnitKey>) {
    let mut covered = FxHashSet::default();
    let mut failing = FxHashSet::default();
    for project in &report.projects {
        let key = |unit: &str| (project.path.clone(), unit.to_string());
        covered.insert(key(""));
        let mut carries_hir = false;
        for unit in &project.units {
            covered.insert(key(&unit.name));
            carries_hir |= unit
                .structural_failures
                .iter()
                .any(|f| f.starts_with("hir_"));
            if unit.roundtrip_failure.is_some() || !unit.structural_failures.is_empty() {
                failing.insert(key(&unit.name));
            }
        }
        for panic in &project.unit_panics {
            covered.insert(key(&panic.unit));
            failing.insert(key(&panic.unit));
        }
        for panic in &project.hir_panics {
            failing.insert(key(owning_unit(project, &panic.unit)));
        }
        let hir_violations = project.hir_unexpected_missing > 0 || project.hir_arena_violations > 0;
        if hir_violations && !carries_hir {
            failing.insert(key(HIR_SCOPE));
        }
        if is_false_positive(project) {
            failing.insert(key(JAVAC_SCOPE));
        }
        if project
            .skipped_reason
            .as_deref()
            .is_some_and(|r| r.starts_with(READ_ERROR))
        {
            failing.insert(key(""));
        }
    }
    (covered, failing)
}

pub(crate) fn compare_reports(baseline: &StoredReport, candidate: &StoredReport) -> Comparison {
    let (expected, before) = units_of(baseline);
    let (covered, after) = units_of(candidate);
    let mut newly_failing: Vec<UnitKey> = after.difference(&before).cloned().collect();
    // Every baseline unit counts, not only a failing one: a clean file that is
    // missing was not found to be still clean.
    let mut missing: Vec<UnitKey> = expected
        .difference(&covered)
        .filter(|(path, unit)| unit.is_empty() || covered.contains(&(path.clone(), String::new())))
        .cloned()
        .collect();
    newly_failing.sort();
    missing.sort();
    Comparison {
        baseline_mismatches: mismatches(baseline),
        candidate_mismatches: mismatches(candidate),
        newly_failing,
        missing,
    }
}

fn load(path: &Path) -> Result<StoredReport> {
    let raw =
        fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))?;
    StoredReport::parse(&raw).with_context(|| format!("invalid corpus report {}", path.display()))
}

/// Compares the reports at `baseline` and `candidate`, printing the net
/// mismatch delta and failing per [`Comparison::verdict`].
pub(crate) fn run(baseline: &Path, candidate: &Path) -> Result<()> {
    let comparison = compare_reports(&load(baseline)?, &load(candidate)?);
    let (before, after) = (
        comparison.baseline_mismatches,
        comparison.candidate_mismatches,
    );
    let _ = writeln!(
        std::io::stdout(),
        "mismatches: {before} -> {after} (net {:+})",
        after as i64 - before as i64
    );
    let _ = writeln!(std::io::stdout(), "newly failing units: {}", comparison.newly_failing.len());
    for key in &comparison.newly_failing {
        let _ = writeln!(std::io::stdout(), "  {}", describe(key));
    }
    let _ = writeln!(
        std::io::stdout(),
        "baseline files or units missing from the candidate: {}",
        comparison.missing.len()
    );
    for key in comparison.missing.iter().take(LISTED) {
        let _ = writeln!(std::io::stdout(), "  {}", describe(key));
    }
    if comparison.missing.len() > LISTED {
        let _ = writeln!(std::io::stdout(), "  ... and {} more", comparison.missing.len() - LISTED);
    }
    comparison.verdict()
}

fn describe((path, unit): &UnitKey) -> String {
    if unit.is_empty() {
        path.clone()
    } else {
        format!("{path} :: {unit}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(totals: (usize, usize), projects: &str) -> StoredReport {
        let (panics, failed) = totals;
        StoredReport::parse(&format!(
            r#"{{"schema_version":4,"totals":{{"read_errors":0,"panics":{panics},"failed_units":{failed},"hir_unexpected_missing":0,"hir_arena_violations":0}},"projects":[{projects}]}}"#
        ))
        .unwrap()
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

    fn with_units(failed: &[&str], passing: &[&str]) -> StoredReport {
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
        assert!(c.verdict().is_ok());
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
        assert!(c.verdict().is_err());
    }

    #[test]
    fn equal_nonzero_mismatches_are_not_a_reduction() {
        let c = compare_reports(&with_units(&["a"], &[]), &with_units(&["a"], &[]));
        assert!(c.verdict().is_err());
    }

    #[test]
    fn clean_reports_have_nothing_to_reduce() {
        let c = compare_reports(&with_units(&[], &["a"]), &with_units(&[], &["a"]));
        assert!(c.verdict().is_ok());
    }

    #[test]
    fn hir_panic_labels_resolve_to_their_unit() {
        // Unit `a/b` panics in functions f and g; only function z panics later.
        let units = [unit("a/b", false)];
        let baseline = report((2, 0), &project("k/A.kt", &units, &["a/b/f", "a/b/g"]));
        let candidate = report((1, 0), &project("k/A.kt", &units, &["a/b/z"]));
        let c = compare_reports(&baseline, &candidate);
        assert!(c.newly_failing.is_empty(), "{:?}", c.newly_failing);
        assert!(c.verdict().is_ok());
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
        assert!(c.verdict().is_err());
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
        assert!(c.verdict().is_err());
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
            assert!(c.verdict().is_ok());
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
        assert!(c.verdict().is_err());
    }

    #[test]
    fn failing_baseline_unit_missing_from_the_candidate_fails() {
        let other = report(
            (0, 0),
            &project("java/Other.java", &[unit("o", false)], &[]),
        );
        let c = compare_reports(&with_units(&["a"], &[]), &other);
        assert_eq!(c.missing, [("java/P.java".to_string(), String::new())]);
        assert!(c.verdict().is_err());
    }
}
