// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::Command;

use clap::{Parser, Subcommand};
use serde_json::{Value, json};
use vlie_xtask_core::report::{self, CiReportArgs, NightlyReportArgs, ReleaseReportArgs};

#[derive(Clone, Copy, Debug)]
enum Pipeline {
    Ci,
    Nightly,
    Prepare,
    Release,
}

#[derive(Parser)]
struct ReportCall {
    #[command(subcommand)]
    pipeline: ReportCommand,
}

#[derive(Subcommand)]
enum ReportCommand {
    Ci(CiReportArgs),
    Nightly(NightlyReportArgs),
    Release(ReleaseReportArgs),
}

const CHILD: &str = "VLIE_REPORT_API_CHILD";
const RESULT: &str = "VLIE_REPORT_RESULT=";

fn child_report() -> bool {
    let Some(arguments) = std::env::var_os(CHILD) else {
        return false;
    };
    let arguments: Vec<String> = serde_json::from_str(&arguments.to_string_lossy()).unwrap();
    let args = ReportCall::parse_from(arguments);
    let result = match args.pipeline {
        ReportCommand::Ci(args) => report::ci(&args),
        ReportCommand::Nightly(args) => report::nightly(&args),
        ReportCommand::Release(args) => report::release(&args),
    };
    writeln!(
        std::io::stdout(),
        "{RESULT}{}",
        json!(result.err().map(|error| error.to_string()))
    )
    .unwrap();
    true
}

struct Artifacts(tempfile::TempDir);
impl Artifacts {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }
    fn with(self, artifact: &str, file: &str, content: &Value) -> Self {
        self.with_text(artifact, file, &content.to_string())
    }
    fn with_text(self, artifact: &str, file: &str, content: &str) -> Self {
        let folder = self.0.path().join(artifact);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(file), content).unwrap();
        self
    }
    fn report(&self, pipeline: Pipeline, jobs: &Value) -> Written {
        self.write(pipeline, &needs(jobs)).1
    }
    fn write(&self, pipeline: Pipeline, needs: &str) -> (Option<String>, Written) {
        report_at(pipeline, self.0.path(), needs)
    }
}

struct Written {
    report: Value,
    summary: String,
    snapshot: Value,
}

fn report_at(pipeline: Pipeline, artifacts: &Path, needs: &str) -> (Option<String>, Written) {
    report_with_previous(pipeline, artifacts, needs, None)
}

fn report_with_previous(
    pipeline: Pipeline,
    artifacts: &Path,
    needs: &str,
    previous: Option<&Path>,
) -> (Option<String>, Written) {
    report_with_run(
        pipeline,
        artifacts,
        needs,
        previous,
        &[("--run-id", "7"), ("--event", "")],
    )
}

fn report_with_run(
    pipeline: Pipeline,
    artifacts: &Path,
    needs: &str,
    previous: Option<&Path>,
    run: &[(&str, &str)],
) -> (Option<String>, Written) {
    let out = tempfile::tempdir().unwrap();
    let mut args = vec!["report".to_owned()];
    match pipeline {
        Pipeline::Ci => args.push("ci".to_owned()),
        Pipeline::Nightly => args.push("nightly".to_owned()),
        Pipeline::Prepare | Pipeline::Release => {
            args.push("release".to_owned());
            args.push("--stage".to_owned());
            args.push(
                if matches!(pipeline, Pipeline::Prepare) {
                    "prepare"
                } else {
                    "release"
                }
                .to_owned(),
            );
        }
    }
    for (flag, value) in [
        ("--artifacts", artifacts.to_str().unwrap()),
        ("--out", out.path().to_str().unwrap()),
        ("--needs", needs),
        ("--repository", "o/r"),
        ("--server-url", "https://github.com"),
    ] {
        args.extend([flag.to_owned(), value.to_owned()]);
    }
    for (flag, value) in run {
        args.extend([(*flag).to_owned(), (*value).to_owned()]);
    }
    if let Some(previous) = previous {
        args.extend([
            "--previous".to_owned(),
            previous.to_str().unwrap().to_owned(),
        ]);
    }
    // Isolate both the working environment and GitHub's output files.
    let thread = std::thread::current();
    let name = thread.name().expect("named test thread");
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env(CHILD, serde_json::to_string(&args).unwrap())
        .env_remove("GITHUB_SHA")
        .env_remove("GITHUB_OUTPUT")
        .env_remove("GITHUB_STEP_SUMMARY")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let error = stdout
        .lines()
        .find_map(|line| line.strip_prefix(RESULT))
        .expect("the report command ran");
    let error = serde_json::from_str(error).unwrap();
    let read = |file: &str| fs::read_to_string(out.path().join(file)).unwrap();
    let written = Written {
        report: serde_json::from_str(&read("report.json")).unwrap(),
        summary: read("summary.md"),
        snapshot: serde_json::from_str(&read("perf-snapshot.json")).unwrap(),
    };
    (error, written)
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
    if child_report() {
        return;
    }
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
    if child_report() {
        return;
    }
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
    assert_eq!(
        report["run"]["url"],
        "https://github.com/o/r/actions/runs/7"
    );
    assert_eq!(report["run"]["event"], Value::Null);
    let head = "# CI report\n\n**Failed**: failures: 1";
    assert!(written.summary.starts_with(head));
    assert_eq!(written.snapshot["records"].as_array().unwrap().len(), 1);
}

