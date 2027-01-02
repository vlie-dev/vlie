// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use vlie_test_mocks::xtask_files::MemoryFiles;
use vlie_xtask_core::report::{self, Pipeline, ReportInput, Run};

#[derive(Default)]
struct Artifacts(MemoryFiles);
impl Artifacts {
    fn new() -> Self {
        Self::default()
    }
    fn with(self, artifact: &str, file: &str, content: &Value) -> Self {
        self.with_text(artifact, file, &content.to_string())
    }
    fn with_text(mut self, artifact: &str, file: &str, content: &str) -> Self {
        self.0.insert(
            Path::new("artifacts").join(artifact).join(file),
            content.as_bytes(),
        );
        self
    }
    fn report(&self, pipeline: Pipeline, jobs: &Value) -> Written {
        self.write(pipeline, &needs(jobs)).1
    }
    fn write(&self, pipeline: Pipeline, needs: &str) -> (Option<String>, Written) {
        report_with_previous(pipeline, self, needs, None)
    }
}

struct Written {
    report: Value,
    summary: String,
    snapshot: Value,
}

fn report_with_previous(
    pipeline: Pipeline,
    artifacts: &Artifacts,
    needs: &str,
    previous: Option<&str>,
) -> (Option<String>, Written) {
    report_with_run(
        pipeline,
        artifacts,
        needs,
        previous,
        Run {
            commit: None,
            id: Some("7".to_owned()),
            url: Some("https://github.com/o/r/actions/runs/7".to_owned()),
            event: None,
            time: "2026-12-31T01:00:00Z".to_owned(),
        },
    )
}

fn report_with_run(
    pipeline: Pipeline,
    artifacts: &Artifacts,
    needs: &str,
    previous: Option<&str>,
    run: Run,
) -> (Option<String>, Written) {
    // Each run sees its own prior snapshot without changing the shared input.
    let mut files = artifacts.0.clone();
    let previous_path = Path::new("previous.json");
    if let Some(previous) = previous {
        files.insert(previous_path.to_path_buf(), previous.as_bytes());
    }
    let output = report::render(
        &files,
        ReportInput {
            pipeline,
            run,
            artifacts: Path::new("artifacts"),
            needs,
            previous: Some(previous_path),
        },
    )
    .unwrap();
    let error = output.verdict().err().map(|error| error.to_string());
    (
        error,
        Written {
            report: serde_json::from_str(&output.report_json).unwrap(),
            summary: output.summary,
            snapshot: serde_json::from_str(&output.snapshot_json).unwrap(),
        },
    )
}

/// The `needs` context of jobs with these results. `gate` has the decision of
/// the nightly gate as its value.
fn needs(jobs: &Value) -> String {
    let jobs = jobs.as_object().unwrap().iter();
    let jobs = jobs.map(|(name, result)| {
        let job = if name == "gate" {
            json!({"result": "success", "outputs": {"run": result}})
        } else {
            json!({"result": result, "outputs": {}})
        };
        (name.clone(), job)
    });
    Value::Object(jobs.collect()).to_string()
}

fn conditions() -> Value {
    json!({
        "revision": "ce47cc7b5412", "profile": "release", "machine": "linux x86_64, 4 cores",
        "runner_class": "hosted", "cpu_model": "EPYC", "jobs": "auto", "cache": "warm",
        "load": "0.50, 1.25, 2.00"
    })
}

/// A record with one input, `p`.
fn record(kind: &str, gated: bool, figures: &Value) -> Value {
    json!({
        "kind": kind, "label": format!("a-{kind}"), "gated": gated, "conditions": conditions(),
        "projects": [{"name": "p", "language": "java", "figures": figures}]
    })
}

/// A time with a budget of 50 ms.
fn latency(samples: &[f64]) -> Value {
    json!([{
        "name": "p95 hover", "unit": "seconds", "samples": samples,
        "budget": {"limit": 0.05, "inclusive": false}
    }])
}

/// The jobs of a nightly run whose parts were all skipped.
fn skipped_night(gate: Option<&str>) -> Value {
    let mut jobs = json!({"policies": "success"});
    for part in [
        "binaries",
        "build-and-test",
        "corpora",
        "first-use",
        "kotlin-probes",
        "lsp-budgets",
        "memory",
        "oracle",
        "platforms",
    ] {
        jobs[part] = "skipped".into();
    }
    if let Some(gate) = gate {
        jobs["gate"] = gate.into();
    }
    jobs
}

