// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `--out` says where the oracle writes its report in the `--project` and
//! `--javac-examples` modes, as in the others. The JDK and `vlie` are stand-in
//! scripts that report nothing: only the paths of the reports are under test.

#![cfg(unix)]

use std::ffi::OsStr;
use std::fs;
use std::path::Path;
use std::process::Command;

use crate::stand_in::{StandIn, oracle_bin, workspace_root};

/// Runs the oracle in `mode` on `input` with tools that report nothing.
fn run_oracle(dir: &Path, mode: &str, input: &Path, out: &Path) {
    let tools = StandIn {
        dir,
        java: "printf '%s\\t0\\t0\\tNOTE\\tvlie.verdict.parsed\\t1\\t-\\n' -",
        vlie: "exit 0",
    };
    let mode = (!mode.is_empty()).then_some(OsStr::new(mode));
    let args: Vec<&OsStr> = mode.into_iter().chain([input.as_os_str()]).collect();
    let output = tools.run(&args, out);
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn out_names_the_output_directory_of_a_project_comparison() {
    let dir = tempfile::tempdir().unwrap();
    // A name of its own, so the default output directory holds only this
    // run's files.
    let name = format!(
        "out-flag-{}",
        dir.path().file_name().unwrap().to_string_lossy()
    );
    let project = dir.path().join(&name);
    fs::create_dir_all(project.join(".vlie")).unwrap();
    fs::create_dir_all(project.join("src")).unwrap();
    fs::write(project.join("src/A.java"), "class A {}\n").unwrap();
    fs::write(
        project.join(".vlie/project.json"),
        r#"{"version": 2, "modules": [{"id": ":app",
            "source_roots": [{"path": "src", "kind": "source", "language": "java"}],
            "compilations": [{"name": "main", "source_roots": ["src"], "scopes": ["compile"]}]}]}"#,
    )
    .unwrap();
    let out = dir.path().join("reports");

    run_oracle(dir.path(), "--project", &project, &out);

    let default = workspace_root().join("target/oracle/project").join(&name);
    let written_to_default = default.exists();
    if written_to_default {
        fs::remove_dir_all(&default).unwrap();
    }
    for setting in ["default", "all"] {
        let report = out.join(&name).join(setting).join("report.json");
        assert!(
            report.is_file(),
            "--out ignored: no {} (written under {}: {written_to_default})",
            report.display(),
            default.display()
        );
        let report: serde_json::Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
        let types = report["report"]["inferred_types"]
            .as_array()
            .expect("type counts");
        assert_eq!(types.len(), 1);
        assert_eq!(types[0]["compared"], 0);
        assert_eq!(types[0]["equal"], 0);
        assert_eq!(types[0]["differing"], 0);
    }
}

#[test]
fn file_comparison_reports_empty_captured_type_sets() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("A.java");
    fs::write(&source, "class A {}\n").unwrap();
    let out = dir.path().join("report.json");
    run_oracle(dir.path(), "", &source, &out);
    let report: serde_json::Value = serde_json::from_slice(&fs::read(out).unwrap()).unwrap();
    let types = report["inferred_types"].as_array().expect("type counts");
    assert_eq!(types.len(), 1);
    assert_eq!(types[0]["compared"], 0);
    assert_eq!(types[0]["equal"], 0);
    assert_eq!(types[0]["differing"], 0);
}

#[test]
fn out_names_the_report_of_a_javac_examples_comparison() {
    let dir = tempfile::tempdir().unwrap();
    let examples = dir.path().join("examples");
    fs::create_dir_all(&examples).unwrap();
    fs::write(examples.join("A.java"), "class A {}\n").unwrap();
    let out = dir.path().join("report.json");

    run_oracle(dir.path(), "--javac-examples", &examples, &out);

    assert!(out.is_file(), "--out ignored: no {}", out.display());
}

/// A flag a mode would ignore is rejected, as an ignored `--out` would be.
#[test]
fn a_flag_the_mode_would_ignore_is_rejected() {
    for args in [
        &["--suite", "kotlin"][..],
        &["--kotlin-testdata", "--java", "jdk"],
    ] {
        let output = Command::new(oracle_bin())
            .arg("oracle")
            .args(args)
            .args(["--vlie", "no-such-vlie", "input"])
            .output()
            .expect("run the oracle");
        let stderr = String::from_utf8_lossy(&output.stderr);
        // clap's exit status for a usage error.
        assert_eq!(output.status.code(), Some(2), "{args:?}: {stderr}");
    }
}
