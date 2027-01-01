// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;
use clap::Parser;
use vlie_bench_harness::compare::{CompareArgs, run};
use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Unit};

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
    let valid = record("4", vec![Figure::new("total", Unit::Seconds, vec![1.0, 1.1])]);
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
    let mut base = record("4", vec![Figure::new("total", Unit::Seconds, vec![1.0, 1.1])]);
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
