// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_bench_harness::compare::report;
use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Unit};

fn project(name: &str, figures: Vec<Figure>) -> ProjectRecord {
    ProjectRecord {
        language: None,
        invalid_reason: None,
        name: name.into(),
        figures,
    }
}

fn record(jobs: &str, projects: Vec<ProjectRecord>) -> Record {
    Record {
        kind: "check".into(),
        label: "here".into(),
        gated: false,
        conditions: Conditions {
            revision: "abc".into(),
            profile: "dist".into(),
            machine: "m".into(),
            runner_class: None,
            cpu_model: None,
            jobs: jobs.into(),
            cache: "warm".into(),
            load: None,
        },
        projects,
    }
}

fn page(base: &Record, change: &Record) -> String {
    let mut out = Vec::new();
    report(base, change, &mut out).unwrap();
    String::from_utf8(out).unwrap()
}

fn total(name: &str, seconds: f64) -> ProjectRecord {
    project(
        name,
        vec![Figure::new("total", Unit::Seconds, vec![seconds])],
    )
}

#[test]
fn a_page_names_both_conditions_and_says_when_nothing_regressed() {
    let base = record("4", vec![total("p", 1.0)]);
    let line = "revision abc, profile dist, 4 jobs, warm stub cache, on m, \
                CPU unknown, load unknown";
    let expected = format!(
        "base:   {line}\nchange: {line}\n\n\
         | project | figure | base | change | difference | threshold | verdict |\n\
         | --- | --- | --- | --- | --- | --- | --- |\n\
         | p | total | 1.000s (0.0%) | 1.000s (0.0%) | +0.0% | 5.0% |  |\n\n\
         No regression under REQ-3918.\n"
    );
    assert_eq!(page(&base, &base), expected);
}

/// REQ-7413: each regressed project gets one flamegraph command, which
/// repeats the worker count the change was measured with.
#[test]
fn each_regressed_project_gets_one_flamegraph_command() {
    let both = |name: &str, seconds: f64| {
        project(
            name,
            vec![
                Figure::new("total", Unit::Seconds, vec![seconds]),
                Figure::new("peak", Unit::Bytes, vec![seconds * 1_048_576.0]),
            ],
        )
    };
    for (jobs, flag) in [("auto", ""), ("1", " --jobs 1")] {
        let base = record(jobs, vec![both("a", 1.0), total("b", 1.0), total("c", 1.0)]);
        let change = record(jobs, vec![both("a", 2.0), total("b", 1.0), total("c", 2.0)]);
        let page = page(&base, &change);
        assert!(
            page.contains("| a | peak | 1 MB (0.0%) | 2 MB (0.0%) | +100.0% |"),
            "{page}"
        );
        let commands: Vec<&str> = page
            .lines()
            .filter(|l| l.starts_with("  cargo flamegraph"))
            .collect();
        let command = |p: &str| {
            format!(
                "  cargo flamegraph --profile dist -p vlied --bin vlied -o \
                 target/bench/abc-here-{p}.svg -- --oneshot check \
                 tests/.cache/check-corpus/{p}{flag}"
            )
        };
        assert_eq!(commands, [command("a"), command("c")], "jobs: {jobs}");
    }
}

/// A figure whose runs all failed has nothing to compare: it is named for the
/// record that did measure it.
#[test]
fn a_figure_without_runs_is_not_compared() {
    let with = |samples| {
        record(
            "1",
            vec![project(
                "p",
                vec![
                    Figure::new("total", Unit::Seconds, vec![1.0]),
                    Figure::new("wait", Unit::Seconds, samples),
                ],
            )],
        )
    };
    let page = page(&with(vec![]), &with(vec![1.0]));
    assert!(!page.contains("| p | wait |"), "{page}");
    assert!(page.contains("- p: wait (change)"), "{page}");
    assert!(!page.contains("(base)"), "{page}");
}

#[test]
fn records_of_two_kinds_are_refused_before_anything_is_written() {
    let base = record("1", vec![total("p", 1.0)]);
    let mut change = base.clone();
    change.kind = "edit".into();
    let mut out = Vec::new();
    assert!(report(&base, &change, &mut out).is_err());
    assert!(out.is_empty());
}

#[test]
fn records_that_share_nothing_name_what_each_measured_alone() {
    for (base, change, alone) in [
        (
            vec![total("a", 1.0)],
            vec![total("b", 1.0)],
            "a (base), b (change)",
        ),
        (vec![], vec![], "none"),
    ] {
        let mut out = Vec::new();
        let error = report(&record("1", base), &record("1", change), &mut out).unwrap_err();
        assert!(
            error
                .to_string()
                .ends_with(&format!("measured in one alone: {alone}")),
            "{error}"
        );
    }
}
