// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `--out` says where the oracle writes its report in the `--project` and
//! `--javac-examples` modes, as in the others. The JDK and `vlie` are stand-in
//! scripts that report nothing: only the paths of the reports are under test.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The `vlie-oracle` binary under test. A nextest archive names it at run
/// time, because it runs on another machine than the one that built it.
fn oracle_bin() -> PathBuf {
    std::env::var_os("NEXTEST_BIN_EXE_vlie-oracle")
        .or_else(|| std::env::var_os("CARGO_BIN_EXE_vlie-oracle"))
        .map_or_else(|| env!("CARGO_BIN_EXE_vlie-oracle").into(), PathBuf::from)
}

fn workspace_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap()
}

fn script(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Runs the oracle in `mode` on `input` with the stand-in tools under `dir`.
fn run_oracle(dir: &Path, mode: &str, input: &Path, out: &Path) {
    let reference = fs::read_to_string(workspace_root().join("tests/oracle/reference.toml"))
        .unwrap();
    let version = reference
        .lines()
        .find_map(|line| line.strip_prefix("version = "))
        .unwrap()
        .trim_matches('"');
    let jdk = dir.join("jdk");
    script(&jdk.join("bin/javac"), &format!("echo 'javac {version}'"));
    script(&jdk.join("bin/java"), "exit 0");
    let vlie = dir.join("vlie");
    script(&vlie, "exit 0");

    let output = Command::new(oracle_bin())
        .args(["oracle", mode, "--java"])
        .arg(&jdk)
        .arg("--vlie")
        .arg(&vlie)
        .arg("--out")
        .arg(out)
        .arg(input)
        .output()
        .expect("run the oracle");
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
    }
}

#[test]
fn out_names_the_report_of_a_javac_examples_comparison() {
    let dir = tempfile::tempdir().unwrap();
    let examples = dir.path().join("examples");
    fs::create_dir_all(&examples).unwrap();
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
