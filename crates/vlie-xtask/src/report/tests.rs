// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use tempfile::TempDir;

use super::*;

mod nightly;
mod release;

const TIME: &str = "2026-12-31T01:00:00Z";

/// The artifacts of a run.
struct Artifacts(TempDir);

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

    fn report(&self, pipeline: Pipeline, jobs: &Value) -> (Report, Snapshot) {
        self.compare(pipeline, jobs, None)
    }

    fn compare(
        &self,
        pipeline: Pipeline,
        jobs: &Value,
        previous: Option<&Path>,
    ) -> (Report, Snapshot) {
        build(pipeline, a_run(), self.0.path(), &needs(jobs), previous)
    }

    /// The error of a whole run of the command, and the files it wrote.
    fn write(&self, pipeline: Pipeline, needs: &str) -> (Option<String>, Written) {
        let out = tempfile::tempdir().unwrap();
        let args = ReportArgs {
            artifacts: self.0.path().to_owned(),
            needs: needs.to_owned(),
            previous: None,
            out: out.path().join("a/report"),
            run: RunArgs {
                run_id: Some("7".to_owned()),
                repository: Some("o/r".to_owned()),
                server_url: Some("https://github.com".to_owned()),
                event: Some(String::new()),
                commit: None,
            },
        };
        let error = run(pipeline, &args).err().map(|error| error.to_string());
        let read = |name: &str| fs::read_to_string(args.out.join(name)).unwrap();
        let written = Written {
            report: serde_json::from_str(&read("report.json")).unwrap(),
            summary: read("summary.md"),
            snapshot: serde_json::from_str(&read("perf-snapshot.json")).unwrap(),
        };
        (error, written)
    }
}