/// Whoever packages or uploads the snapshot finds one after every run.
#[test]
fn a_run_without_figures_has_an_empty_snapshot() {
    let artifacts = Artifacts::new();
    for (pipeline, name) in [
        (Pipeline::Ci, "ci"),
        (Pipeline::Nightly, "nightly"),
        (Pipeline::Prepare, "prepare"),
        (Pipeline::Release, "release"),
    ] {
        let (_, written) = artifacts.write(pipeline, "{}");
        let snapshot = written.snapshot;
        assert_eq!(snapshot["schema_version"], 1);
        assert_eq!(snapshot["pipeline"], name);
        assert_eq!(snapshot["records"], json!([]));
    }
}

#[test]
fn a_failure_fails_the_command_after_it_wrote_the_files() {
    let artifacts = Artifacts::new().with(
        "lsp-a",
        "a.json",
        &record("lsp-gate", true, &latency(&[0.06])),
    );
    let (error, written) = artifacts.write(Pipeline::Ci, &needs(&json!({"binaries": "skipped"})));
    assert_eq!(error.as_deref(), Some("failures in the report: 1"));
    let report = &written.report;
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["status"], "fail");
    let head = "# CI report\n\n**Failed**: failures: 1";
    assert!(written.summary.starts_with(head));
    assert_eq!(written.snapshot["records"].as_array().unwrap().len(), 1);
}

/// Neither the jobs nor the artifacts have to be readable for a report.
#[test]
fn a_run_that_can_not_be_read_has_a_report_that_says_so() {
    let first = |written: &Written| {
        let message = written.report["findings"][0]["message"].as_str().unwrap();
        message.to_owned()
    };
    let (error, written) = Artifacts::new().write(Pipeline::Ci, "{");
    assert_eq!(error.as_deref(), Some("failures in the report: 1"));
    let message = first(&written);
    assert!(
        message.starts_with("the results of the needed jobs are malformed: "),
        "{message}"
    );

    let mut artifacts = Artifacts::new();
    artifacts.0.insert(PathBuf::from("artifacts"), Vec::new());
    let (_, written) = artifacts.write(Pipeline::Ci, "{}");
    let findings = written.report["findings"].as_array().unwrap();
    assert_eq!(findings[0]["severity"], "fail");
    assert!(
        findings[0]["message"]
            .as_str()
            .unwrap()
            .starts_with("the artifacts can't be read: "),
        "{findings:?}"
    );
}

