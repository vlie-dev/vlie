// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask bench compare <base> <change>`: the table a pull request
//! carries.
//!
//! A timing or memory figure is a regression exactly when the change's
//! minimum exceeds the base's minimum by more than the largest of the base's
//! spread, the change's spread and 5% (REQ-3918). A fixed 5% flags noise on a
//! project whose own spread is 13%, and a spread alone flags noise after one
//! quiet run, so the larger of the three is the smallest difference the runs
//! can support. Phase times are compared only between two `--jobs 1` records,
//! because a parallel phase this short reports its scheduling, not its cost
//! (REQ-3917). Counted work has no noise and is listed whenever it changes.
//!
//! The base is `main` at the branch point, measured on the same machine in
//! the same session as the change, so the comparison warns when the two
//! records name different conditions. Runs of one runner class compare
//! across the processors the class hands out, and the comparison then names
//! both.

use std::fmt::Write as _;
use std::io::Write as _;

use anyhow::{Result, bail};
use clap::Args;

use crate::record::{Conditions, Figure, ProjectRecord, Record, Stats, Unit, workspace_root};

#[derive(Args)]
pub struct CompareArgs {
    /// The base record: a path, or a name under `target/bench/`.
    base: String,
    /// The change record: a path, or a name under `target/bench/`.
    change: String,
}

/// The smallest relative difference REQ-3918 lets a comparison flag.
const FLOOR: f64 = 0.05;

/// The relative increase above which `change` is a regression on `base`.
fn threshold(base: &Stats, change: &Stats) -> f64 {
    base.spread().max(change.spread()).max(FLOOR)
}

/// Whether `change` regresses `base` under REQ-3918: its minimum exceeds the
/// base's by more than [`threshold`].
fn is_regression(base: &Stats, change: &Stats) -> bool {
    change.min > base.min * (1.0 + threshold(base, change))
}

/// One compared figure.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    project: String,
    figure: String,
    unit: Unit,
    base: Stats,
    change: Stats,
    regression: bool,
}

impl Row {
    /// How far the change's minimum is from the base's. A base of zero has no
    /// percentage.
    fn difference(&self) -> String {
        let (base, change) = (self.base.min, self.change.min);
        if base > 0.0 {
            format!("{:+.1}%", 100.0 * (change - base) / base)
        } else {
            "n/a".to_string()
        }
    }

    fn render(&self) -> String {
        format!(
            "| {} | {} | {} ({:.1}%) | {} ({:.1}%) | {} | {:.1}% | {} |",
            self.project,
            self.figure,
            format_value(self.unit, self.base.min),
            100.0 * self.base.spread(),
            format_value(self.unit, self.change.min),
            100.0 * self.change.spread(),
            self.difference(),
            100.0 * threshold(&self.base, &self.change),
            if self.regression { "regression" } else { "" }
        )
    }
}

/// Compare every timing and memory figure the two records share.
fn compare(base: &Record, change: &Record) -> Vec<Row> {
    let phases_comparable = base.conditions.jobs == "1" && change.conditions.jobs == "1";
    let mut rows = Vec::new();
    for project in &change.projects {
        let Some(base_project) = base.projects.iter().find(|p| p.name == project.name) else {
            continue;
        };
        for figure in &project.figures {
            if !matches!(figure.unit, Unit::Seconds | Unit::Bytes) {
                continue;
            }
            if figure.name.starts_with("phase:") && !phases_comparable {
                continue;
            }
            let (Some(after), Some(before)) = (
                figure.stats(),
                base_project.figure(&figure.name).and_then(Figure::stats),
            ) else {
                continue;
            };
            rows.push(Row {
                project: project.name.clone(),
                figure: figure.name.clone(),
                unit: figure.unit,
                base: before,
                change: after,
                regression: is_regression(&before, &after),
            });
        }
    }
    rows
}

/// The highest count of all runs, and zero for a counter that a record lacks:
/// a run names only the counters it raised.
fn highest_count(figure: Option<&Figure>) -> f64 {
    figure.and_then(Figure::measured).unwrap_or(0.0)
}

/// The timing and memory figures only one record has, as
/// `project: figure (record)`, or `project (record)` when it lacks the whole
/// project.
fn unmatched(base: &Record, change: &Record) -> Vec<String> {
    let mut out = Vec::new();
    for (record, other, side) in [(base, change, "base"), (change, base, "change")] {
        for project in &record.projects {
            let Some(counterpart) = other.projects.iter().find(|p| p.name == project.name) else {
                out.push(format!("{} ({side})", project.name));
                continue;
            };
            for figure in &project.figures {
                let measured = |p: &ProjectRecord| p.figure(&figure.name).is_some_and(has_stats);
                let compared = matches!(figure.unit, Unit::Seconds | Unit::Bytes);
                if compared && has_stats(figure) && !measured(counterpart) {
                    out.push(format!("{}: {} ({side})", project.name, figure.name));
                }
            }
        }
    }
    out
}

/// Whether a figure has a run to compare.
fn has_stats(figure: &Figure) -> bool {
    figure.stats().is_some()
}

/// Counted work that differs between the two records, as
/// `(project, counter, base, change)`.
fn changed_counts(base: &Record, change: &Record) -> Vec<(String, String, f64, f64)> {
    let mut out = Vec::new();
    for project in &change.projects {
        let Some(base_project) = base.projects.iter().find(|p| p.name == project.name) else {
            continue;
        };
        for figure in project.figures.iter().filter(|f| f.unit == Unit::Count) {
            let after = highest_count(Some(figure));
            let before = highest_count(base_project.figure(&figure.name));
            if after != before {
                out.push((project.name.clone(), figure.name.clone(), before, after));
            }
        }
        for figure in base_project
            .figures
            .iter()
            .filter(|f| f.unit == Unit::Count)
        {
            if project.figure(&figure.name).is_some() {
                continue;
            }
            let before = highest_count(Some(figure));
            if before != 0.0 {
                out.push((project.name.clone(), figure.name.clone(), before, 0.0));
            }
        }
    }
    out
}

