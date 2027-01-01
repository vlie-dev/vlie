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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::Conditions;

    fn stats(min: f64, spread: f64) -> Stats {
        Stats {
            min,
            max: min * (1.0 + spread),
        }
    }

    /// A project whose own spread is 13% moves 12% without a regression and
    /// 14% with one: the spread, not the 5% floor, sets the threshold.
    #[test]
    fn a_noisy_base_raises_the_threshold_to_its_spread() {
        let base = stats(1.0, 0.13);
        assert!(!is_regression(&base, &stats(1.12, 0.01)));
        assert!(is_regression(&base, &stats(1.14, 0.01)));
    }

    /// A noisy change raises the threshold the same way a noisy base does.
    #[test]
    fn a_noisy_change_raises_the_threshold_to_its_spread() {
        let base = stats(1.0, 0.01);
        assert!(!is_regression(&base, &stats(1.09, 0.10)));
        assert!(is_regression(&base, &stats(1.11, 0.10)));
    }

    /// Two quiet runs still need more than 5% to flag.
    #[test]
    fn quiet_runs_are_held_to_the_five_percent_floor() {
        let base = stats(2.0, 0.01);
        assert!(!is_regression(&base, &stats(2.09, 0.02)));
        assert!(is_regression(&base, &stats(2.11, 0.02)));
    }

    /// A change faster than its base is never a regression.
    #[test]
    fn an_improvement_is_not_a_regression() {
        assert!(!is_regression(&stats(1.0, 0.0), &stats(0.5, 0.0)));
    }

    fn record(jobs: &str, figures: Vec<Figure>) -> Record {
        Record {
            kind: "check".to_string(),
            label: "test".to_string(),
            gated: false,
            conditions: Conditions {
                revision: "abc".to_string(),
                profile: "dist".to_string(),
                machine: "m".to_string(),
                runner_class: None,
                cpu_model: Some("old CPU".to_string()),
                jobs: jobs.to_string(),
                cache: "warm".to_string(),
                load: None,
            },
            projects: vec![ProjectRecord {
                language: None,
                invalid_reason: None,
                name: "vavr".to_string(),
                figures,
            }],
        }
    }

    /// Two records with nothing in common can't show that nothing regressed.
    #[test]
    fn records_that_share_no_figure_are_refused() {
        let root = tempfile::tempdir().unwrap();
        let saved = |name: &str, project: &str, figure: &str| {
            let mut record = record(
                "4",
                vec![Figure::new(figure, Unit::Seconds, vec![1.0, 1.1])],
            );
            record.label = name.to_string();
            record.projects[0].name = project.to_string();
            record.save(root.path()).unwrap().display().to_string()
        };
        let base = saved("base", "vavr", "total");
        let compared = |change: String| {
            run(&CompareArgs {
                base: base.clone(),
                change,
            })
        };
        assert!(compared(saved("same", "vavr", "total")).is_ok());
        for change in [
            saved("project", "pmd", "total"),
            saved("figure", "vavr", "other"),
        ] {
            let error = compared(change).unwrap_err();
            assert!(error.to_string().contains("no timing or memory"), "{error}");
        }
    }

    #[test]
    fn invalid_cold_records_cannot_be_compared() {
        let valid = record("4", vec![]);
        let mut invalid = valid.clone();
        invalid.projects[0].invalid_reason = Some("cold condition failed".to_string());
        assert!(validate_records(&invalid, &valid).is_err());
        assert!(validate_records(&valid, &invalid).is_err());
    }

    #[test]
    fn nightly_records_compare_only_on_the_same_runner_class() {
        let mut base = record("4", vec![]);
        base.kind = "lsp-gate".into();
        base.conditions.runner_class = Some("hosted".into());
        let mut change = base.clone();
        assert!(validate_records(&base, &change).is_ok());
        // Records of two runs compare whatever the load of each was.
        change.conditions.load = Some("3.10, 2.00, 1.00".into());
        assert!(validate_records(&base, &change).is_ok());
        change.conditions.cpu_model = Some("new CPU".into());
        assert!(validate_records(&base, &change).is_ok());
        change.conditions.runner_class = Some("another runner class".into());
        assert!(validate_records(&base, &change).is_err());
        change.conditions.runner_class = None;
        assert!(validate_records(&base, &change).is_err());
        change.kind = "lsp".into();
        assert!(validate_records(&base, &change).is_err());
    }

    /// A runner class compares across its processors and names them; without
    /// one, another processor is another machine.
    #[test]
    fn a_changed_processor_is_named_and_warns_only_without_a_runner_class() {
        let mut base = record("4", vec![]).conditions;
        let mut change = base.clone();
        assert_eq!(conditions_note(&base, &change), "");

        change.cpu_model = Some("new CPU".into());
        let note = "note: the CPU model changed from old CPU to new CPU";
        let alone = conditions_note(&base, &change);
        assert!(alone.contains("warning: "), "{alone}");
        assert!(alone.contains(note), "{alone}");

        base.runner_class = Some("hosted".into());
        change.runner_class = Some("hosted".into());
        let hosted = conditions_note(&base, &change);
        assert!(!hosted.contains("warning: "), "{hosted}");
        assert!(hosted.contains(note), "{hosted}");
    }

    /// A share moves with the figure it's of, so it's never a row of its own.
    #[test]
    fn compare_leaves_out_shares() {
        let with_growth = |growth| {
            let figures = vec![Figure::new("growth", Unit::Percent, vec![growth])];
            record("4", figures)
        };
        let (base, change) = (with_growth(1.0), with_growth(9.0));
        assert!(compare(&base, &change).is_empty());
        assert!(changed_counts(&base, &change).is_empty());
    }

    /// Phase times compare only between two `--jobs 1` records, and counts
    /// are never judged as timings.
    #[test]
    fn compare_skips_phase_times_off_one_worker_and_counts() {
        let figures = |total: f64, phase: f64| {
            vec![
                Figure::new("total", Unit::Seconds, vec![total, total]),
                Figure::new("phase:inference", Unit::Seconds, vec![phase]),
                Figure::new("count:bodies_inferred", Unit::Count, vec![10.0]),
            ]
        };
        let base = record("16", figures(1.0, 1.0));
        let change = record("16", figures(1.2, 2.0));

        let rows = compare(&base, &change);

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].figure, "total");
        assert!(rows[0].regression);

        let rows = compare(
            &record("1", figures(1.0, 1.0)),
            &record("1", figures(1.0, 2.0)),
        );
        assert_eq!(
            rows.iter()
                .filter(|r| r.regression)
                .map(|r| r.figure.as_str())
                .collect::<Vec<_>>(),
            ["phase:inference"]
        );
    }

    /// An error in a later run counts as much as one in the first.
    #[test]
    fn changed_counts_reads_every_run() {
        let errors = |samples: &[f64]| {
            record(
                "1",
                vec![Figure::new("errors", Unit::Count, samples.to_vec())],
            )
        };
        let changed = |before, after| vec![("vavr".into(), "errors".into(), before, after)];
        let (clean, failed) = (errors(&[0.0, 0.0, 0.0]), errors(&[0.0, 0.0, 2.0]));
        assert_eq!(changed_counts(&clean, &failed), changed(0.0, 2.0));
        assert_eq!(changed_counts(&failed, &clean), changed(2.0, 0.0));
        assert_eq!(
            changed_counts(&failed, &record("1", vec![])),
            changed(2.0, 0.0)
        );
        assert!(changed_counts(&failed, &failed).is_empty());
    }

    #[test]
    fn a_base_of_zero_has_no_percentage() {
        let of = |samples: &[f64]| {
            record(
                "1",
                vec![Figure::new("wait", Unit::Seconds, samples.to_vec())],
            )
        };
        let row = |base: &[f64]| compare(&of(base), &of(&[0.5])).remove(0).render();
        assert_eq!(
            row(&[0.0]),
            "| vavr | wait | 0.000s (0.0%) | 0.500s (0.0%) | n/a | 5.0% | regression |"
        );
        assert_eq!(
            row(&[1.0]),
            "| vavr | wait | 1.000s (0.0%) | 0.500s (0.0%) | -50.0% | 5.0% |  |"
        );
    }

    #[test]
    fn a_figure_one_record_lacks_is_named_with_its_record() {
        let total = Figure::new("total", Unit::Seconds, vec![1.0]);
        let mut base = record(
            "4",
            vec![
                total.clone(),
                Figure::new("peak_rss", Unit::Bytes, vec![2.0]),
                Figure::new("files", Unit::Count, vec![3.0]),
            ],
        );
        let mut pmd = base.projects[0].clone();
        pmd.name = "pmd".to_string();
        let change = record(
            "4",
            vec![total, Figure::new("memos", Unit::Bytes, vec![4.0])],
        );
        base.projects.push(pmd);
        assert_eq!(
            unmatched(&base, &change),
            [
                "vavr: peak_rss (base)",
                "pmd (base)",
                "vavr: memos (change)"
            ]
        );
    }

    #[test]
    fn changed_counts_reports_removed_base_counters() {
        let base = record(
            "1",
            vec![
                Figure::new("count:kept", Unit::Count, vec![5.0]),
                Figure::new("count:removed", Unit::Count, vec![7.0]),
            ],
        );
        let change = record("1", vec![Figure::new("count:kept", Unit::Count, vec![5.0])]);
        assert_eq!(
            changed_counts(&base, &change),
            vec![("vavr".into(), "count:removed".into(), 7.0, 0.0)]
        );
    }

    #[test]
    fn compare_treats_parse_bytes_metadata_as_count_not_memory_regression() {
        let make = |secs: f64, bytes: f64| Record {
            kind: "parse".into(),
            label: "parse".into(),
            gated: false,
            conditions: Conditions {
                revision: "abc".into(),
                profile: "dist".into(),
                machine: "m".into(),
                runner_class: None,
                cpu_model: None,
                jobs: "auto".into(),
                cache: "warm".into(),
                load: None,
            },
            projects: vec![ProjectRecord {
                language: None,
                invalid_reason: None,
                name: "kotlin (full)".into(),
                figures: vec![
                    Figure::new("full", Unit::Seconds, vec![secs]),
                    Figure::new("bytes", Unit::Count, vec![bytes]),
                ],
            }],
        };
        let base = make(1.0, 1000.0);
        let change = make(1.0, 5000.0);
        let rows = compare(&base, &change);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].figure, "full");
        assert!(!rows[0].regression);
        assert_eq!(
            changed_counts(&base, &change),
            vec![("kotlin (full)".into(), "bytes".into(), 1000.0, 5000.0)]
        );
    }
}
