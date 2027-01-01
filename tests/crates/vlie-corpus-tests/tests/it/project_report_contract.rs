// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::process::ExitCode;

use serde_json::{Value, json};
use vlie_real_project_corpus::check_corpus::{ReportArgs, run_report};
use vlie_real_project_corpus::projects;

fn report_args(artifacts: &Path, out: &Path, names: &[&str]) -> ReportArgs {
    ReportArgs {
        artifacts: artifacts.to_path_buf(),
        out: out.to_path_buf(),
        projects: names.iter().map(|name| (*name).to_string()).collect(),
        run_url: None,
        summary_limit: 1_000_000,
    }
}

fn written_report(args: &ReportArgs) -> Value {
    serde_json::from_slice(&std::fs::read(args.out.join("report.json")).unwrap()).unwrap()
}

/// Who reads `report.json` alone also learns which project is missing.
#[test]
fn the_report_file_names_the_projects_without_a_result() {
    let dir = tempfile::tempdir().unwrap();
    let artifacts = dir.path().join("artifacts");
    std::fs::create_dir(&artifacts).unwrap();
    let measured = json!({
        "commit": "aaa", "started_unix": 0, "harness_jobs": 1, "duration_secs": 0.0,
        "projects": [{
            "name": "hikaricp", "commit": "aaa", "sync": "synced",
            "duration_secs": 1.0, "peak_rss_bytes": 0, "cache_hit": false,
            "lines": 0, "counted": 0, "by_code": {}, "distinct_file_code": 0,
            "distinct_codes": 0, "top_files": [], "parse_failure_files": 0,
            "unresolved_per_kloc": 0.0, "added": 0, "regressed": false,
            "crashed": false, "panic": null, "has_baseline": true, "exit_code": 0
        }]
    })
    .to_string();
    std::fs::write(artifacts.join("run.json"), measured).unwrap();
    let args = ReportArgs {
        artifacts,
        out: dir.path().join("out"),
        projects: vec!["hikaricp".to_string(), "disruptor".to_string()],
        run_url: None,
        summary_limit: 1_000_000,
    };
    // A missing result is as bad as a crash.
    assert_eq!(run_report(&args).unwrap(), ExitCode::from(2));
    let written = std::fs::read(args.out.join("report.json")).unwrap();
    let written: serde_json::Value = serde_json::from_slice(&written).unwrap();
    assert_eq!(written["without_result"], serde_json::json!(["disruptor"]));
    assert_eq!(written["projects"][0]["name"], "hikaricp");
    assert_eq!(written["projects"].as_array().unwrap().len(), 1);
}

/// An unknown project name fails before anything is read.
#[test]
fn an_unknown_project_name_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut args = report_args(
        &dir.path().join("absent"),
        &dir.path().join("out"),
        &["no-such-project"],
    );
    assert!(run_report(&args).is_err());
    assert!(!args.out.exists());
    args.projects.clear();
    assert_eq!(run_report(&args).unwrap(), ExitCode::from(2));
    assert_eq!(
        written_report(&args)["without_result"]
            .as_array()
            .unwrap()
            .len(),
        projects::all().count()
    );
}

#[test]
fn an_unreadable_artifact_or_directory_leaves_its_projects_without_a_result() {
    let dir = tempfile::tempdir().unwrap();
    let artifacts = dir.path().join("artifacts");
    std::fs::create_dir(&artifacts).unwrap();
    std::fs::write(artifacts.join("aaa.json"), [0xff, 0xfe, 0x00]).unwrap();
    std::fs::write(artifacts.join("bbb.json"), "").unwrap();
    for input in [artifacts, dir.path().join("absent")] {
        let args = report_args(&input, &dir.path().join("out"), &["hikaricp"]);
        assert_eq!(run_report(&args).unwrap(), ExitCode::from(2));
        let report = written_report(&args);
        assert!(report["projects"].as_array().unwrap().is_empty());
        assert_eq!(report["without_result"], json!(["hikaricp"]));
    }
}
