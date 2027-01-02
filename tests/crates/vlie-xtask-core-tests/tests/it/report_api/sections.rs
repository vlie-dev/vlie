// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_xtask_core::report::ReleaseReportArgs;

use super::{
    Artifacts, Pipeline, Run, Status, Value, Written, corpus_project, json, latency, listed, needs,
    record, report_with_previous, report_with_run, skipped_night,
};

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

fn everything_report(previous: Option<&str>) -> Written {
    let artifacts = everything();
    report_with_run(
        Pipeline::Ci,
        &artifacts,
        &needs(&json!({"binaries": "success", "guide": "skipped"})),
        previous,
        Run {
            commit: Some("ce47cc7b5412".to_owned()),
            id: Some("42".to_owned()),
            url: Some("https://github.com/o/r/actions/runs/42".to_owned()),
            event: Some("schedule".to_owned()),
            time: "2026-12-31T01:00:00Z".to_owned(),
        },
    )
    .1
}

/// `REQ-3920`: the figures keep the conditions they were measured under.
#[test]
fn the_report_has_the_documented_shape() {
    let report = everything_report(None).report;
    let expected: Value =
        serde_json::from_str(include_str!("../../fixtures/report/report.json")).unwrap();
    assert_eq!(report, expected, "{report:#}");
}

#[test]
fn cache_statistics_name_missing_compiling_subjects_without_failing() {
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
    let written = everything_report(None);
    let expected = include_str!("../../fixtures/report/summary.txt");
    assert_eq!(written.summary, expected, "{}", written.summary);
}

#[test]
fn the_snapshot_reads_back_as_it_was_written() {
    let written = everything_report(None);
    let snapshot = written.snapshot;
    let previous = snapshot.to_string();
    let next = everything_report(Some(&previous));
    assert_eq!(next.report["performance"]["previous"], snapshot["run"]);
    assert!(listed(&next.report).is_empty());
    assert_eq!(next.snapshot, snapshot);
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
    let jobs = needs(&json!({"binaries": "skipped"}));
    let artifacts = Artifacts::new().with(
        "lsp-a",
        "a.json",
        &record("lsp-gate", true, &latency(&[0.010])),
    );
    let mut snapshot = artifacts.write(Pipeline::Ci, &jobs).1.snapshot;
    snapshot["run"] = json!({"commit": "ce47cc7b5412", "id": "42", "url": "https://github.com/o/r/actions/runs/42", "event": "schedule", "time": "2026-12-31T01:00:00Z"});
    let previous = snapshot.to_string();
    let written = report_with_previous(Pipeline::Ci, &artifacts, &jobs, Some(&previous)).1;
    let run = "Compared with [run 42](https://github.com/o/r/actions/runs/42) of commit ce47cc7b5412, 2026-12-31T01:00:00Z.";
    assert!(written.summary.contains(run));
    snapshot["run"] = json!({"time": "2026-12-31T01:00:00Z"});
    let previous = snapshot.to_string();
    let written = report_with_previous(Pipeline::Ci, &artifacts, &jobs, Some(&previous)).1;
    let unknown = "Compared with an unknown run of an unknown commit, 2026-12-31T01:00:00Z.";
    assert!(written.summary.contains(unknown), "{}", written.summary);
}

#[test]
fn a_night_with_nothing_to_check_passes() {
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
    let probe = "kotlin-probes-ubuntu-24.04-ktlint";
    let artifacts = Artifacts::new().with(probe, "a.json", &record("check", false, &json!([])));
    let written = artifacts.report(Pipeline::Nightly, &json!({}));
    let report = &written.report;
    let message = format!("{probe} holds no record of `edit`");
    assert!(listed(report).contains(&(Status::Fail, message)));
}

