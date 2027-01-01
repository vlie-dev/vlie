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