/// Neither the jobs nor the artifacts have to be readable for a report.
#[test]
fn a_run_that_can_not_be_read_has_a_report_that_says_so() {
    if child_report() {
        return;
    }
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

    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("artifacts");
    fs::write(&file, "").unwrap();
    let (_, written) = report_at(Pipeline::Ci, &file, "{}");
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
    if child_report() {
        return;
    }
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
    if child_report() {
        return;
    }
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
    if child_report() {
        return;
    }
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
    if child_report() {
        return;
    }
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
    if child_report() {
        return;
    }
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
    if child_report() {
        return;
    }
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
    if child_report() {
        return;
    }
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
    if child_report() {
        return;
    }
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
    if child_report() {
        return;
    }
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
    if child_report() {
        return;
    }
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
    if child_report() {
        return;
    }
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
    if child_report() {
        return;
    }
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
    if child_report() {
        return;
    }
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
    if child_report() {
        return;
    }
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

/// Compare against exactly the snapshot written by the preceding public run.
fn drift(old: &Value, new: &Value) -> (Written, Vec<(Status, String)>) {
    let jobs = needs(&json!({"binaries": "skipped"}));
    let base = Artifacts::new().with("lsp-a", "a.json", old);
    let snapshot = base.write(Pipeline::Ci, &jobs).1.snapshot;
    let previous = base.0.path().join("previous.json");
    fs::write(&previous, serde_json::to_string(&snapshot).unwrap()).unwrap();
    let artifacts = Artifacts::new().with("lsp-a", "a.json", new);
    let written = report_with_previous(Pipeline::Ci, artifacts.0.path(), &jobs, Some(&previous)).1;
    let findings = listed(&written.report);
    (written, findings)
}

/// `REQ-3918`: a rise is a regression when it exceeds the larger spread and
/// 5 %.
#[test]
fn a_regression_exceeds_the_noise_of_both_runs() {
    if child_report() {
        return;
    }
    let regression = |old: &[f64], new: &[f64]| {
        let (old, new) = (latency(old), latency(new));
        let (written, _) = drift(
            &record("lsp-gate", true, &old),
            &record("lsp-gate", true, &new),
        );
        written.report["performance"]["figures"][0]["change"]["regression"]
            .as_bool()
            .unwrap()
    };
    assert!(!regression(&[0.0100], &[0.0104]));
    assert!(regression(&[0.0100], &[0.0106]));
    assert!(!regression(&[0.0100, 0.0120], &[0.0118]));
    assert!(!regression(&[0.0100], &[0.0118, 0.0142]));
    assert!(regression(&[0.0100, 0.0120], &[0.0122]));
    assert!(!regression(&[0.0100], &[0.0050]));
}

/// `REQ-3919`: more than 10 % past the noise is reported, and never fails the
/// run by itself.
#[test]
fn a_drift_of_more_than_a_tenth_is_a_warning() {
    if child_report() {
        return;
    }
    let old = record("lsp-gate", true, &latency(&[0.010]));
    let new = |value| record("lsp-gate", true, &latency(&[value]));
    let (written, findings) = drift(&old, &new(0.0108));
    assert!(findings.is_empty());
    assert!(written.summary.contains("+8.0 % from 10.00 ms, regression"));

    let (written, findings) = drift(&old, &new(0.012));
    let message = "p, p95 hover: rose by 20.0 %, from 10.00 ms to 12.00 ms, with a noise of 5.0 %";
    assert_eq!(findings, [(Status::Warn, message.to_owned())]);
    assert_eq!(written.report["status"], "warn");
}

/// `REQ-3919`: the whole check and its peak memory have no budget, and their
/// changes are watched.
#[test]
fn a_whole_check_is_watched_without_a_budget() {
    if child_report() {
        return;
    }
    let check = |total: f64, rss: f64| {
        let figures = json!([
            {"name": "total", "unit": "seconds", "samples": [total]},
            {"name": "peak_rss", "unit": "bytes", "samples": [rss]},
            {"name": "file_analysis", "unit": "seconds", "samples": [total]}
        ]);
        record("check", false, &figures)
    };
    let (written, findings) = drift(&check(1.0, 1e8), &check(1.2, 1.2e8));
    assert_eq!(
        written.report["performance"]["figures"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(findings.len(), 2);
    assert!(
        findings
            .iter()
            .all(|(severity, _)| *severity == Status::Warn)
    );
}

#[test]
fn another_processor_of_a_runner_class_compares_with_a_note() {
    if child_report() {
        return;
    }
    let old = record("lsp-gate", true, &latency(&[0.010]));
    let mut new = record("lsp-gate", true, &latency(&[0.012]));
    new["conditions"]["cpu_model"] = "Xeon".into();
    let (written, findings) = drift(&old, &new);
    let change = "the CPU model changed from EPYC to Xeon";
    assert_eq!(
        written.report["performance"]["notes"],
        json!([format!("p (a-lsp-gate): {change}")])
    );
    assert!(findings[0].1.ends_with(change), "{findings:?}");
}

#[test]
fn other_conditions_do_not_compare() {
    if child_report() {
        return;
    }
    let old = record("lsp-gate", true, &latency(&[0.010]));
    for (condition, name) in [
        ("runner_class", "runner class"),
        ("machine", "machine"),
        ("profile", "build profile"),
        ("jobs", "worker count"),
        ("cache", "stub cache"),
    ] {
        let mut new = record("lsp-gate", true, &latency(&[0.030]));
        new["conditions"][condition] = "x".into();
        let (written, findings) = drift(&old, &new);
        assert!(findings.is_empty(), "{condition}: {findings:?}");
        assert!(written.report["performance"]["figures"][0]["change"].is_null());
        let note = written.report["performance"]["notes"][0].as_str().unwrap();
        assert!(
            note.contains(&format!("isn't compared: the {name} was ")),
            "{note}"
        );
    }
}

#[test]
fn a_figure_that_vanished_is_a_warning() {
    if child_report() {
        return;
    }
    let old = record("lsp-gate", true, &latency(&[0.010]));
    let mut renamed = latency(&[0.010]);
    renamed[0]["name"] = "p95 completion".into();
    let (_, findings) = drift(&old, &record("lsp-gate", true, &renamed));
    let message = "the previous snapshot has figures that this run lacks: p, p95 hover";
    assert_eq!(findings, [(Status::Warn, message.to_owned())]);
}

/// A run that failed in part publishes what it measured, and the next one
/// compares with that. Only the figures that this run lacks count against it.
#[test]
fn a_previous_snapshot_may_lack_figures_and_records() {
    if child_report() {
        return;
    }
    let hover = record("lsp-gate", true, &latency(&[0.010]));
    let mut both = hover.clone();
    let completion = json!({
        "name": "p95 completion", "unit": "seconds", "samples": [0.010],
        "budget": {"limit": 0.05, "inclusive": false}
    });
    both["projects"][0]["figures"]
        .as_array_mut()
        .unwrap()
        .push(completion);
    let (written, findings) = drift(&hover, &both);
    assert_eq!(findings, []);
    let changes = written.report["performance"]["figures"]
        .as_array()
        .unwrap()
        .iter();
    let changes: Vec<_> = changes.map(|figure| !figure["change"].is_null()).collect();
    assert_eq!(changes, [true, false]);

    // The measurement of the previous run failed, so its record is absent.
    let failed = record("lsp-gate", true, &latency(&[]));
    let (written, findings) = drift(&failed, &hover);
    assert_eq!(findings, []);
    assert!(!written.report["performance"]["previous"].is_null());
    let note = "p (a-lsp-gate) isn't compared: the previous snapshot lacks it";
    assert_eq!(written.report["performance"]["notes"], json!([note]));

    let (_, findings) = drift(&hover, &failed);
    let missing = "p, p95 hover: the budgeted figure is missing";
    assert_eq!(findings, [(Status::Fail, missing.to_owned())]);
    let other = record("check", false, &json!([]));
    assert_eq!(drift(&hover, &other).1, []);
}

#[test]
fn a_previous_snapshot_may_be_absent_and_not_malformed() {
    if child_report() {
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    let previous = directory.path().join("perf-snapshot.json");
    let findings = || {
        let artifacts = Artifacts::new();
        let jobs = json!({"binaries": "skipped"});
        listed(
            &report_with_previous(
                Pipeline::Ci,
                artifacts.0.path(),
                &needs(&jobs),
                Some(&previous),
            )
            .1
            .report,
        )
    };
    assert!(findings().is_empty());
    for (text, severity) in [
        ("{", Status::Fail),
        (r#"{"schema_version": 1}"#, Status::Fail),
        (r#"{"schema_version": 2}"#, Status::Warn),
    ] {
        fs::write(&previous, text).unwrap();
        assert_eq!(findings()[0].0, severity, "{text}");
    }
}

fn first_use(changes: &Value) -> Value {
    let mut trials = Vec::new();
    for project in ["maven", "gradle", "android"] {
        for cache in ["cold", "cached"] {
            let mut trial = json!({
                "project": project, "cache": cache, "version": "0.0.6", "load": [0.5],
                "install_s": 0.5, "first_syntax_s": 1.0, "sync_end_s": 9.0,
                "first_correct_semantic_s": 10.0
            });
            if (project, cache) == ("maven", "cached") {
                let fields = changes.as_object().unwrap().clone();
                trial.as_object_mut().unwrap().extend(fields);
            }
            trials.push(trial);
        }
    }
    trials.into()
}

fn everything() -> Artifacts {
    let memory = json!([{
        "name": "batch peak RSS", "unit": "bytes", "samples": [2_000_000_000.0],
        "budget": {"limit": 4_000_000_000.0, "inclusive": false}
    }]);
    let check = json!([
        {"name": "total", "unit": "seconds", "samples": [2.0, 2.5]},
        {"name": "files", "unit": "count", "samples": [31.0]}
    ]);
    let interrupted = json!([{
        "name": "interrupted requests", "unit": "count", "samples": [0.0],
        "budget": {"limit": 0.0, "inclusive": true}
    }]);
    let kotlin = json!({
        "versions": {"kotlinc": "2.4.0"}, "failed_runs": [], "invalid_comparisons": ["c"],
        "summary": {"acceptance_agree": 7, "acceptance_false_positive": 1}, "files": []
    });
    let javac = json!({
        "javac": "javac 27", "examples": 3, "level_agree": 2, "level_false_positive": 0,
        "level_false_negative": 1, "warning_only_lines_with_vlie_error": 0, "failed_runs": [],
        "keys": {"a": {"verdicts": {"match": 2}}, "b": {"verdicts": {"match": 1, "missed": 1}}}
    });
    let sccache = json!({
        "stats": {
            "compile_requests": 12,
            "cache_hits": {"counts": {"Rust": 8, "C/C++": 1}, "adv_counts": {}},
            "cache_misses": {"counts": {"Rust": 3}, "adv_counts": {}}
        },
        "cache_size": 1_500_000_000_u64
    });
    Artifacts::new()
        .with_text("debug-binaries", "vlie", "client")
        .with_text("debug-binaries", "vlied", "the engine")
        .with(
            "lsp-a",
            "a.json",
            &record("lsp-gate", true, &latency(&[0.01])),
        )
        .with(
            "lsp-references",
            "a.json",
            &record("references", true, &interrupted),
        )
        .with("kotlin-probes-a", "a.json", &record("check", false, &check))
        .with("memory-a", "a.json", &record("memory", true, &memory))
        .with(
            "corpus-report-java",
            "report.json",
            &json!({"projects": [
                corpus_project("a", &json!({})),
                corpus_project("b", &json!({"sync": "unsynced"})),
            ]}),
        )
        .with("oracle-kotlin-1-of-1", "report-kotlin-1-of-1.json", &kotlin)
        .with("oracle-javac-1-of-1", "report-javac-1-of-1.json", &javac)
        .with(
            "first-use-timings",
            "first-use.json",
            &first_use(&json!({})),
        )
        .with(
            "pgo-compare",
            "linux-x64-glibc.json",
            &json!({
                "platform": "linux-x64-glibc", "passes": ["PGO"], "runs": 5,
                "baseline_ms": 2000, "optimized_ms": 1500
            }),
        )
        .with(
            "0.0.6+20261231.gce47cc7b5412",
            "build-info.json",
            &json!({
                "version": "0.0.6", "build_id": "0.0.6+20261231.gce47cc7b5412",
                "commit": "ce47cc7b5412",
                "signing": {"darwin-arm64": "signed and notarized", "linux-x64-glibc": "unsigned"}
            }),
        )
        .with_text(
            "verification-darwin-arm64",
            "darwin-arm64.txt",
            "accepted\n",
        )
        .with("cache-use-debug", "cache-use.json", &sccache)
}

fn everything_report(previous: Option<&Path>) -> Written {
    let artifacts = everything();
    report_with_run(
        Pipeline::Ci,
        artifacts.0.path(),
        &needs(&json!({"binaries": "success", "guide": "skipped"})),
        previous,
        &[
            ("--run-id", "42"),
            ("--commit", "ce47cc7b5412"),
            ("--event", "schedule"),
        ],
    )
    .1
}

/// The public command stamps its report with the current UTC time.
fn report_time(report: &Value) -> &str {
    let time = report["run"]["time"].as_str().unwrap();
    let parsed = time.parse::<jiff::Timestamp>().unwrap();
    assert_eq!(parsed.strftime("%Y-%m-%dT%H:%M:%SZ").to_string(), time);
    time
}

/// `REQ-3920`: the figures keep the conditions they were measured under.
#[test]
fn the_report_has_the_documented_shape() {
    if child_report() {
        return;
    }
    let report = everything_report(None).report;
    let mut expected: Value =
        serde_json::from_str(include_str!("../fixtures/report/report.json")).unwrap();
    expected["run"]["time"] = report_time(&report).into();
    assert_eq!(report, expected, "{report:#}");
}

#[test]
fn cache_statistics_name_missing_compiling_subjects_without_failing() {
    if child_report() {
        return;
    }
    let artifacts = Artifacts::new()
        .with("coverage-plan", "plan.json", &json!({"jobs": [
            {"name": "Parser contracts"}, {"name": "Compiler oracle"}, {"name": "Gold layers / Java"}
        ]}))
        .with("cache-use-coverage-part-0", "cache-use.json", &json!({
            "name": "Parser contracts", "stats": {"cache_hits": {"counts": {"Rust": 36}},
            "cache_misses": {"counts": {"Rust": 5}}}, "cache_size": 4000
        }))
        .with("cache-use-coverage-part-1", "cache-use.json", &json!({
            "name": "Compiler oracle", "stats": null
        }));
    let jobs = json!({"binaries": {"result": "success", "outputs": {"debug-compiled": "true"}}});
    let (error, written) = artifacts.write(Pipeline::Ci, &jobs.to_string());
    assert!(error.is_none(), "{error:?}");
    let rows = written.report["cache"]["compiler"].as_array().unwrap();
    let row = |name| rows.iter().find(|row| row["name"] == name).unwrap();
    assert_eq!(row("Parser contracts")["hits"], 36);
    assert_eq!(row("Parser contracts")["misses"], 5);
    for name in ["Debug build", "Compiler oracle", "Gold layers / Java"] {
        assert!(row(name)["hits"].is_null());
        assert!(row(name)["misses"].is_null());
        assert!(
            written
                .summary
                .contains(&format!("| {name} | Unavailable |"))
        );
    }
}

#[test]
fn the_summary_shows_every_section() {
    if child_report() {
        return;
    }
    let written = everything_report(None);
    let expected = include_str!("../fixtures/report/summary.txt")
        .replace("2026-12-31T01:00:00Z", report_time(&written.report));
    assert_eq!(written.summary, expected, "{}", written.summary);
}

#[test]
fn the_snapshot_reads_back_as_it_was_written() {
    if child_report() {
        return;
    }
    let written = everything_report(None);
    let snapshot = written.snapshot;
    let directory = tempfile::tempdir().unwrap();
    let previous = directory.path().join("snapshot.json");
    fs::write(&previous, serde_json::to_string(&snapshot).unwrap()).unwrap();
    let next = everything_report(Some(&previous));
    assert_eq!(next.report["performance"]["previous"], snapshot["run"]);
    assert!(listed(&next.report).is_empty());
    let mut next_snapshot = next.snapshot;
    next_snapshot["run"]["time"] = snapshot["run"]["time"].clone();
    assert_eq!(next_snapshot, snapshot);
    let figures = ["maven", "gradle", "android"].map(|project| {
        json!({
            "input": format!("{project} (cached)"), "name": "first correct diagnostic",
            "unit": "seconds", "value": 10.0, "spread": 0.0, "limit": 60.0
        })
    });
    assert_eq!(
        snapshot["records"][0],
        json!({
            "kind": "first-use", "label": "first-use",
            "conditions": { "revision": null, "profile": null, "machine": null, "runner_class": null,
                            "cpu_model": null, "jobs": null, "cache": null, "load": null },
            "figures": figures
        })
    );
    assert_eq!(snapshot["schema_version"], 1);
    assert_eq!(snapshot["pipeline"], "ci");
}

#[test]
fn the_summary_names_a_previous_run_without_an_id() {
    if child_report() {
        return;
    }
    let jobs = needs(&json!({"binaries": "skipped"}));
    let artifacts = Artifacts::new().with(
        "lsp-a",
        "a.json",
        &record("lsp-gate", true, &latency(&[0.010])),
    );
    let mut snapshot = artifacts.write(Pipeline::Ci, &jobs).1.snapshot;
    let directory = tempfile::tempdir().unwrap();
    let previous = directory.path().join("previous.json");
    snapshot["run"] = json!({"commit": "ce47cc7b5412", "id": "42", "url": "https://github.com/o/r/actions/runs/42", "event": "schedule", "time": "2026-12-31T01:00:00Z"});
    fs::write(&previous, serde_json::to_string(&snapshot).unwrap()).unwrap();
    let written = report_with_previous(Pipeline::Ci, artifacts.0.path(), &jobs, Some(&previous)).1;
    let run = "Compared with [run 42](https://github.com/o/r/actions/runs/42) of commit ce47cc7b5412, 2026-12-31T01:00:00Z.";
    assert!(written.summary.contains(run));
    snapshot["run"] = json!({"time": "2026-12-31T01:00:00Z"});
    fs::write(&previous, serde_json::to_string(&snapshot).unwrap()).unwrap();
    let written = report_with_previous(Pipeline::Ci, artifacts.0.path(), &jobs, Some(&previous)).1;
    let unknown = "Compared with an unknown run of an unknown commit, 2026-12-31T01:00:00Z.";
    assert!(written.summary.contains(unknown), "{}", written.summary);
}

#[test]
fn a_night_with_nothing_to_check_passes() {
    if child_report() {
        return;
    }
    let mut jobs = skipped_night(Some("false"));
    let written = Artifacts::new().report(Pipeline::Nightly, &jobs);
    let report = &written.report;
    assert_eq!(listed(report), []);
    assert_eq!(report["idle"], true);
    assert_eq!(written.snapshot["records"], json!([]));
    assert_eq!(report["performance"]["figures"], json!([]));
    let summary = written.summary;
    assert!(
        summary.contains("This night had nothing to check"),
        "{summary}"
    );
    let mut artifacts = report["artifacts"].as_array().unwrap().iter();
    assert!(artifacts.all(|artifact| artifact["status"] == "skipped"));

    jobs["policies"] = "failure".into();
    let written = Artifacts::new().report(Pipeline::Nightly, &jobs);
    let report = &written.report;
    let policies = "policies ended with failure";
    assert_eq!(listed(report), [(Status::Fail, policies.to_owned())]);
}

/// A part whose own needs failed is skipped too, so its figures are missing.
#[test]
fn a_night_with_something_to_check_needs_every_result() {
    if child_report() {
        return;
    }
    for gate in [Some("true"), Some(""), None] {
        let jobs = skipped_night(gate);
        let written = Artifacts::new().report(Pipeline::Nightly, &jobs);
        let report = &written.report;
        assert_eq!(report["idle"], false);
        let failures: Vec<_> = report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|finding| finding["severity"] == "fail")
            .map(|finding| {
                finding["message"]
                    .as_str()
                    .unwrap()
                    .split(' ')
                    .next()
                    .unwrap()
            })
            .collect();
        assert_eq!(
            failures,
            [
                "corpus-report-java",
                "corpus-report-kotlin",
                "corpus-report-mixed",
                "lsp-ubuntu-24.04-hikaricp",
                "lsp-ubuntu-24.04-kittinunf-result",
                "lsp-ubuntu-24.04-keystroke",
                "lsp-ubuntu-24.04-references",
                "kotlin-probes-ubuntu-24.04-hamkrest",
                "kotlin-probes-ubuntu-24.04-ktlint",
                "kotlin-probes-ubuntu-24.04-retrofit",
                "memory-budgets",
                "first-use-checks",
                "oracle-javac",
                "oracle-kotlin",
                "oracle-mixed",
            ],
            "{gate:?}"
        );
    }
}

#[test]
fn an_artifact_must_hold_every_record_of_its_job() {
    if child_report() {
        return;
    }
    let probe = "kotlin-probes-ubuntu-24.04-ktlint";
    let artifacts = Artifacts::new().with(probe, "a.json", &record("check", false, &json!([])));
    let written = artifacts.report(Pipeline::Nightly, &json!({}));
    let report = &written.report;
    let message = format!("{probe} holds no record of `edit`");
    assert!(listed(report).contains(&(Status::Fail, message)));
}

#[test]
fn a_missing_shard_of_the_oracle_is_reported() {
    if child_report() {
        return;
    }
    let name = "oracle-kotlin-2-of-3";
    let artifacts = Artifacts::new().with(name, "report-kotlin-2-of-3.json", &json!({}));
    let written = artifacts.report(Pipeline::Nightly, &json!({"oracle": "success"}));
    let report = &written.report;
    let oracle = report["artifacts"].as_array().unwrap().iter();
    let oracle: Vec<_> = oracle
        .filter(|artifact| artifact["section"] == "oracle")
        .map(|artifact| {
            (
                artifact["name"].as_str().unwrap(),
                artifact["status"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        oracle,
        [
            (name, "malformed"),
            ("oracle-javac", "missing"),
            ("oracle-kotlin-1-of-3", "missing"),
            ("oracle-kotlin-3-of-3", "missing"),
            ("oracle-mixed", "missing"),
        ]
    );
    let shard = "oracle-kotlin-1-of-3 is missing, and the result of its job oracle is success";
    assert!(listed(report).contains(&(Status::Fail, shard.to_owned())));
}

/// A measurement that ended early keeps what it has: the snapshot lacks the
/// rest, and the report fails for it.
#[test]
fn a_snapshot_lacks_the_figures_of_a_failed_measurement() {
    if child_report() {
        return;
    }
    let budget = json!({"limit": 4e9, "inclusive": false});
    let figures = json!([
        {"name": "server RSS ready", "unit": "bytes", "samples": [2e9], "budget": budget},
        {"name": "batch peak RSS", "unit": "bytes", "samples": [], "budget": budget}
    ]);
    let artifacts = Artifacts::new().with(
        "memory-budgets",
        "a.json",
        &record("memory", true, &figures),
    );
    let mut jobs = skipped_night(Some("true"));
    jobs["memory"] = "failure".into();
    let written = artifacts.report(Pipeline::Nightly, &jobs);
    let report = &written.report;
    let missing = "p, batch peak RSS: the budgeted figure is missing";
    assert!(listed(report).contains(&(Status::Fail, missing.to_owned())));
    let figures = written.snapshot["records"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|record| record["figures"].as_array().unwrap());
    let names: Vec<_> = figures
        .map(|figure| figure["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["server RSS ready"]);
}

#[test]
fn a_missing_artifact_names_the_job_that_makes_it() {
    if child_report() {
        return;
    }
    let mut jobs = skipped_night(Some("true"));
    jobs["memory"] = "failure".into();
    jobs["platforms"] = "success".into();
    let findings = listed(&Artifacts::new().report(Pipeline::Nightly, &jobs).report);
    let memory = "memory-budgets is missing, and the result of its job memory is failure";
    assert!(
        findings.contains(&(Status::Fail, memory.to_owned())),
        "{findings:?}"
    );
    for platform in ["linux-arm64-glibc", "darwin-x64", "win32-arm64"] {
        let message = format!(
            "release-binaries-{platform} is missing, and the result of its job platforms is success"
        );
        assert!(findings.contains(&(Status::Warn, message)), "{findings:?}");
    }
}

#[test]
fn first_use_checks_report_only_functional_findings() {
    if child_report() {
        return;
    }
    let events = json!({"checks_only": true, "installed": true, "trusted": true,
        "sync_accept_event": 1, "sync_start_event": 2, "first_syntax_event": 3,
        "sync_end_event": 4, "first_correct_semantic_event": 5,
        "first_correct_semantic_s": 900.0});
    let report = |trials: &Value| {
        let artifacts = Artifacts::new().with("first-use-checks", "first-use.json", trials);
        artifacts
            .report(Pipeline::Ci, &json!({"binaries": "skipped"}))
            .report
    };
    let mut trials = first_use(&json!({}));
    for trial in trials.as_array_mut().unwrap() {
        trial
            .as_object_mut()
            .unwrap()
            .extend(events.as_object().unwrap().clone());
    }
    assert!(listed(&report(&trials)).is_empty());
    trials[1]["first_correct_semantic_event"] = json!(2);
    assert_eq!(
        listed(&report(&trials)),
        [(
            Status::Fail,
            "the cached first use of maven has missing or out-of-order first-use events".to_owned()
        )]
    );
}

/// `REQ-2043`: the first correct diagnostic takes at most 60 seconds with
/// filled caches.
#[test]
fn a_slow_or_failed_first_use_fails_the_run() {
    if child_report() {
        return;
    }
    let findings = |trials: &Value| {
        let artifacts = Artifacts::new().with("first-use-timings", "first-use.json", trials);
        let jobs = json!({"binaries": "skipped"});
        listed(&artifacts.report(Pipeline::Ci, &jobs).report)
    };
    assert_eq!(
        findings(&first_use(&json!({"first_correct_semantic_s": 61.0}))),
        [(
            Status::Fail,
            "maven (cached), first correct diagnostic: 61.00 s misses the budget of 60.00 s"
                .to_owned()
        )]
    );
    // A trial that failed is one failure, whatever it measured before that.
    for measured in [json!(null), json!(61.0)] {
        let failed = json!({"error": "sync failed", "first_correct_semantic_s": measured});
        assert_eq!(
            findings(&first_use(&failed)),
            [(
                Status::Fail,
                "the cached first use of maven failed: sync failed".to_owned()
            )]
        );
    }
    let unmeasured = "maven (cached), first correct diagnostic: the budgeted figure is missing";
    assert_eq!(
        findings(&first_use(&json!({"first_correct_semantic_s": null}))),
        [(Status::Fail, unmeasured.to_owned())]
    );
    let mut trials = first_use(&json!({}));
    trials.as_array_mut().unwrap().truncate(5);
    assert_eq!(
        findings(&trials),
        [(
            Status::Fail,
            "the cached first use of android wasn't measured".to_owned()
        )]
    );
}

/// The trials don't name their machine, so nothing says that they aren't
/// compared, and a failed one isn't reported as absent on top.
#[test]
fn a_first_use_has_no_comparison() {
    if child_report() {
        return;
    }
    let with =
        |trials: &Value| Artifacts::new().with("first-use-timings", "first-use.json", trials);
    let jobs = json!({"binaries": "skipped"});
    let base = with(&first_use(&json!({})));
    let previous = base.0.path().join("previous.json");
    fs::write(
        &previous,
        serde_json::to_string(&base.report(Pipeline::Ci, &jobs).snapshot).unwrap(),
    )
    .unwrap();
    for changes in [
        json!({}),
        json!({"error": "sync failed", "first_correct_semantic_s": null}),
    ] {
        let artifacts = with(&first_use(&changes));
        let written = report_with_previous(
            Pipeline::Ci,
            artifacts.0.path(),
            &needs(&jobs),
            Some(&previous),
        )
        .1;
        let report = &written.report;
        assert_eq!(report["performance"]["notes"], json!([]));
        let failures = usize::from(changes.get("error").is_some());
        assert_eq!(
            report["findings"].as_array().unwrap().len(),
            failures,
            "{:?}",
            report["findings"]
        );
    }

    let mut failed = first_use(&json!({}));
    for trial in failed.as_array_mut().unwrap() {
        trial["error"] = "no network".into();
    }
    let written = with(&failed).report(Pipeline::Ci, &jobs);
    let report = &written.report;
    assert_eq!(
        report["findings"].as_array().unwrap().len(),
        6,
        "{:?}",
        report["findings"]
    );
    assert_eq!(written.snapshot["records"], json!([]));
}

#[test]
fn a_release_reports_its_attestations_and_unsigned_binaries() {
    if child_report() {
        return;
    }
    let info = json!({
        "version": "0.0.6", "build_id": "b", "commit": "c",
        "signing": {
            "darwin-x64": "unsigned", "linux-x64-musl": "unsigned", "win32-x64": "signed"
        }
    });
    let jobs = json!({
        "build": "skipped", "packaging": "success", "provenance": "success", "sbom": "failure",
        "verify": "skipped"
    });
    let artifacts = Artifacts::new().with("b", "build-info.json", &info);
    let written = artifacts.report(Pipeline::Release, &jobs);
    let report = &written.report;
    let unsigned = "the binaries for darwin-x64 are unsigned";
    assert_eq!(
        listed(report),
        [
            (Status::Fail, "sbom ended with failure".to_owned()),
            (Status::Warn, unsigned.to_owned()),
        ]
    );
    assert_eq!(
        report["sections"]["attestation"],
        json!({"provenance": "success", "sbom": "failure", "verification": "skipped"})
    );
    assert!(written.summary.contains("| SBOM | failure |"));

    let written = artifacts.report(Pipeline::Prepare, &jobs);

    let report = &written.report;
    assert_eq!(report["findings"].as_array().unwrap().len(), 1);
    assert!(report["sections"]["attestation"].is_null());

    let written = Artifacts::new().report(Pipeline::Prepare, &jobs);

    let report = &written.report;
    let missing = "build-info.json is missing, and the result of its job packaging is success";
    assert!(listed(report).contains(&(Status::Fail, missing.to_owned())));
}

#[test]
fn a_release_report_names_its_stage() {
    if child_report() {
        return;
    }
    #[derive(clap::Parser)]
    struct Cli {
        #[command(flatten)]
        args: ReleaseReportArgs,
    }

    let parse = |stage: &[&str]| {
        let arguments = ["x", "--artifacts", "a", "--needs", "{}", "--out", "o"];
        <Cli as clap::Parser>::try_parse_from(arguments.iter().chain(stage))
    };
    for (pipeline, stage) in [
        (Pipeline::Prepare, "prepare"),
        (Pipeline::Release, "release"),
    ] {
        assert!(parse(&["--stage", stage]).is_ok());
        let written = Artifacts::new().report(pipeline, &json!({}));
        assert_eq!(written.report["pipeline"], stage);
    }
    assert!(parse(&[]).is_err());
}