#[test]
fn a_missing_shard_of_the_oracle_is_reported() {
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

#[test]
fn invalid_oracle_shard_names_and_inconsistent_totals_are_reported() {
    for names in [
        vec!["oracle-kotlin-1-of-0"],
        vec!["oracle-kotlin-0-of-3"],
        vec!["oracle-kotlin-4-of-3"],
        vec!["oracle-kotlin-01-of-3"],
        vec!["oracle-kotlin-1-of-2", "oracle-kotlin-2-of-3"],
        vec!["oracle-kotlin", "oracle-kotlin-1-of-1"],
    ] {
        let mut artifacts = Artifacts::new();
        for name in names {
            artifacts = artifacts.with(name, "report-kotlin.json", &json!({}));
        }
        let written = artifacts.report(Pipeline::Nightly, &json!({"oracle": "success"}));
        assert!(listed(&written.report).iter().any(|(status, message)| {
            *status == Status::Fail && message.contains("invalid or inconsistent oracle shard name")
        }));
    }
}

#[test]
fn a_huge_oracle_shard_count_reports_a_bounded_missing_range() {
    let name = "oracle-kotlin-1-of-4294967295";
    let artifacts = Artifacts::new().with(name, "report-kotlin.json", &json!({}));
    let written = artifacts.report(Pipeline::Nightly, &json!({"oracle": "success"}));
    assert!(listed(&written.report).iter().any(|(status, message)| {
        *status == Status::Fail
            && message.starts_with("oracle-kotlin-2..4294967295-of-4294967295 is missing")
    }));
}

#[test]
fn malformed_artifact_counts_and_durations_never_overflow_the_report() {
    let corpus = json!({"projects": [
        corpus_project("one", &json!({"lines": u64::MAX})),
        corpus_project("two", &json!({"lines": 2}))
    ]});
    let oracle = json!({"javac": "javac 27", "keys": {
        "one": {"verdicts": {"match": u64::MAX}},
        "two": {"verdicts": {"match": 2}}
    }});
    let cache = json!({"stats": {
        "cache_hits": {"counts": {"a": u64::MAX, "b": 1}},
        "cache_misses": {"counts": {}}
    }});
    let negative =
        json!({"projects": [corpus_project("negative", &json!({"duration_secs": -1.0}))]});
    let huge_duration = json!({"projects": [
        corpus_project("one", &json!({"duration_secs": 1e308})),
        corpus_project("two", &json!({"duration_secs": 1e308}))
    ]});
    let artifacts = Artifacts::new()
        .with("corpus-report-java", "report.json", &corpus)
        .with("corpus-report-kotlin", "report.json", &negative)
        .with("corpus-report-mixed", "report.json", &huge_duration)
        .with("oracle-javac", "report-javac.json", &oracle)
        .with("cache-use-debug", "cache-use.json", &cache);
    let report = artifacts
        .report(Pipeline::Ci, &json!({"binaries": "skipped"}))
        .report;
    let findings = listed(&report);
    for (severity, message) in [
        (
            Status::Fail,
            "artifact corpus-report-java is malformed: count overflow",
        ),
        (
            Status::Fail,
            "artifact corpus-report-kotlin is malformed: negative corpus duration",
        ),
        (
            Status::Fail,
            "artifact corpus-report-mixed is malformed: corpus duration overflow",
        ),
        (
            Status::Fail,
            "artifact oracle-javac is malformed: oracle verdict count overflow",
        ),
        (
            Status::Warn,
            "artifact cache-use-debug is malformed: count overflow",
        ),
    ] {
        assert!(
            findings
                .iter()
                .any(|(status, found)| *status == severity && found.contains(message)),
            "{findings:?}"
        );
    }
}

#[test]
fn invalid_measurement_samples_budgets_and_pgo_ratios_are_rejected() {
    for (figure, problem) in [
        (
            json!({"name":"time", "unit":"seconds", "samples":[-1.0]}),
            "time has an invalid sample",
        ),
        (
            json!({"name":"count", "unit":"count", "samples":[1], "budget":{"limit":-1.0,"inclusive":true}}),
            "count has an invalid budget",
        ),
    ] {
        let report = Artifacts::new()
            .with(
                "lsp-a",
                "measurement.json",
                &record("lsp-gate", true, &json!([figure])),
            )
            .report(Pipeline::Ci, &json!({"binaries": "skipped"}))
            .report;
        assert!(
            listed(&report)
                .iter()
                .any(|(status, message)| *status == Status::Fail && message.contains(problem))
        );
    }
    for (baseline, optimized, runs, problem) in [
        (0.0, 1.0, 1, "baseline took no time"),
        (1.0, -1.0, 1, "optimized build took no time"),
        (1.0, 1.0, 0, "comparison has no runs"),
        (1e-300, 1e308, 1, "comparison ratio overflow"),
    ] {
        let data = json!({"platform":"Linux", "passes":["PGO"], "runs":runs,
            "baseline_ms":baseline, "optimized_ms":optimized});
        let report = Artifacts::new()
            .with("pgo-compare", "comparison.json", &data)
            .report(Pipeline::Ci, &json!({"binaries": "skipped"}))
            .report;
        assert!(
            listed(&report)
                .iter()
                .any(|(status, message)| *status == Status::Fail && message.contains(problem))
        );
    }
}

/// A measurement that ended early keeps what it has: the snapshot lacks the
/// rest, and the report fails for it.
#[test]
fn a_snapshot_lacks_the_figures_of_a_failed_measurement() {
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

#[test]
fn first_use_checks_refuse_unordered_sync_events_and_duplicate_trials() {
    let changes = json!({"checks_only": true, "installed": true, "trusted": true,
        "sync_accept_event": 2, "sync_start_event": 3, "first_syntax_event": 1,
        "sync_end_event": 4, "first_correct_semantic_event": 5});
    let mut trials = first_use(&json!({}));
    for trial in trials.as_array_mut().unwrap() {
        trial
            .as_object_mut()
            .unwrap()
            .extend(changes.as_object().unwrap().clone());
    }
    let report = |trials: &Value| {
        Artifacts::new()
            .with("first-use-checks", "first-use.json", trials)
            .report(Pipeline::Ci, &json!({"binaries": "skipped"}))
            .report
    };
    assert!(listed(&report(&trials)).is_empty());
    for (field, invalid) in [
        ("sync_accept_event", 0),
        ("sync_accept_event", 4),
        ("sync_start_event", 4),
        ("sync_start_event", 1),
        ("first_syntax_event", 2),
    ] {
        let mut bad = trials.clone();
        bad[1][field] = json!(invalid);
        assert!(listed(&report(&bad)).iter().any(|(status, message)| {
            *status == Status::Fail
                && message.contains("cached first use of maven has missing or out-of-order")
        }));
    }
    let duplicate = trials[1].clone();
    trials.as_array_mut().unwrap().push(duplicate);
    trials
        .as_array_mut()
        .unwrap()
        .push(json!({"project": "other", "cache": "cold"}));
    let findings = listed(&report(&trials));
    assert!(
        findings
            .iter()
            .any(|(status, message)| *status == Status::Fail
                && message.contains("was measured more than once"))
    );
    assert!(
        findings
            .iter()
            .any(|(status, message)| *status == Status::Fail
                && message.contains("unexpected first-use trial"))
    );
}

#[test]
fn first_use_timings_refuse_negative_or_incomplete_cold_measurements() {
    for (index, field, invalid) in [
        (0, "install_s", json!(-1.0)),
        (0, "first_correct_semantic_s", json!(null)),
        (1, "first_syntax_s", json!(10.0)),
        (1, "first_correct_semantic_s", json!(8.0)),
    ] {
        let mut trials = first_use(&json!({}));
        trials[index][field] = invalid;
        let report = Artifacts::new()
            .with("first-use-timings", "first-use.json", &trials)
            .report(Pipeline::Ci, &json!({"binaries": "skipped"}))
            .report;
        assert!(listed(&report).iter().any(|(status, message)| {
            *status == Status::Fail && message.contains("missing or out-of-order first-use timings")
        }));
    }
}

/// `REQ-2043`: the first correct diagnostic takes at most 60 seconds with
/// filled caches.
#[test]
fn a_slow_or_failed_first_use_fails_the_run() {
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
    let with =
        |trials: &Value| Artifacts::new().with("first-use-timings", "first-use.json", trials);
    let jobs = json!({"binaries": "skipped"});
    let base = with(&first_use(&json!({})));
    let previous = base.report(Pipeline::Ci, &jobs).snapshot.to_string();
    for changes in [
        json!({}),
        json!({"error": "sync failed", "first_correct_semantic_s": null}),
    ] {
        let artifacts = with(&first_use(&changes));
        let written =
            report_with_previous(Pipeline::Ci, &artifacts, &needs(&jobs), Some(&previous)).1;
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

#[test]
fn the_summary_rounds_byte_counts_at_the_u64_limit() {
    let artifacts = Artifacts::new()
        .with(
            "cache-use-debug",
            "cache-use.json",
            &json!({"cache_size": u64::MAX}),
        )
        .with(
            "cache-use-small",
            "cache-use.json",
            &json!({"cache_size": 49_999}),
        )
        .with(
            "cache-use-half",
            "cache-use.json",
            &json!({"cache_size": 50_000}),
        );
    let written = artifacts.report(Pipeline::Ci, &json!({"binaries": "skipped"}));
    assert!(written.summary.contains("18446744073709.6 MB"));
    assert!(
        written
            .summary
            .contains("| small | Unavailable | – | 0.0 MB |")
    );
    assert!(
        written
            .summary
            .contains("| half | Unavailable | – | 0.1 MB |")
    );
}
