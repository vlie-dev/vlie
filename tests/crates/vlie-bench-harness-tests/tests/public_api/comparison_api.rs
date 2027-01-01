// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;
use clap::Parser;
use vlie_bench_harness::compare::{CompareArgs, run};
use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Stats, Unit};

#[derive(Parser)]
struct Cli {
    #[command(flatten)]
    args: CompareArgs,
}

fn compare_paths(base: &str, change: &str) -> Result<()> {
    run(&Cli::parse_from(["compare", base, change]).args)
}

fn compare_records(base: &Record, change: &Record) -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let mut base = base.clone();
    base.label = "base".into();
    let mut change = change.clone();
    change.label = "change".into();
    let before = base.save(dir.path())?;
    let after = change.save(dir.path())?;
    compare_paths(before.to_str().unwrap(), after.to_str().unwrap())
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
    let compared = |change: String| compare_paths(&base, &change);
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
    let valid = record(
        "4",
        vec![Figure::new("total", Unit::Seconds, vec![1.0, 1.1])],
    );
    let mut invalid = valid.clone();
    invalid.projects[0].invalid_reason = Some("cold condition failed".to_string());
    assert!(
        compare_records(&invalid, &valid)
            .unwrap_err()
            .to_string()
            .contains("cold condition failed")
    );
    assert!(
        compare_records(&valid, &invalid)
            .unwrap_err()
            .to_string()
            .contains("cold condition failed")
    );
}

#[test]
fn nightly_records_compare_only_on_the_same_runner_class() {
    let mut base = record(
        "4",
        vec![Figure::new("total", Unit::Seconds, vec![1.0, 1.1])],
    );
    base.kind = "lsp-gate".into();
    base.conditions.runner_class = Some("hosted".into());
    let mut change = base.clone();
    assert!(compare_records(&base, &change).is_ok());
    // Records of two runs compare whatever the load of each was.
    change.conditions.load = Some("3.10, 2.00, 1.00".into());
    assert!(compare_records(&base, &change).is_ok());
    change.conditions.cpu_model = Some("new CPU".into());
    assert!(compare_records(&base, &change).is_ok());
    change.conditions.runner_class = Some("another runner class".into());
    assert!(
        compare_records(&base, &change)
            .unwrap_err()
            .to_string()
            .contains("same runner class")
    );
    change.conditions.runner_class = None;
    assert!(
        compare_records(&base, &change)
            .unwrap_err()
            .to_string()
            .contains("same runner class")
    );
    change.kind = "lsp".into();
    assert!(
        compare_records(&base, &change)
            .unwrap_err()
            .to_string()
            .contains("cannot compare")
    );
}

/// Re-enter the actual public comparison in a child test process, isolating
/// stdout capture from other tests. No benchmark or external compiler runs.
const OUTPUT_BASE: &str = "VLIE_TEST_COMPARISON_BASE";
const OUTPUT_CHANGE: &str = "VLIE_TEST_COMPARISON_CHANGE";
const OUTPUT_RESULT: &str = "VLIE_TEST_COMPARISON_RESULT ";

fn run_output_child() -> bool {
    use std::io::Write as _;

    let Ok(base) = std::env::var(OUTPUT_BASE) else {
        return false;
    };
    let change = std::env::var(OUTPUT_CHANGE).unwrap();
    let result = compare_paths(&base, &change);
    let result = match result {
        Ok(()) => "ok".to_string(),
        Err(error) => format!("error: {error}"),
    };
    writeln!(std::io::stdout(), "\n{OUTPUT_RESULT}{result}").unwrap();
    true
}

struct ComparisonOutput {
    page: String,
    result: String,
}

struct TimingRow<'a> {
    line: &'a str,
    figure: &'a str,
    regression: bool,
}

