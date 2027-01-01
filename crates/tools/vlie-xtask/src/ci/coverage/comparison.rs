// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compare coverage only when the crate and its actual contributing tests
//! can be identified on both commits. Unit tests and gold never share a
//! comparison figure.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::PathBuf;

use anyhow::Result;
use clap::Args;
use vlie_xtask_core::actions;
use vlie_xtask_verify::verify::coverage_plan::Mode;

use super::combine::{CrateEvidence, CrateReport, Report, SCHEMA, read_report};
use super::model::{Count, Figures};

/// The comparison outcome reported as a successful informational CI check.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Fell,
    Rose,
    Same,
    Unavailable,
}

impl Status {
    pub fn name(self) -> &'static str {
        match self {
            Self::Fell => "fell",
            Self::Rose => "rose",
            Self::Same => "same",
            Self::Unavailable => "unavailable",
        }
    }
}

/// Why a crate cannot contribute to a like-for-like comparison.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Unavailable {
    NoBaseline,
    NewCrate,
    MovedOrRenamed,
    UnknownTests,
    DifferentTests,
    MissingFigures,
}

impl Unavailable {
    pub fn description(self) -> &'static str {
        match self {
            Self::NoBaseline => "no comparable main report",
            Self::NewCrate => "new crate",
            Self::MovedOrRenamed => "moved or renamed crate",
            Self::UnknownTests => "test identities unavailable",
            Self::DifferentTests => "different test sets",
            Self::MissingFigures => "missing coverage figures",
        }
    }
}

/// Figures before and after, for precisely the same set of crates and tests.
#[derive(Clone, Debug, Default)]
pub struct Comparison {
    pub current: Figures,
    pub baseline: Figures,
    pub comparable: BTreeMap<String, (Figures, Figures)>,
    pub unavailable: BTreeMap<String, Unavailable>,
    /// A fall in an individual comparable crate must remain visible even
    /// when a rise elsewhere offsets it in the aggregate.
    fell: bool,
    rose: bool,
}

fn counts(figures: Figures) -> [Count; 3] {
    [figures.lines, figures.regions, figures.functions]
}

fn comparable_figures(now: Figures, then: Figures) -> bool {
    let pairs = counts(now).into_iter().zip(counts(then));
    pairs
        .clone()
        .any(|(now, then)| now.total > 0 && then.total > 0)
        && pairs.into_iter().all(|(now, then)| {
            (now.total == 0) == (then.total == 0)
                && now.covered <= now.total
                && then.covered <= then.total
        })
}

fn compare_count(now: Count, then: Count) -> Ordering {
    (u128::from(now.covered) * u128::from(then.total))
        .cmp(&(u128::from(then.covered) * u128::from(now.total)))
}

fn has_exact_tests(evidence: &CrateEvidence) -> bool {
    !evidence.tests.is_empty() && evidence.tests.values().all(Option::is_some)
}

fn evidence_pair<'a>(
    now: &'a Report,
    then: Option<&'a Report>,
    name: &str,
) -> std::result::Result<(&'a CrateEvidence, &'a CrateEvidence), Unavailable> {
    let then = then
        .filter(|then| then.schema == SCHEMA && then.mode == Mode::Full)
        .ok_or(Unavailable::NoBaseline)?;
    if now.schema != SCHEMA {
        return Err(Unavailable::UnknownTests);
    }
    let current = now
        .comparison_crates
        .get(name)
        .ok_or(Unavailable::UnknownTests)?;
    let Some(baseline) = then.comparison_crates.get(name) else {
        if then.unit.crates.contains_key(name) || then.unit.test_crates.contains_key(name) {
            return Err(Unavailable::UnknownTests);
        }
        return Err(
            if then
                .comparison_crates
                .values()
                .any(|old| old.dir == current.dir)
            {
                Unavailable::MovedOrRenamed
            } else {
                Unavailable::NewCrate
            },
        );
    };
    if current.dir != baseline.dir {
        return Err(Unavailable::MovedOrRenamed);
    }
    if !has_exact_tests(current) || !has_exact_tests(baseline) {
        return Err(Unavailable::UnknownTests);
    }
    if current.tests != baseline.tests {
        return Err(Unavailable::DifferentTests);
    }
    if !comparable_figures(current.report.total, baseline.report.total) {
        return Err(Unavailable::MissingFigures);
    }
    Ok((current, baseline))
}

/// The comparable, unit-only reports of a particular crate. These figures
/// omit the inventory that only a gold runner instruments.
pub fn unit_reports<'a>(
    now: &'a Report,
    then: Option<&'a Report>,
    name: &str,
) -> Option<(&'a CrateReport, &'a CrateReport)> {
    evidence_pair(now, then, name)
        .ok()
        .map(|(now, then)| (&now.report, &then.report))
}

