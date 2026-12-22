// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie-corpus corpus compare`: compares two `corpus-report.json` files.
//!
//! The candidate report passes only when no unit fails that did not fail in
//! the baseline and the total mismatch count is strictly lower than the
//! baseline's (`REQ-7918`).

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use rustc_hash::FxHashSet;

use super::check::StoredReport;

/// One failing unit, keyed by its project path and unit name.
type FailureKey = (String, String);

/// Name standing for a project's HIR-wide violations, which belong to no unit.
const HIR_SCOPE: &str = "<hir>";

/// The outcome of comparing a candidate report against a baseline.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Comparison {
    pub(crate) baseline_mismatches: usize,
    pub(crate) candidate_mismatches: usize,
    /// Units failing in the candidate that did not fail in the baseline, sorted.
    pub(crate) newly_failing: Vec<FailureKey>,
}

impl Comparison {
    /// Mismatches fell, or both reports are already free of them.
    fn net_reduction(&self) -> bool {
        self.candidate_mismatches < self.baseline_mismatches
            || self.candidate_mismatches == 0 && self.baseline_mismatches == 0
    }

    #[cfg(test)]
    fn passes(&self) -> bool {
        self.newly_failing.is_empty() && self.net_reduction()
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
}

fn failing_units(report: &StoredReport) -> FxHashSet<FailureKey> {
    let mut failing = FxHashSet::default();
    for project in &report.projects {
        let key = |unit: &str| (project.path.clone(), unit.to_string());
        for unit in &project.units {
            if unit.roundtrip_failure.is_some() || !unit.structural_failures.is_empty() {
                failing.insert(key(&unit.name));
            }
        }
        for panic in project.unit_panics.iter().chain(&project.hir_panics) {
            failing.insert(key(&panic.unit));
        }
        if project.hir_unexpected_missing > 0 || project.hir_arena_violations > 0 {
            failing.insert(key(HIR_SCOPE));
        }
        if project
            .skipped_reason
            .as_deref()
            .is_some_and(|reason| reason.starts_with("read error:"))
        {
            failing.insert(key(""));
        }
    }
    failing
}

pub(crate) fn compare_reports(baseline: &StoredReport, candidate: &StoredReport) -> Comparison {
    let before = failing_units(baseline);
    let mut newly_failing: Vec<FailureKey> = failing_units(candidate)
        .into_iter()
        .filter(|key| !before.contains(key))
        .collect();
    newly_failing.sort();
    Comparison {
        baseline_mismatches: mismatches(baseline),
        candidate_mismatches: mismatches(candidate),
        newly_failing,
    }
}

fn load(path: &Path) -> Result<StoredReport> {
    let raw =
        fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))?;
    StoredReport::parse(&raw).with_context(|| format!("invalid corpus report {}", path.display()))
}

/// Compares the reports at `baseline` and `candidate`, printing the net
/// mismatch delta and failing on a newly failing unit or a missing reduction.
pub(crate) fn run(baseline: &Path, candidate: &Path) -> Result<()> {
    let comparison = compare_reports(&load(baseline)?, &load(candidate)?);
    let (before, after) = (
        comparison.baseline_mismatches,
        comparison.candidate_mismatches,
    );
    println!(
        "mismatches: {before} -> {after} (net {:+})",
        after as i64 - before as i64
    );
    println!("newly failing units: {}", comparison.newly_failing.len());
    for (project, unit) in &comparison.newly_failing {
        println!("  {project} :: {unit}");
    }
    if !comparison.newly_failing.is_empty() {
        anyhow::bail!(
            "corpus comparison failed: {} unit(s) newly fail",
            comparison.newly_failing.len()
        );
    }
    if !comparison.net_reduction() {
        anyhow::bail!(
            "corpus comparison failed: mismatches went from {before} to {after}, not a net reduction"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(json: &str) -> StoredReport {
        StoredReport::parse(json).unwrap()
    }

    fn with_units(failed: &[&str], passing: &[&str]) -> StoredReport {
        let unit = |name: &&str, fail: bool| {
            let failure = if fail {
                r#""roundtrip failed""#
            } else {
                "null"
            };
            format!(r#"{{"name":"{name}","roundtrip_failure":{failure},"structural_failures":[]}}"#)
        };
        let units: Vec<String> = failed
            .iter()
            .map(|n| unit(n, true))
            .chain(passing.iter().map(|n| unit(n, false)))
            .collect();
        report(&format!(
            r#"{{"totals":{{"failed_units":{}}},"projects":[{{"path":"java/P.java","units":[{}]}}]}}"#,
            failed.len(),
            units.join(",")
        ))
    }

    #[test]
    fn fewer_failures_without_new_ones_pass() {
        let c = compare_reports(&with_units(&["a", "b"], &[]), &with_units(&["a"], &["b"]));
        assert_eq!((c.baseline_mismatches, c.candidate_mismatches), (2, 1));
        assert!(c.newly_failing.is_empty());
        assert!(c.passes());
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
        assert!(!c.passes());
    }

    #[test]
    fn equal_nonzero_mismatches_are_not_a_reduction() {
        let c = compare_reports(&with_units(&["a"], &[]), &with_units(&["a"], &[]));
        assert!(c.newly_failing.is_empty());
        assert!(!c.passes());
    }

    #[test]
    fn clean_reports_have_nothing_to_reduce() {
        let c = compare_reports(&with_units(&[], &["a"]), &with_units(&[], &["a"]));
        assert!(c.passes());
    }

    #[test]
    fn panics_and_hir_violations_count_and_key_failures() {
        let candidate = report(
            r#"{"totals":{"panics":1,"hir_arena_violations":2},"projects":[{"path":"k/A.kt",
            "unit_panics":[{"path":"k/A.kt","unit":"u","stage":"unit","reason":"x"}],
            "hir_arena_violations":2}]}"#,
        );
        let c = compare_reports(&report(r#"{"projects":[]}"#), &candidate);
        assert_eq!(c.candidate_mismatches, 3);
        assert_eq!(
            c.newly_failing,
            [
                ("k/A.kt".to_string(), "<hir>".to_string()),
                ("k/A.kt".to_string(), "u".to_string())
            ]
        );
    }

    #[test]
    fn malformed_report_is_rejected() {
        assert!(StoredReport::parse("not json").is_err());
    }
}