/// Bytes as megabytes, or a dash for an absent figure.
pub fn format_mb(bytes: Option<f64>) -> String {
    match bytes {
        Some(b) if b > 0.0 => format!("{:.0} MB", b / (1024.0 * 1024.0)),
        _ => "-".to_string(),
    }
}

fn format_value(unit: Unit, value: f64) -> String {
    match unit {
        Unit::Seconds => format!("{value:.3}s"),
        Unit::Bytes => format_mb(Some(value)),
        Unit::Count | Unit::Percent => format!("{value}"),
    }
}

/// What the two records' conditions say about the comparison: a warning when
/// they don't compare, and the processors when those differ. Empty when
/// nothing does.
fn conditions_note(base: &Conditions, change: &Conditions) -> String {
    let mut note = String::new();
    if !base.comparable_with(change) {
        note.push_str(
            "\nwarning: the two records were measured under different conditions, so a \
             difference may come from the conditions rather than the change. Measure \
             both in one session on one machine.\n",
        );
    }
    if base.cpu_model != change.cpu_model {
        let _ = writeln!(
            note,
            "\nnote: the CPU model changed from {} to {}, so a difference may come from \
             the processor rather than the change.",
            base.cpu(),
            change.cpu()
        );
    }
    note
}

/// Invalid measurements cannot be compared; gate records require matching conditions.
fn validate_records(base: &Record, change: &Record) -> Result<()> {
    if base.kind != change.kind {
        bail!(
            "cannot compare a `{}` record with a `{}` record",
            base.kind,
            change.kind
        );
    }

    for record in [base, change] {
        for project in &record.projects {
            if let Some(reason) = &project.invalid_reason {
                bail!(
                    "invalid benchmark record {}: {}: {reason}",
                    record.label,
                    project.name
                );
            }
        }
    }

    if base.kind == "lsp-gate" && !base.conditions.comparable_with(&change.conditions) {
        bail!("LSP gate records require the same runner class and measurement conditions");
    }
    Ok(())
}

pub fn run(args: &CompareArgs) -> Result<()> {
    let root = workspace_root()?;
    let base = Record::load(&root, &args.base)?;
    let change = Record::load(&root, &args.change)?;
    validate_records(&base, &change)?;

    let _ = writeln!(std::io::stdout(), "base:   {}", base.conditions.describe());
    let _ = writeln!(
        std::io::stdout(),
        "change: {}",
        change.conditions.describe()
    );
    let _ = write!(
        std::io::stdout(),
        "{}",
        conditions_note(&base.conditions, &change.conditions)
    );

    let rows = compare(&base, &change);
    let unmatched = unmatched(&base, &change);
    if rows.is_empty() {
        bail!(
            "the records share no timing or memory figure to compare; measured in one alone: {}",
            if unmatched.is_empty() {
                "none".to_string()
            } else {
                unmatched.join(", ")
            }
        );
    }
    let _ = writeln!(std::io::stdout());
    let _ = writeln!(
        std::io::stdout(),
        "| project | figure | base | change | difference | threshold | verdict |\n\
         | --- | --- | --- | --- | --- | --- | --- |"
    );
    for row in &rows {
        let _ = writeln!(std::io::stdout(), "{}", row.render());
    }

    if !unmatched.is_empty() {
        let _ = writeln!(std::io::stdout());
        let _ = writeln!(
            std::io::stdout(),
            "Measured in one record alone, so not compared:"
        );
        let _ = writeln!(std::io::stdout());
        for figure in &unmatched {
            let _ = writeln!(std::io::stdout(), "- {figure}");
        }
    }

    let counts = changed_counts(&base, &change);
    if !counts.is_empty() {
        let _ = writeln!(std::io::stdout());
        let _ = writeln!(std::io::stdout(), "Counted work that changed:");
        let _ = writeln!(std::io::stdout());
        let _ = writeln!(
            std::io::stdout(),
            "| project | counter | base | change |\n| --- | --- | --- | --- |"
        );
        for (project, counter, before, after) in &counts {
            let _ = writeln!(
                std::io::stdout(),
                "| {project} | {counter} | {before} | {after} |"
            );
        }
    }

    let mut regressed: Vec<&str> = rows
        .iter()
        .filter(|r| r.regression)
        .map(|r| r.project.as_str())
        .collect();
    regressed.dedup();
    let _ = writeln!(std::io::stdout());
    if regressed.is_empty() {
        let _ = writeln!(std::io::stdout(), "No regression under REQ-3918.");
        return Ok(());
    }
    // REQ-7413: a regression goes into the pull request with a flamegraph of
    // the regressed run.
    let _ = writeln!(
        std::io::stdout(),
        "Regressed: attach a flamegraph of each regressed run to the pull request:"
    );
    let jobs = if change.conditions.jobs == "auto" {
        String::new()
    } else {
        format!(" --jobs {}", change.conditions.jobs)
    };
    for project in regressed {
        let _ = writeln!(
            std::io::stdout(),
            "  cargo flamegraph --profile dist -p vlied --bin vlied -o target/bench/{}-{}-{project}.svg \
             -- --oneshot check tests/.cache/check-corpus/{project}{jobs}",
            change.conditions.revision,
            change.label
        );
    }
    Ok(())
}
