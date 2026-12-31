// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a nightly run needs, and what its report says when a part failed.

use super::*;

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

#[test]
fn a_night_with_nothing_to_check_passes() {
    let mut jobs = skipped_night(Some("false"));
    let (report, snapshot) = Artifacts::new().report(Pipeline::Nightly, &jobs);
    assert_eq!(listed(&report), []);
    assert!(report.idle);
    assert!(snapshot.records.is_empty());
    assert!(report.performance.figures.is_empty());
    let summary = markdown::render(&report);
    assert!(
        summary.contains("This night had nothing to check"),
        "{summary}"
    );
    let mut artifacts = report.artifacts.iter();
    assert!(artifacts.all(|artifact| artifact.status == schema::ArtifactStatus::Skipped));

    jobs["policies"] = "failure".into();
    let (report, _) = Artifacts::new().report(Pipeline::Nightly, &jobs);
    let policies = "policies ended with failure";
    assert_eq!(listed(&report), [(Status::Fail, policies.to_owned())]);
}

/// A part whose own needs failed is skipped too, so its figures are missing.
#[test]
fn a_night_with_something_to_check_needs_every_result() {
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
                "first-use-timings",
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
    let shard = "oracle-kotlin-1-of-3 is missing, and the result of its job oracle is success";
    assert!(listed(&report).contains(&(Status::Fail, shard.to_owned())));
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
            let kinds: Vec<_> = written
                .snapshot
                .records
                .iter()
                .map(|record| &record.kind)
                .collect();
            assert_eq!(kinds, ["keystroke"]);
        }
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
    let (report, snapshot) = artifacts.report(Pipeline::Nightly, &jobs);
    let missing = "p, batch peak RSS: the budgeted figure is missing";
    assert!(listed(&report).contains(&(Status::Fail, missing.to_owned())));
    let figures = snapshot.records.iter().flat_map(|record| &record.figures);
    let names: Vec<_> = figures.map(|figure| &figure.name).collect();
    assert_eq!(names, ["server RSS ready"]);
}

#[test]
fn a_missing_artifact_names_the_job_that_makes_it() {
    let mut jobs = skipped_night(Some("true"));
    jobs["memory"] = "failure".into();
    jobs["platforms"] = "success".into();
    let findings = listed(&Artifacts::new().report(Pipeline::Nightly, &jobs).0);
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