impl ComparisonOutput {
    fn timing_rows(&self) -> Vec<TimingRow<'_>> {
        self.page
            .lines()
            .filter_map(|line| {
                let cells: Vec<_> = line
                    .strip_prefix("| ")?
                    .strip_suffix('|')?
                    .split('|')
                    .map(str::trim)
                    .collect();
                if cells.len() != 7 || matches!(cells[0], "project" | "---") {
                    return None;
                }
                Some(TimingRow {
                    line,
                    figure: cells[1],
                    regression: cells[6] == "regression",
                })
            })
            .collect()
    }

    fn changed_counts(&self) -> Vec<(String, String, f64, f64)> {
        self.page
            .lines()
            .filter_map(|line| {
                let cells: Vec<_> = line
                    .strip_prefix("| ")?
                    .strip_suffix('|')?
                    .split('|')
                    .map(str::trim)
                    .collect();
                if cells.len() != 4 || matches!(cells[0], "project" | "---") {
                    return None;
                }
                Some((
                    cells[0].into(),
                    cells[1].into(),
                    cells[2].parse().unwrap(),
                    cells[3].parse().unwrap(),
                ))
            })
            .collect()
    }

    fn unmatched(&self) -> Vec<&str> {
        self.page
            .lines()
            .filter_map(|line| line.strip_prefix("- "))
            .collect()
    }

    fn notes(&self) -> Vec<&str> {
        self.page
            .lines()
            .filter(|line| line.starts_with("note: ") || line.starts_with("warning: "))
            .collect()
    }

    fn assert_success(&self) {
        assert_eq!(self.result, "ok", "{}", self.page);
    }
}

fn comparison_output(base: &Record, change: &Record) -> ComparisonOutput {
    let dir = tempfile::tempdir().unwrap();
    let mut before = base.clone();
    before.label = "base".into();
    let mut after = change.clone();
    after.label = "change".into();
    let before = before.save(dir.path()).unwrap();
    let after = after.save(dir.path()).unwrap();
    let name = std::thread::current().name().unwrap().to_string();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &name, "--nocapture"])
        .env(OUTPUT_BASE, before)
        .env(OUTPUT_CHANGE, after)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let page = String::from_utf8(output.stdout).unwrap();
    let result = page
        .lines()
        .find_map(|line| line.strip_prefix(OUTPUT_RESULT))
        .expect("the child actually ran the public comparison")
        .to_string();
    ComparisonOutput { page, result }
}

fn stats(min: f64, spread: f64) -> Stats {
    Stats {
        min,
        max: min * (1.0 + spread),
    }
}

fn is_regression(base: &Stats, change: &Stats) -> bool {
    let record_of = |stats: &Stats| {
        record(
            "1",
            vec![Figure::new(
                "total",
                Unit::Seconds,
                vec![stats.min, stats.max],
            )],
        )
    };
    let result = comparison_output(&record_of(base), &record_of(change));
    result.assert_success();
    let rows = result.timing_rows();
    assert_eq!(rows.len(), 1);
    rows[0].regression
}

/// Count reporting follows the timing table, so give count-only fixtures a
/// common, unchanged timing figure without altering their count samples.
fn with_timing(mut record: Record) -> Record {
    record.projects[0]
        .figures
        .push(Figure::new("total", Unit::Seconds, vec![1.0]));
    record
}

fn changed_counts(base: &Record, change: &Record) -> Vec<(String, String, f64, f64)> {
    let result = comparison_output(&with_timing(base.clone()), &with_timing(change.clone()));
    result.assert_success();
    result.changed_counts()
}

/// A project whose own spread is 13% moves 12% without a regression and
/// 14% with one: the spread, not the 5% floor, sets the threshold.
#[test]
fn a_noisy_base_raises_the_threshold_to_its_spread() {
    if run_output_child() {
        return;
    }
    let base = stats(1.0, 0.13);
    assert!(!is_regression(&base, &stats(1.12, 0.01)));
    assert!(is_regression(&base, &stats(1.14, 0.01)));
}

/// A noisy change raises the threshold the same way a noisy base does.
#[test]
fn a_noisy_change_raises_the_threshold_to_its_spread() {
    if run_output_child() {
        return;
    }
    let base = stats(1.0, 0.01);
    assert!(!is_regression(&base, &stats(1.09, 0.10)));
    assert!(is_regression(&base, &stats(1.11, 0.10)));
}

/// Two quiet runs still need more than 5% to flag.
#[test]
fn quiet_runs_are_held_to_the_five_percent_floor() {
    if run_output_child() {
        return;
    }
    let base = stats(2.0, 0.01);
    assert!(!is_regression(&base, &stats(2.09, 0.02)));
    assert!(is_regression(&base, &stats(2.11, 0.02)));
}

/// A change faster than its base is never a regression.
#[test]
fn an_improvement_is_not_a_regression() {
    if run_output_child() {
        return;
    }
    assert!(!is_regression(&stats(1.0, 0.0), &stats(0.5, 0.0)));
}

