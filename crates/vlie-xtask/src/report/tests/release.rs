// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What only a release or a nightly run has: the first use, the attestations,
//! and the signatures.

use super::*;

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
    let with = |trials: &Value| {
        Artifacts::new().with("first-use-timings", "first-use.json", trials)
    };
    let jobs = json!({"binaries": "skipped"});
    let base = with(&first_use(&json!({})));
    let previous = base.0.path().join("previous.json");
    write_json(&previous, &base.report(Pipeline::Ci, &jobs).1).unwrap();
    for changes in [
        json!({}),
        json!({"error": "sync failed", "first_correct_semantic_s": null}),
    ] {
        let artifacts = with(&first_use(&changes));
        let (report, _) = artifacts.compare(Pipeline::Ci, &jobs, Some(&previous));
        assert_eq!(report.performance.notes, [""; 0]);
        let failures = usize::from(changes.get("error").is_some());
        assert_eq!(report.findings.len(), failures, "{:?}", report.findings);
    }

    let mut failed = first_use(&json!({}));
    for trial in failed.as_array_mut().unwrap() {
        trial["error"] = "no network".into();
    }
    let (report, snapshot) = with(&failed).report(Pipeline::Ci, &jobs);
    assert_eq!(report.findings.len(), 6, "{:?}", report.findings);
    assert!(snapshot.records.is_empty());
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