/// The files of a report.
struct Written {
    report: Value,
    summary: String,
    snapshot: Snapshot,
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

fn a_run() -> Run {
    Run {
        commit: Some("ce47cc7b5412".to_owned()),
        id: Some("42".to_owned()),
        url: Some("https://github.com/o/r/actions/runs/42".to_owned()),
        event: Some("schedule".to_owned()),
        time: TIME.to_owned(),
    }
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

/// The severities and messages of a CI run with this record alone.
fn problems(record: &Value) -> Vec<(Status, String)> {
    let artifacts = Artifacts::new().with("lsp-a", "a.json", record);
    listed(
        &artifacts
            .report(Pipeline::Ci, &json!({"binaries": "skipped"}))
            .0,
    )
}

fn listed(report: &Report) -> Vec<(Status, String)> {
    let findings = report.findings.iter();
    findings
        .map(|finding| (finding.severity, finding.message.clone()))
        .collect()
}

/// The findings of a run with `new` against the snapshot of one with `old`.
fn drift(old: &Value, new: &Value) -> (Report, Vec<(Status, String)>) {
    let jobs = json!({"binaries": "skipped"});
    let base = Artifacts::new().with("lsp-a", "a.json", old);
    let snapshot = base.report(Pipeline::Ci, &jobs).1;
    let previous = base.0.path().join("previous.json");
    write_json(&previous, &snapshot).unwrap();
    let artifacts = Artifacts::new().with("lsp-a", "a.json", new);
    let report = artifacts.compare(Pipeline::Ci, &jobs, Some(&previous)).0;
    let findings = listed(&report);
    (report, findings)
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

/// One artifact of each kind. A pipeline reads every artifact that it is given,
/// so this holds the whole shape at once.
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

fn everything_report() -> (Report, Snapshot) {
    everything().report(
        Pipeline::Ci,
        &json!({"binaries": "success", "guide": "skipped"}),
    )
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
        let (report, _) = artifacts.report(Pipeline::Ci, &json!({"binaries": "skipped"}));
        let message = format!("{suite}-1-of-1: 2 tool runs gave no verdict");
        assert_eq!(listed(&report), [(Status::Warn, message)]);
        let counts = &report.sections.oracle[0].counts;
        assert!(
            counts
                .iter()
                .any(|count| count.name == "failed_runs" && count.value == 2),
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
    let (report, _) = artifacts.report(Pipeline::Ci, &json!({"binaries": "skipped"}));
    let message = "java projects that left no result: b, c".to_owned();
    assert_eq!(listed(&report), [(Status::Fail, message)]);
}

/// `REQ-3920`: the figures keep the conditions they were measured under.
#[test]
fn the_report_has_the_documented_shape() {
    let expected: Value = serde_json::from_str(include_str!("tests/report.json")).unwrap();
    let report = serde_json::to_value(everything_report().0).unwrap();
    assert_eq!(report, expected, "{report:#}");
}

#[test]
fn the_summary_shows_every_section() {
    let summary = markdown::render(&everything_report().0);
    // Not `.md`, because the formatter would wrap the text that is expected.
    assert_eq!(summary, include_str!("tests/summary.txt"), "{summary}");
}

#[test]
fn the_snapshot_reads_back_as_it_was_written() {
    let snapshot = everything_report().1;
    let text = serde_json::to_string(&snapshot).unwrap();
    assert_eq!(serde_json::from_str::<Snapshot>(&text).unwrap(), snapshot);
    let figures = ["maven", "gradle", "android"].map(|project| {
        json!({
            "input": format!("{project} (cached)"), "name": "first correct diagnostic",
            "unit": "seconds", "value": 10.0, "spread": 0.0, "limit": 60.0
        })
    });
    assert_eq!(
        serde_json::to_value(&snapshot.records[0]).unwrap(),
        json!({
            "kind": "first-use", "label": "first-use",
            "conditions": {
                "revision": null, "profile": null, "machine": null, "runner_class": null,
                "cpu_model": null, "jobs": null, "cache": null, "load": null
            },
            "figures": figures
        })
    );
    assert_eq!(snapshot.schema_version, 1);
    assert_eq!(snapshot.pipeline, Pipeline::Ci);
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
        let snapshot = serde_json::to_value(&written.snapshot).unwrap();
        assert_eq!(snapshot["schema_version"], 1);
        assert_eq!(snapshot["pipeline"], name);
        assert_eq!(snapshot["records"], json!([]));
    }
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

/// `REQ-3918`: a rise is a regression when it exceeds the larger spread and
/// 5 %.
#[test]
fn a_regression_exceeds_the_noise_of_both_runs() {
    let regression = |old: &[f64], new: &[f64]| {
        let (old, new) = (latency(old), latency(new));
        let (report, _) = drift(
            &record("lsp-gate", true, &old),
            &record("lsp-gate", true, &new),
        );
        let change = report.performance.figures[0].change.as_ref().unwrap();
        change.regression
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
    let old = record("lsp-gate", true, &latency(&[0.010]));
    let new = |value| record("lsp-gate", true, &latency(&[value]));
    let (report, findings) = drift(&old, &new(0.0108));
    assert!(findings.is_empty());
    assert!(markdown::render(&report).contains("+8.0 % from 10.00 ms, regression"));

    let (report, findings) = drift(&old, &new(0.012));
    let message = "p, p95 hover: rose by 20.0 %, from 10.00 ms to 12.00 ms, with a noise of 5.0 %";
    assert_eq!(findings, [(Status::Warn, message.to_owned())]);
    assert_eq!(report.status, Status::Warn);
}

/// `REQ-3919`: the whole check and its peak memory have no budget, and their
/// changes are watched.
#[test]
fn a_whole_check_is_watched_without_a_budget() {
    let check = |total: f64, rss: f64| {
        let figures = json!([
            {"name": "total", "unit": "seconds", "samples": [total]},
            {"name": "peak_rss", "unit": "bytes", "samples": [rss]},
            {"name": "file_analysis", "unit": "seconds", "samples": [total]}
        ]);
        record("check", false, &figures)
    };
    let (report, findings) = drift(&check(1.0, 1e8), &check(1.2, 1.2e8));
    assert_eq!(report.performance.figures.len(), 2);
    assert_eq!(findings.len(), 2);
    assert!(
        findings
            .iter()
            .all(|(severity, _)| *severity == Status::Warn)
    );
}

#[test]
fn another_processor_of_a_runner_class_compares_with_a_note() {
    let old = record("lsp-gate", true, &latency(&[0.010]));
    let mut new = record("lsp-gate", true, &latency(&[0.012]));
    new["conditions"]["cpu_model"] = "Xeon".into();
    let (report, findings) = drift(&old, &new);
    let change = "the CPU model changed from EPYC to Xeon";
    assert_eq!(
        report.performance.notes,
        [format!("p (a-lsp-gate): {change}")]
    );
    assert!(findings[0].1.ends_with(change), "{findings:?}");
}

#[test]
fn other_conditions_do_not_compare() {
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
        let (report, findings) = drift(&old, &new);
        assert!(findings.is_empty(), "{condition}: {findings:?}");
        assert_eq!(report.performance.figures[0].change, None);
        let note = &report.performance.notes[0];
        assert!(
            note.contains(&format!("isn't compared: the {name} was ")),
            "{note}"
        );
    }
}

#[test]
fn a_figure_that_vanished_is_a_warning() {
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
    let (report, findings) = drift(&hover, &both);
    assert_eq!(findings, []);
    let changes = report.performance.figures.iter();
    let changes: Vec<_> = changes.map(|figure| figure.change.is_some()).collect();
    assert_eq!(changes, [true, false]);

    // The measurement of the previous run failed, so its record is absent.
    let failed = record("lsp-gate", true, &latency(&[]));
    let (report, findings) = drift(&failed, &hover);
    assert_eq!(findings, []);
    assert!(report.performance.previous.is_some());
    let note = "p (a-lsp-gate) isn't compared: the previous snapshot lacks it";
    assert_eq!(report.performance.notes, [note]);

    let (_, findings) = drift(&hover, &failed);
    let missing = "p, p95 hover: the budgeted figure is missing";
    assert_eq!(findings, [(Status::Fail, missing.to_owned())]);
    let other = record("check", false, &json!([]));
    assert_eq!(drift(&hover, &other).1, []);
}

#[test]
fn the_summary_names_a_previous_run_without_an_id() {
    let (mut report, _) = drift(
        &record("lsp-gate", true, &latency(&[0.010])),
        &record("lsp-gate", true, &latency(&[0.010])),
    );
    let run = "Compared with [run 42](https://github.com/o/r/actions/runs/42) of commit \
               ce47cc7b5412, 2026-12-31T01:00:00Z.";
    assert!(markdown::render(&report).contains(run));
    report.performance.previous = Some(Run {
        time: TIME.to_owned(),
        ..Run::default()
    });
    let summary = markdown::render(&report);
    let unknown = "Compared with an unknown run of an unknown commit, 2026-12-31T01:00:00Z.";
    assert!(summary.contains(unknown), "{summary}");
}

#[test]
fn the_summary_shows_which_limits_are_exclusive() {
    let mut figures = latency(&[0.010]);
    let mut inclusive = figures[0].clone();
    inclusive["name"] = "p95 definition".into();
    inclusive["budget"]["inclusive"] = true.into();
    figures.as_array_mut().unwrap().push(inclusive);
    let artifacts = Artifacts::new().with("lsp-a", "a.json", &record("lsp-gate", true, &figures));
    let summary = markdown::render(&artifacts.report(Pipeline::Ci, &json!({})).0);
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
fn a_previous_snapshot_may_be_absent_and_not_malformed() {
    let directory = tempfile::tempdir().unwrap();
    let previous = directory.path().join("perf-snapshot.json");
    let findings = || {
        let artifacts = Artifacts::new();
        let jobs = json!({"binaries": "skipped"});
        listed(&artifacts.compare(Pipeline::Ci, &jobs, Some(&previous)).0)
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

#[test]
fn an_artifact_that_a_run_needs_must_be_there() {
    let report = |result: &str| {
        let jobs = json!({"binaries": result});
        listed(&Artifacts::new().report(Pipeline::Ci, &jobs).0)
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
    let (report, _) = artifacts.report(Pipeline::Ci, &json!({"binaries": "success"}));
    let findings = listed(&report);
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
    assert_eq!(report.performance.figures.len(), 1);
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
    let (report, _) = artifacts.report(Pipeline::Ci, &json!({"binaries": "skipped"}));
    assert_eq!(
        listed(&report),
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
    let summary = markdown::render(&artifacts.report(Pipeline::Ci, &jobs).0);
    assert!(summary.contains("| x\\|y z | success |"), "{summary}");
    assert!(
        summary.contains("| a\\|b # c &lt;img> | p95 hover |"),
        "{summary}"
    );
    assert!(summary.contains("- **lsp-budgets**: a\\|b # c &lt;img>, p95 hover"));
    assert!(!summary.contains("\n# c"));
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
    assert_eq!(
        report["run"]["url"],
        "https://github.com/o/r/actions/runs/7"
    );
    assert_eq!(report["run"]["event"], Value::Null);
    let head = "# CI report\n\n**Failed**: failures: 1";
    assert!(written.summary.starts_with(head));
    assert_eq!(written.snapshot.records.len(), 1);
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

    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("artifacts");
    fs::write(&file, "").unwrap();
    let (report, _) = build(Pipeline::Ci, a_run(), &file, "{}", None);
    let findings = listed(&report);
    assert_eq!(findings[0].0, Status::Fail);
    assert!(
        findings[0].1.starts_with("the artifacts can't be read: "),
        "{findings:?}"
    );
}

/// A coverage job that passed must have left reports with figures, in every
/// pipeline that runs it.
#[test]
fn the_coverage_report_is_required_and_read() {
    let passed = json!({"coverage": "success"});
    let of_coverage = |report: &Report| {
        let findings = report.findings.iter();
        findings.filter(|f| f.section == Section::Coverage).count()
    };
    for pipeline in [Pipeline::Ci, Pipeline::Nightly, Pipeline::Prepare] {
        let (report, _) = Artifacts::new().report(pipeline, &passed);
        assert_eq!(of_coverage(&report), 1, "{pipeline:?}: missing");
        for (file, text) in [("brief.md", ""), ("report.json", "{}")] {
            let artifacts = Artifacts::new().with_text("coverage-report", file, text);
            let (report, _) = artifacts.report(pipeline, &passed);
            assert_eq!(of_coverage(&report), 1, "{pipeline:?}: {file}");
        }
        let brief = "## Test coverage\n\nFigures.\n";
        let artifacts = Artifacts::new().with_text("coverage-report", "brief.md", brief);
        let (report, _) = artifacts.report(pipeline, &passed);
        assert_eq!(of_coverage(&report), 0, "{pipeline:?}");
        assert!(markdown::render(&report).ends_with(brief), "{pipeline:?}");
    }
    let skipped = json!({"coverage": "skipped"});
    let (report, _) = Artifacts::new().report(Pipeline::Ci, &skipped);
    assert_eq!(of_coverage(&report), 0);
}
