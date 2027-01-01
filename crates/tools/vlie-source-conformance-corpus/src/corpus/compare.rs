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
    let _ = writeln!(
        std::io::stdout(),
        "newly failing units: {}",
        comparison.newly_failing.len()
    );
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
        let _ = writeln!(
            std::io::stdout(),
            "  ... and {} more",
            comparison.missing.len() - LISTED
        );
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
