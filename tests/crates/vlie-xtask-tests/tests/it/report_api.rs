// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::Command;

use clap::{Parser, Subcommand};
use serde_json::{Value, json};
use vlie_xtask_core::report::{self, CiReportArgs, NightlyReportArgs, ReleaseReportArgs};

#[derive(Clone, Copy)]
enum Pipeline { Ci, Nightly, Prepare, Release }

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
    let Some(arguments) = std::env::var_os(CHILD) else { return false; };
    let arguments: Vec<String> = serde_json::from_str(&arguments.to_string_lossy()).unwrap();
    let args = ReportCall::parse_from(arguments);
    let result = match args.pipeline {
        ReportCommand::Ci(args) => report::ci(&args),
        ReportCommand::Nightly(args) => report::nightly(&args),
        ReportCommand::Release(args) => report::release(&args),
    };
    writeln!(std::io::stdout(), "{RESULT}{}", json!(result.err().map(|error| error.to_string()))).unwrap();
    true
}

struct Artifacts(tempfile::TempDir);
impl Artifacts {
    fn new() -> Self { Self(tempfile::tempdir().unwrap()) }
    fn with(self, artifact: &str, file: &str, content: &Value) -> Self {
        let folder = self.0.path().join(artifact);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(file), content.to_string()).unwrap();
        self
    }
    fn write(&self, pipeline: Pipeline, needs: &str) -> (Option<String>, Written) {
        report_at(pipeline, self.0.path(), needs)
    }
}

struct Written { report: Value, summary: String, snapshot: Value }

fn report_at(pipeline: Pipeline, artifacts: &Path, needs: &str) -> (Option<String>, Written) {
    let out = tempfile::tempdir().unwrap();
    let mut args = vec!["report".to_owned()];
    match pipeline {
        Pipeline::Ci => args.push("ci".to_owned()),
        Pipeline::Nightly => args.push("nightly".to_owned()),
        Pipeline::Prepare | Pipeline::Release => {
            args.push("release".to_owned());
            args.push("--stage".to_owned());
            args.push(if matches!(pipeline, Pipeline::Prepare) { "prepare" } else { "release" }.to_owned());
        }
    }
    for (flag, value) in [
        ("--artifacts", artifacts.to_str().unwrap()), ("--out", out.path().to_str().unwrap()),
        ("--needs", needs), ("--run-id", "7"), ("--repository", "o/r"),
        ("--server-url", "https://github.com"), ("--event", ""),
    ] {
        args.extend([flag.to_owned(), value.to_owned()]);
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
        .output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let error = stdout.lines().find_map(|line| line.strip_prefix(RESULT)).expect("the report command ran");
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
    if child_report() { return; }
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
    if child_report() { return; }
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
    if child_report() { return; }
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
    assert!(findings[0]["message"].as_str().unwrap().starts_with("the artifacts can't be read: "), "{findings:?}");
}

/// A night is published whatever these parts found, so its report has to fail
/// for each of them, and to leave the snapshot that the package holds.
#[test]
fn a_failed_part_fails_the_report_and_leaves_the_snapshot() {
    if child_report() { return; }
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
            let kinds: Vec<_> = written.snapshot["records"].as_array().unwrap().iter()
                .map(|record| record["kind"].as_str().unwrap()).collect();
            assert_eq!(kinds, ["keystroke"]);
        }
    }
}