/// A runner class compares across its processors and names them; without
/// one, another processor is another machine.
#[test]
fn a_changed_processor_is_named_and_warns_only_without_a_runner_class() {
    if run_output_child() {
        return;
    }
    let mut base = with_timing(record("4", vec![]));
    let mut change = base.clone();
    let same = comparison_output(&base, &change);
    same.assert_success();
    assert!(same.notes().is_empty());

    change.conditions.cpu_model = Some("new CPU".into());
    let note = "note: the CPU model changed from old CPU to new CPU";
    let alone = comparison_output(&base, &change);
    alone.assert_success();
    let alone = alone.notes().join("\n");
    assert!(alone.contains("warning: "), "{alone}");
    assert!(alone.contains(note), "{alone}");

    base.conditions.runner_class = Some("hosted".into());
    change.conditions.runner_class = Some("hosted".into());
    let hosted = comparison_output(&base, &change);
    hosted.assert_success();
    let hosted = hosted.notes().join("\n");
    assert!(!hosted.contains("warning: "), "{hosted}");
    assert!(hosted.contains(note), "{hosted}");
}

/// A share moves with the figure it's of, so it's never a row of its own.
#[test]
fn compare_leaves_out_shares() {
    if run_output_child() {
        return;
    }
    let with_growth = |growth| {
        let figures = vec![Figure::new("growth", Unit::Percent, vec![growth])];
        record("4", figures)
    };
    let (base, change) = (with_growth(1.0), with_growth(9.0));
    let shares_only = comparison_output(&base, &change);
    assert!(shares_only.result.contains("no timing or memory"));
    assert!(shares_only.timing_rows().is_empty());
    let anchored = comparison_output(&with_timing(base), &with_timing(change));
    anchored.assert_success();
    let rows = anchored.timing_rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].figure, "total");
    assert!(anchored.changed_counts().is_empty());
}

/// Phase times compare only between two `--jobs 1` records, and counts
/// are never judged as timings.
#[test]
fn compare_skips_phase_times_off_one_worker_and_counts() {
    if run_output_child() {
        return;
    }
    let figures = |total: f64, phase: f64| {
        vec![
            Figure::new("total", Unit::Seconds, vec![total, total]),
            Figure::new("phase:inference", Unit::Seconds, vec![phase]),
            Figure::new("count:bodies_inferred", Unit::Count, vec![10.0]),
        ]
    };
    let base = record("16", figures(1.0, 1.0));
    let change = record("16", figures(1.2, 2.0));

    let result = comparison_output(&base, &change);
    result.assert_success();
    let rows = result.timing_rows();

    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].figure, "total");
    assert!(rows[0].regression);

    let result = comparison_output(
        &record("1", figures(1.0, 1.0)),
        &record("1", figures(1.0, 2.0)),
    );
    result.assert_success();
    let rows = result.timing_rows();
    assert_eq!(
        rows.iter()
            .filter(|r| r.regression)
            .map(|r| r.figure)
            .collect::<Vec<_>>(),
        ["phase:inference"]
    );
}

/// An error in a later run counts as much as one in the first.
#[test]
fn changed_counts_reads_every_run() {
    if run_output_child() {
        return;
    }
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
    if run_output_child() {
        return;
    }
    let of = |samples: &[f64]| {
        record(
            "1",
            vec![Figure::new("wait", Unit::Seconds, samples.to_vec())],
        )
    };
    let row = |base: &[f64]| {
        let result = comparison_output(&of(base), &of(&[0.5]));
        result.assert_success();
        let rows = result.timing_rows();
        assert_eq!(rows.len(), 1);
        rows[0].line.to_string()
    };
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
    if run_output_child() {
        return;
    }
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
    let result = comparison_output(&base, &change);
    result.assert_success();
    assert_eq!(
        result.unmatched(),
        [
            "vavr: peak_rss (base)",
            "pmd (base)",
            "vavr: memos (change)"
        ]
    );
}

#[test]
fn changed_counts_reports_removed_base_counters() {
    if run_output_child() {
        return;
    }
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
    if run_output_child() {
        return;
    }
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
    let result = comparison_output(&base, &change);
    result.assert_success();
    let rows = result.timing_rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].figure, "full");
    assert!(!rows[0].regression);
    assert_eq!(
        result.changed_counts(),
        vec![("kotlin (full)".into(), "bytes".into(), 1000.0, 5000.0)]
    );
}