/// The product's unit-test result. Tool/test crate figures remain separately
/// available in the detailed report.
pub fn compare(now: &Report, then: Option<&Report>) -> Comparison {
    let mut comparison = Comparison::default();
    for name in now.unit.crates.keys() {
        let (current, baseline) = match evidence_pair(now, then, name) {
            Ok((current, baseline)) => (current.report.total, baseline.report.total),
            Err(reason) => {
                comparison.unavailable.insert(name.clone(), reason);
                continue;
            }
        };
        comparison.current.add(current);
        comparison.baseline.add(baseline);
        comparison
            .comparable
            .insert(name.clone(), (current, baseline));
        for (now, then) in counts(current).into_iter().zip(counts(baseline)) {
            let order = compare_count(now, then);
            comparison.fell |= order.is_lt();
            comparison.rose |= order.is_gt();
        }
    }
    for (now, then) in counts(comparison.current)
        .into_iter()
        .zip(counts(comparison.baseline))
    {
        let order = compare_count(now, then);
        comparison.fell |= order.is_lt();
        comparison.rose |= order.is_gt();
    }
    comparison
}

impl Comparison {
    /// A partial comparison can establish an actual fall or rise. It cannot
    /// establish equality of everything the run measured.
    pub fn status(&self) -> Status {
        if self.fell {
            Status::Fell
        } else if self.rose {
            Status::Rose
        } else if !self.comparable.is_empty() && self.unavailable.is_empty() {
            Status::Same
        } else {
            Status::Unavailable
        }
    }

    /// One concise label giving every aggregate figure and its signed change
    /// in percentage points, over identical matched crate sets only.
    pub fn label(&self) -> String {
        let status = self.status().name();
        if self.comparable.is_empty() {
            return format!("Coverage {status} (no comparable crates)");
        }
        let metric = |name, now: Count, then: Count| {
            if now.total == 0 || then.total == 0 {
                return None;
            }
            let now_percent = now.covered as f64 * 100.0 / now.total as f64;
            let then_percent = then.covered as f64 * 100.0 / then.total as f64;
            Some(format!(
                "{name} {now_percent:.2}% ({:+.2} pp)",
                now_percent - then_percent
            ))
        };
        let metrics = ["lines", "regions", "functions"]
            .into_iter()
            .zip(counts(self.current).into_iter().zip(counts(self.baseline)))
            .filter_map(|(name, (now, then))| metric(name, now, then))
            .collect::<Vec<_>>()
            .join(", ");
        let total = self.comparable.len() + self.unavailable.len();
        format!(
            "Coverage {status}: {metrics} ({}/{total} crates comparable)",
            self.comparable.len()
        )
    }
}

/// Exact fixture sets and crate identity must match before displaying a gold
/// before figure. Old reports without fixture identities remain readable.
pub fn gold_comparable(now: &Report, then: &Report, division: &str) -> bool {
    now.schema == SCHEMA
        && then.schema == SCHEMA
        && now
            .gold_inputs
            .get(division)
            .is_some_and(|ids| !ids.is_empty() && then.gold_inputs.get(division) == Some(ids))
}

/// Whether a crate keeps the same name and directory in two reports.
pub fn same_crate(now: &Report, then: &Report, name: &str) -> bool {
    now.comparison_crates.get(name).is_some_and(|evidence| {
        then.comparison_crates
            .get(name)
            .is_some_and(|old| old.dir == evidence.dir)
    })
}

/// Publish a dynamic check name. Falls are findings and never an error.
pub fn publish(comparison: &Comparison) -> Result<()> {
    actions::output("coverage_status", comparison.status().name())?;
    actions::output("coverage_check", &comparison.label())
}

#[derive(Args)]
pub struct CompareArgs {
    /// Directory containing the current report.json.
    #[arg(long)]
    report: PathBuf,
    /// Directory containing the baseline report.json, when available.
    #[arg(long)]
    baseline: Option<PathBuf>,
}

pub fn run(args: &CompareArgs) -> Result<()> {
    let read = |folder: &std::path::Path| {
        read_report(folder).unwrap_or_else(|error| {
            let _ = writeln!(std::io::stdout(), "::warning::coverage reports: {error:#}");
            None
        })
    };
    let now = read(&args.report);
    let then = args.baseline.as_deref().and_then(read);
    let comparison = now
        .as_ref()
        .map_or_else(Comparison::default, |now| compare(now, then.as_ref()));
    publish(&comparison)
}
