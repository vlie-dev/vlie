// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use tempfile::TempDir;

use super::*;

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

    fn report(&self, pipeline: Pipeline, jobs: &Value) -> (Report, Option<Snapshot>) {
        self.compare(pipeline, jobs, None)
    }

    fn compare(
        &self,
        pipeline: Pipeline,
        jobs: &Value,
        previous: Option<&Path>,
    ) -> (Report, Option<Snapshot>) {
        let jobs = jobs.as_object().unwrap().iter();
        let jobs = jobs
            .map(|(name, result)| {
                // `gate` has the decision of the nightly gate as its value.
                let (result, outputs) = match (name.as_str(), result.as_str().unwrap()) {
                    ("gate", run) => ("success", [("run".to_owned(), run.to_owned())].into()),
                    (_, result) => (result, BTreeMap::new()),
                };
                let result = result.to_owned();
                (name.clone(), NeededJob { result, outputs })
            })
            .collect();
        build(pipeline, a_run(), self.0.path(), &jobs, previous).unwrap()
    }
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
    listed(&artifacts.report(Pipeline::Ci, &json!({"binaries": "skipped"})).0)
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
    let snapshot = base.report(Pipeline::Ci, &jobs).1.unwrap();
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
        "versions": {"kotlinc": "2.4.0"}, "failed_runs": [{"bundle": "b"}],
        "summary": {"acceptance_agree": 7, "acceptance_false_positive": 1}, "files": []
    });
    let javac = json!({
        "javac": "javac 27", "examples": 3, "level_agree": 2, "level_false_positive": 0,
        "level_false_negative": 1, "warning_only_lines_with_vlie_error": 0,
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
        .with("lsp-a", "a.json", &record("lsp-gate", true, &latency(&[0.01])))
        .with("lsp-references", "a.json", &record("references", true, &interrupted))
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
        .with("first-use-timings", "first-use.json", &first_use(&json!({})))
        .with(
            "pgo-compare",
            "linux-x64-glibc.json",
            &json!({
                "platform": "linux-x64-glibc", "runs": 5, "baseline_ms": 2000, "optimized_ms": 1500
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
        .with_text("verification-darwin-arm64", "darwin-arm64.txt", "accepted\n")
        .with("cache-use-ci", "debug.json", &sccache)
        .with(
            "cache-use-ci",
            "repository.json",
            &json!({"active_caches_size_in_bytes": 9_000_000_000_u64, "active_caches_count": 31}),
        )
}

fn everything_report() -> (Report, Option<Snapshot>) {
    everything().report(
        Pipeline::Ci,
        &json!({"binaries": "success", "guide": "skipped"}),
    )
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
    assert_eq!(summary, include_str!("tests/summary.md"), "{summary}");
}

#[test]
fn the_snapshot_reads_back_as_it_was_written() {
    let snapshot = everything_report().1.unwrap();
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

#[test]
fn a_run_without_figures_has_no_snapshot() {
    let (report, snapshot) = Artifacts::new().report(Pipeline::Ci, &json!({"binaries": "skipped"}));
    assert_eq!(report.status, Status::Pass);
    assert!(snapshot.is_none());
}

#[test]
fn only_a_gated_record_fails_on_a_missed_budget() {
    let message = "p, p95 hover: 50.00 ms misses the budget of 50.00 ms";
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
fn a_figure_that_should_be_there_fails_the_run() {
    let missing = "p, p95 hover: the budgeted figure is missing";
    assert_eq!(
        problems(&record("lsp-gate", true, &latency(&[]))),
        [(Status::Fail, missing.to_owned())]
    );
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
    assert!(findings.iter().all(|(severity, _)| *severity == Status::Warn));
}

#[test]
fn another_processor_of_a_runner_class_compares_with_a_note() {
    let old = record("lsp-gate", true, &latency(&[0.010]));
    let mut new = record("lsp-gate", true, &latency(&[0.012]));
    new["conditions"]["cpu_model"] = "Xeon".into();
    let (report, findings) = drift(&old, &new);
    let change = "the CPU model changed from EPYC to Xeon";
    assert_eq!(report.performance.notes, [format!("p (a-lsp-gate): {change}")]);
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
        assert!(note.contains(&format!("isn't compared: the {name} was ")), "{note}");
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
        "oracle",
    ] {
        jobs[part] = "skipped".into();
    }
    if let Some(gate) = gate {
        jobs["gate"] = gate.into();
    }
    jobs
}

#[test]
fn a_night_with_nothing_to_check_passes() {
    let mut jobs = skipped_night(Some("false"));
    let (report, snapshot) = Artifacts::new().report(Pipeline::Nightly, &jobs);
    assert_eq!(listed(&report), []);
    assert!(report.idle);
    assert!(snapshot.is_none());
    assert!(report.performance.figures.is_empty());
    let summary = markdown::render(&report);
    assert!(summary.contains("This night had nothing to check"), "{summary}");
    let mut artifacts = report.artifacts.iter();
    assert!(artifacts.all(|artifact| artifact.status == schema::ArtifactStatus::Skipped));

    jobs["policies"] = "failure".into();
    let (report, _) = Artifacts::new().report(Pipeline::Nightly, &jobs);
    let policies = "policies ended with failure";
    assert_eq!(listed(&report), [(Status::Fail, policies.to_owned())]);
}

/// A part whose own needs failed is skipped too, so its figures are missing.
#[test]
fn a_night_with_something_to_check_needs_every_figure() {
    for gate in [Some("true"), Some(""), None] {
        let jobs = skipped_night(gate);
        let (report, _) = Artifacts::new().report(Pipeline::Nightly, &jobs);
        assert!(!report.idle);
        let failures: Vec<_> = report
            .findings
            .iter()
            .filter(|finding| finding.severity == Status::Fail)
            .map(|finding| finding.message.split(' ').next().unwrap())
            .collect();
        assert_eq!(
            failures,
            [
                "lsp-ubuntu-24.04-hikaricp",
                "lsp-ubuntu-24.04-kittinunf-result",
                "lsp-ubuntu-24.04-keystroke",
                "lsp-ubuntu-24.04-references",
                "kotlin-probes-ubuntu-24.04-hamkrest",
                "kotlin-probes-ubuntu-24.04-ktlint",
                "kotlin-probes-ubuntu-24.04-retrofit",
                "memory-budgets",
                "first-use-timings",
            ],
            "{gate:?}"
        );
    }
}

#[test]
fn an_artifact_must_hold_every_record_of_its_job() {
    let probe = "kotlin-probes-ubuntu-24.04-ktlint";
    let artifacts = Artifacts::new().with(probe, "a.json", &record("check", false, &json!([])));
    let (report, _) = artifacts.report(Pipeline::Nightly, &json!({}));
    let message = format!("{probe} holds no record of `edit`");
    assert!(listed(&report).contains(&(Status::Fail, message)));
}

#[test]
fn a_missing_shard_of_the_oracle_is_reported() {
    let name = "oracle-kotlin-2-of-3";
    let artifacts = Artifacts::new().with(name, "report-kotlin-2-of-3.json", &json!({}));
    let (report, _) = artifacts.report(Pipeline::Nightly, &json!({"oracle": "success"}));
    let oracle = report.artifacts.iter();
    let oracle: Vec<_> = oracle
        .filter(|artifact| artifact.section == Section::Oracle)
        .map(|artifact| (artifact.name.as_str(), artifact.status))
        .collect();
    assert_eq!(
        oracle,
        [
            (name, schema::ArtifactStatus::Malformed),
            ("oracle-javac", schema::ArtifactStatus::Missing),
            ("oracle-kotlin-1-of-3", schema::ArtifactStatus::Missing),
            ("oracle-kotlin-3-of-3", schema::ArtifactStatus::Missing),
            ("oracle-mixed", schema::ArtifactStatus::Missing),
        ]
    );
}

#[test]
fn a_file_that_does_not_parse_is_an_error() {
    let artifacts = Artifacts::new()
        .with_text("lsp-a", "a.json", "{")
        .with_text("lsp-a", "b.json", "[]")
        .with("lsp-a", "c.json", &record("lsp-gate", true, &latency(&[0.01])))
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

/// `REQ-2043`: the first correct diagnostic takes at most 60 seconds with
/// filled caches.
#[test]
fn a_slow_or_failed_first_use_fails_the_run() {
    let findings = |trials: &Value| {
        let artifacts = Artifacts::new().with("first-use-timings", "first-use.json", trials);
        let jobs = json!({"binaries": "skipped"});
        listed(&artifacts.report(Pipeline::Ci, &jobs).0)
    };
    assert_eq!(
        findings(&first_use(&json!({"first_correct_semantic_s": 61.0}))),
        [(
            Status::Fail,
            "maven (cached), first correct diagnostic: 61.00 s misses the budget of 60.00 s"
                .to_owned()
        )]
    );
    assert_eq!(
        findings(&first_use(&json!({"error": "sync failed"}))),
        [(
            Status::Fail,
            "the cached first use of maven failed: sync failed".to_owned()
        )]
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

#[test]
fn a_release_reports_its_attestations_and_unsigned_binaries() {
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
    let (report, _) = artifacts.report(Pipeline::Release, &jobs);
    let unsigned = "the binaries for darwin-x64 are unsigned";
    assert_eq!(
        listed(&report),
        [
            (Status::Fail, "sbom ended with failure".to_owned()),
            (Status::Warn, unsigned.to_owned()),
        ]
    );
    assert_eq!(
        serde_json::to_value(&report.sections.attestation).unwrap(),
        json!({"provenance": "success", "sbom": "failure", "verification": "skipped"})
    );
    assert!(markdown::render(&report).contains("| SBOM | failure |"));

    let (report, _) = artifacts.report(Pipeline::Prepare, &jobs);
    assert_eq!(report.findings.len(), 1);
    assert!(report.sections.attestation.is_none());

    let (report, _) = Artifacts::new().report(Pipeline::Prepare, &jobs);
    let missing = "build-info.json is missing, and the result of its job packaging is success";
    assert!(listed(&report).contains(&(Status::Fail, missing.to_owned())));
}

#[test]
fn a_name_from_the_data_stays_in_its_cell() {
    let mut hostile = record("lsp-gate", true, &latency(&[0.06]));
    hostile["projects"][0]["name"] = "a|b\n# c <img>".into();
    let artifacts = Artifacts::new().with("lsp-a", "a.json", &hostile);
    let jobs = json!({"binaries": "skipped", "x|y\nz": "success"});
    let summary = markdown::render(&artifacts.report(Pipeline::Ci, &jobs).0);
    assert!(summary.contains("| x\\|y z | success |"), "{summary}");
    assert!(summary.contains("| a\\|b # c &lt;img> | p95 hover |"), "{summary}");
    assert!(summary.contains("- **lsp-budgets**: a\\|b # c &lt;img>, p95 hover"));
    assert!(!summary.contains("\n# c"));
}

#[test]
fn a_release_report_names_its_stage() {
    #[derive(clap::Parser)]
    struct Cli {
        #[command(flatten)]
        args: ReleaseReportArgs,
    }

    let parse = |stage: &[&str]| {
        let arguments = ["x", "--artifacts", "a", "--needs", "{}", "--out", "o"];
        <Cli as clap::Parser>::try_parse_from(arguments.iter().chain(stage))
    };
    let stage = parse(&["--stage", "prepare"]).map(|cli| cli.args.stage);
    assert!(matches!(stage, Ok(Stage::Prepare)));
    let stage = parse(&["--stage", "release"]).map(|cli| cli.args.stage);
    assert!(matches!(stage, Ok(Stage::Release)));
    assert!(parse(&[]).is_err());
}

#[test]
fn a_failure_fails_the_command_after_it_wrote_the_files() {
    let artifacts = Artifacts::new()
        .with("lsp-a", "a.json", &record("lsp-gate", true, &latency(&[0.06])));
    let out = artifacts.0.path().join("out/report");
    let args = ReportArgs {
        artifacts: artifacts.0.path().to_owned(),
        needs: r#"{"binaries": {"result": "skipped", "outputs": {}}}"#.to_owned(),
        previous: None,
        out: out.clone(),
        run: RunArgs {
            run_id: Some("7".to_owned()),
            repository: Some("o/r".to_owned()),
            server_url: Some("https://github.com".to_owned()),
            event: Some(String::new()),
            commit: None,
        },
    };
    let error = run(Pipeline::Ci, &args).unwrap_err();
    assert_eq!(error.to_string(), "failures in the report: 1");
    let read = |name: &str| fs::read_to_string(out.join(name)).unwrap();
    let report: Value = serde_json::from_str(&read("report.json")).unwrap();
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["status"], "fail");
    assert_eq!(report["run"]["url"], "https://github.com/o/r/actions/runs/7");
    assert_eq!(report["run"]["event"], Value::Null);
    assert!(read("summary.md").starts_with("# CI report\n\n**Failed**: failures: 1"));
    assert!(serde_json::from_str::<Snapshot>(&read("perf-snapshot.json")).is_ok());
}