/// A night is published whatever these parts found, so its report has to fail
/// for each of them, and to leave the snapshot that the package holds.
#[test]
fn a_failed_part_fails_the_report_and_leaves_the_snapshot() {
    let artifacts = Artifacts::new().with(
        "lsp-ubuntu-24.04-keystroke",
        "a.json",
        &record("keystroke", true, &latency(&[0.01])),
    );
    for part in [
        "corpora",
        "first-use",
        "kotlin-probes",
        "lsp-budgets",
        "memory",
        "oracle",
    ] {
        for result in ["failure", "cancelled"] {
            let mut jobs = skipped_night(Some("true"));
            jobs[part] = result.into();
            let (error, written) = artifacts.write(Pipeline::Nightly, &needs(&jobs));
            assert!(error.is_some(), "{part}");
            let finding = json!({
                "severity": "fail", "section": "jobs", "message": format!("{part} ended with {result}")
            });
            let findings = written.report["findings"].as_array().unwrap();
            assert!(findings.contains(&finding), "{findings:?}");
            assert!(
                written
                    .summary
                    .starts_with("# Nightly report\n\n**Failed**")
            );
            let kinds: Vec<_> = written.snapshot["records"]
                .as_array()
                .unwrap()
                .iter()
                .map(|record| record["kind"].as_str().unwrap())
                .collect();
            assert_eq!(kinds, ["keystroke"]);
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Status {
    Warn,
    Fail,
}

/// The findings published in the report JSON, including exact severity and message.
fn listed(report: &Value) -> Vec<(Status, String)> {
    report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| {
            (
                serde_json::from_value(finding["severity"].clone()).unwrap(),
                finding["message"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn problems(record: &Value) -> Vec<(Status, String)> {
    let artifacts = Artifacts::new().with("lsp-a", "a.json", record);
    listed(
        &artifacts
            .report(Pipeline::Ci, &json!({"binaries": "skipped"}))
            .report,
    )
}

fn corpus_project(name: &str, changes: &Value) -> Value {
    let mut project = json!({
        "name": name, "commit": "c", "sync": "synced", "duration_secs": 1.5,
        "peak_rss_bytes": 200_000_000_u64, "lines": 1000, "counted": 0, "added": 0, "fixed": 2,
        "regressed": false, "crashed": false, "has_baseline": true, "by_code": {}
    });
    let fields = changes.as_object().unwrap().clone();
    project.as_object_mut().unwrap().extend(fields);
    project
}

/// A tool that crashed on a part of a shard leaves the job green, so the report
/// has to say that the figures lack that part.
#[test]
fn a_run_of_the_oracle_without_a_verdict_is_a_finding() {
    let failed = json!([{"bundle": "b"}, {"bundle": "c"}]);
    for (suite, run) in [
        (
            "javac",
            json!({"javac": "javac 27", "examples": 3, "keys": {}, "failed_runs": failed}),
        ),
        ("kotlin", json!({"summary": {}, "failed_runs": failed})),
    ] {
        let artifact = format!("oracle-{suite}-1-of-1");
        let file = format!("report-{suite}-1-of-1.json");
        let artifacts = Artifacts::new().with(&artifact, &file, &run);
        let written = artifacts.report(Pipeline::Ci, &json!({"binaries": "skipped"}));
        let report = &written.report;
        let message = format!("{suite}-1-of-1: 2 tool runs gave no verdict");
        assert_eq!(listed(report), [(Status::Warn, message)]);
        let counts = report["sections"]["oracle"][0]["counts"]
            .as_array()
            .unwrap();
        assert!(
            counts
                .iter()
                .any(|count| count["name"] == "failed_runs" && count["value"] == 2),
            "{counts:?}"
        );
    }
}

/// `REQ-9701`: a corpus project whose job died is named, and not only missing
/// from the number of projects.
#[test]
fn a_corpus_project_without_a_result_fails_the_report() {
    let run = json!({
        "projects": [corpus_project("a", &json!({}))], "without_result": ["b", "c"]
    });
    let artifacts = Artifacts::new().with("corpus-report-java", "report.json", &run);
    let written = artifacts.report(Pipeline::Ci, &json!({"binaries": "skipped"}));
    let report = &written.report;
    let message = "java projects that left no result: b, c".to_owned();
    assert_eq!(listed(report), [(Status::Fail, message)]);
}

/// The limit of 50 ms is exclusive, so its message says that 50 ms is over it.
#[test]
fn only_a_gated_record_fails_on_a_missed_budget() {
    let message = "p, p95 hover: 50.00 ms misses the budget of < 50.00 ms";
    for (gated, severity) in [(true, Status::Fail), (false, Status::Warn)] {
        assert_eq!(
            problems(&record("lsp-gate", gated, &latency(&[0.05, 0.06]))),
            [(severity, message.to_owned())]
        );
    }
}

#[test]
fn a_budget_judges_the_fastest_run_and_the_highest_count() {
    assert!(problems(&record("lsp-gate", true, &latency(&[0.09, 0.02]))).is_empty());
    let errors = json!([{
        "name": "errors hover", "unit": "count", "samples": [0.0, 2.0],
        "budget": {"limit": 0.0, "inclusive": true}
    }]);
    let message = "p, errors hover: 2, and the limit is zero";
    assert_eq!(
        problems(&record("lsp-gate", true, &errors)),
        [(Status::Fail, message.to_owned())]
    );
}

#[test]
fn a_limit_of_zero_binds_a_record_that_is_not_gated() {
    let errors = |count: f64| {
        let figures = json!([{
            "name": "errors hover", "unit": "count", "samples": [count],
            "budget": {"limit": 0.0, "inclusive": true}
        }]);
        problems(&record("lsp", false, &figures))
    };
    let message = "p, errors hover: 1, and the limit is zero";
    assert_eq!(errors(1.0), [(Status::Fail, message.to_owned())]);
    assert!(errors(0.0).is_empty());
}

#[test]
fn a_figure_that_should_be_there_fails_the_run() {
    let missing = "p, p95 hover: the budgeted figure is missing";
    for gated in [true, false] {
        assert_eq!(
            problems(&record("lsp-gate", gated, &latency(&[]))),
            [(Status::Fail, missing.to_owned())]
        );
    }
    // A figure without a budget may be absent: nothing promises it.
    let watched = json!([{"name": "peak_rss", "unit": "bytes", "samples": []}]);
    assert!(problems(&record("check", false, &watched)).is_empty());
    let mut empty = record("lsp-gate", true, &latency(&[]));
    empty["projects"] = json!([]);
    let nothing = "a-lsp-gate measured nothing";
    assert_eq!(problems(&empty), [(Status::Fail, nothing.to_owned())]);
    let mut invalid = record("references", true, &json!([]));
    invalid["projects"][0]["invalid_reason"] = "no answer".into();
    let reason = "p wasn't measured: no answer";
    assert_eq!(problems(&invalid), [(Status::Fail, reason.to_owned())]);
}

#[test]
fn little_headroom_is_a_warning() {
    assert_eq!(
        problems(&record("lsp-gate", true, &latency(&[0.041]))),
        [(
            Status::Warn,
            "p, p95 hover: 41.00 ms leaves 18.0 % of the budget of 50.00 ms".to_owned()
        )]
    );
    assert!(problems(&record("lsp-gate", true, &latency(&[0.04]))).is_empty());
}

#[test]
fn the_summary_shows_which_limits_are_exclusive() {
    let mut figures = latency(&[0.010]);
    let mut inclusive = figures[0].clone();
    inclusive["name"] = "p95 definition".into();
    inclusive["budget"]["inclusive"] = true.into();
    figures.as_array_mut().unwrap().push(inclusive);
    let artifacts = Artifacts::new().with("lsp-a", "a.json", &record("lsp-gate", true, &figures));
    let summary = artifacts.report(Pipeline::Ci, &json!({})).summary;
    assert!(
        summary.contains("| p95 hover | 10.00 ms | &lt; 50.00 ms |"),
        "{summary}"
    );
    assert!(
        summary.contains("| p95 definition | 10.00 ms | 50.00 ms |"),
        "{summary}"
    );
}

#[test]
fn an_artifact_that_a_run_needs_must_be_there() {
    let report = |result: &str| {
        let jobs = json!({"binaries": result});
        listed(&Artifacts::new().report(Pipeline::Ci, &jobs).report)
    };
    assert!(report("skipped").is_empty());
    let message = "debug-binaries is missing, and the result of its job binaries is success";
    assert_eq!(report("success"), [(Status::Warn, message.to_owned())]);
}

#[test]
fn a_file_that_does_not_parse_is_an_error() {
    let artifacts = Artifacts::new()
        .with_text("lsp-a", "a.json", "{")
        .with_text("lsp-a", "b.json", "[]")
        .with(
            "lsp-a",
            "c.json",
            &record("lsp-gate", true, &latency(&[0.01])),
        )
        .with_text("memory-a", "a.txt", "no record")
        .with_text("debug-binaries", "vlie", "client");
    let written = artifacts.report(Pipeline::Ci, &json!({"binaries": "success"}));
    let report = &written.report;
    let findings = listed(report);
    assert_eq!(findings.len(), 4, "{findings:?}");
    for (index, start) in [
        "the artifact debug-binaries is malformed: it lacks `vlied`",
        "the artifact lsp-a is malformed: parsing a.json",
        "the artifact lsp-a is malformed: parsing b.json",
        "the artifact memory-a is malformed: it holds no JSON file",
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(findings[index].0, Status::Fail);
        assert!(findings[index].1.starts_with(start), "{findings:?}");
    }
    assert_eq!(
        report["performance"]["figures"].as_array().unwrap().len(),
        1
    );
}

#[test]
fn a_corpus_project_that_got_worse_fails_the_run() {
    let run = json!({"projects": [
        corpus_project("crash", &json!({"crashed": true, "regressed": true})),
        corpus_project("worse", &json!({"regressed": true, "added": 1})),
        corpus_project("new", &json!({"has_baseline": false, "counted": 1, "added": 1})),
        corpus_project("twice", &json!({"determinism": true, "crashed": true})),
    ]});
    let artifacts = Artifacts::new().with("corpus-report-java", "report.json", &run);
    let written = artifacts.report(Pipeline::Ci, &json!({"binaries": "skipped"}));
    let report = &written.report;
    assert_eq!(
        listed(report),
        [
            "java projects that crashed: crash",
            "java projects that reported errors that the baseline lacks: worse",
            "java projects that reported errors and have no baseline: new",
        ]
        .map(|message| (Status::Fail, message.to_owned()))
    );
}

#[test]
fn a_name_from_the_data_stays_in_its_cell() {
    let mut hostile = record("lsp-gate", true, &latency(&[0.06]));
    hostile["projects"][0]["name"] = "a|b\n# c <img>".into();
    let artifacts = Artifacts::new().with("lsp-a", "a.json", &hostile);
    let jobs = json!({"binaries": "skipped", "x|y\nz": "success"});
    let summary = artifacts.report(Pipeline::Ci, &jobs).summary;
    assert!(summary.contains("| x\\|y z | success |"), "{summary}");
    assert!(
        summary.contains("| a\\|b # c &lt;img> | p95 hover |"),
        "{summary}"
    );
    assert!(summary.contains("- **lsp-budgets**: a\\|b # c &lt;img>, p95 hover"));
    assert!(!summary.contains("\n# c"));
}

/// A coverage job must report its figures or warn of unavailable coverage.
#[test]
fn the_coverage_report_is_required_and_read() {
    let passed = json!({"coverage": "success"});
    let of_coverage = |report: &Value| {
        report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["section"] == "coverage")
            .count()
    };
    for pipeline in [Pipeline::Ci, Pipeline::Nightly, Pipeline::Prepare] {
        let written = Artifacts::new().report(pipeline, &passed);
        let report = &written.report;
        assert_eq!(of_coverage(report), 1, "{pipeline:?}: missing");
        assert!(
            report["findings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|finding| {
                    finding["section"] == "coverage" && finding["severity"] == "warn"
                })
        );
        for (file, text) in [("brief.md", ""), ("report.json", "{}")] {
            let artifacts = Artifacts::new().with_text("coverage-report", file, text);
            let written = artifacts.report(pipeline, &passed);
            let report = &written.report;
            assert_eq!(of_coverage(report), 1, "{pipeline:?}: {file}");
        }
        let brief = "## Test coverage\n\nFigures.\n";
        let artifacts = Artifacts::new().with_text("coverage-report", "brief.md", brief);
        let written = artifacts.report(pipeline, &passed);
        let report = &written.report;
        assert_eq!(of_coverage(report), 0, "{pipeline:?}");
        assert!(written.summary.ends_with(brief), "{pipeline:?}");
        let incomplete = "## Test coverage\n\nCoverage unavailable.\n\nJobs without figures\n\n- Parser contracts\n";
        let artifacts = Artifacts::new().with_text("coverage-report", "brief.md", incomplete);
        let written = artifacts.report(pipeline, &passed);
        assert_eq!(of_coverage(&written.report), 1, "{pipeline:?}");
        assert!(written.summary.ends_with(incomplete), "{pipeline:?}");
    }
    let skipped = json!({"coverage": "skipped"});
    let written = Artifacts::new().report(Pipeline::Ci, &skipped);
    let report = &written.report;
    assert_eq!(of_coverage(report), 0);
}

mod comparison;
mod sections;

#[test]
fn older_corpus_records_default_to_a_present_baseline() {
    let mut old = corpus_project("legacy", &json!({"added": 1, "counted": 1}));
    old.as_object_mut().unwrap().remove("has_baseline");
    let ignored = corpus_project(
        "determinism",
        &json!({"determinism": true, "added": 2, "counted": 2}),
    );
    let run = json!({"projects": [old, ignored]});
    let report = Artifacts::new()
        .with("corpus-report-java", "report.json", &run)
        .report(Pipeline::Ci, &json!({"binaries": "skipped"}))
        .report;
    let corpus = &report["sections"]["corpus"][0];
    assert_eq!(corpus["projects"], 1);
    assert_eq!(corpus["regressed"], json!(["legacy"]));
    assert_eq!(corpus["without_baseline"], json!([]));
    assert_eq!(listed(&report).len(), 1);
}
