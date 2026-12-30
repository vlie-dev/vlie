// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression checks for the two-stage release pipeline, shared packaging,
//! shared toolchain setup, re-runnability, and the preparation gate.

#![cfg(unix)]

use std::fs;
use std::process::{Command, Output};

use anyhow::{Context, Result};
use serde_json::{Value, json};
use vlie_test_support::write_executable;

use crate::support::{prepend_path, repo_root, workflow, workflow_jobs};

#[test]
fn release_preparation_uses_debug_builds_only_and_no_training() -> Result<()> {
    let prepare = workflow("release-prepare")?;
    let jobs = workflow_jobs(&prepare)?;
    for forbidden in [
        "--release",
        "--profile dist",
        "pgo.sh",
        "pgo-train",
        "llvm-tools",
        "bolt-20",
        "codesign",
        "notarytool",
        "artifact-signing-action",
        "actions/attest",
        "gh release create",
        "cargo install",
    ] {
        assert!(
            !prepare.contains(forbidden),
            "release-prepare.yml must not contain {forbidden}"
        );
    }
    assert!(prepare.contains("workflow_dispatch:"));
    assert!(!prepare.contains("push:"));
    assert!(jobs["meta"].contains("check-tags"));
    assert!(jobs["meta"].contains("release-notes notes"));
    assert!(jobs["meta"].contains("check-milestone"));
    assert!(jobs["meta"].contains("workflows/ci.yml/runs"));
    assert!(jobs["build"].contains("uses: ./.github/actions/setup-release-toolchain"));
    assert!(jobs["build"].contains("cargo build --locked -p vlie -p vlied -p vlie-xtask"));
    assert_eq!(jobs["build"].matches("- platform:").count(), 8);
    assert!(jobs["check-vscode"].contains("npm run check-package"));
    assert!(jobs["check-vscode"].contains("npm run settings -- --check"));
    assert!(jobs["check-vscode"].contains("npm run assets -- --check"));
    assert!(jobs["packaging"].contains("uses: ./.github/workflows/release-package.yml"));
    assert!(jobs["verify-local-installers"].contains("installer-smoke --assets dist"));
    assert!(jobs["verify-local-installers"].contains("installer-smoke --assets /dist"));
    assert!(jobs["verify-linux-packages"].contains("tools/verify-linux-packages.sh"));
    assert!(jobs["acceptance"].contains("release-acceptance dist"));
    Ok(())
}

#[test]
fn release_stages_share_packaging_and_never_repeat_checks() -> Result<()> {
    let prepare = workflow("release-prepare")?;
    let release_top = workflow("release")?;
    let release_build = workflow("release-build")?;
    let release_verify = workflow("release-verify")?;
    let release_publish = workflow("release-publish")?;
    let release_package = workflow("release-package")?;

    // Packaging has one definition that both stages call.
    assert!(prepare.contains("uses: ./.github/workflows/release-package.yml"));
    assert!(release_top.contains("uses: ./.github/workflows/release-package.yml"));
    let package_jobs = workflow_jobs(&release_package)?;
    for job_name in ["package", "checksums", "vscode", "linux-packages", "bundle"] {
        assert!(package_jobs.contains_key(job_name), "missing {job_name}");
        for (name, text) in [
            ("release-prepare", &prepare),
            ("release", &release_top),
            ("release-build", &release_build),
            ("release-verify", &release_verify),
            ("release-publish", &release_publish),
        ] {
            let map = workflow_jobs(text)?;
            assert!(
                !map.contains_key(job_name),
                "{name}.yml must not duplicate packaging job {job_name}"
            );
        }
    }

    // Both `build` jobs share the exact same platform matrix and toolchain action.
    let prepare_doc: Value = oneyaml::from_str(&prepare)?;
    let release_build_doc: Value = oneyaml::from_str(&release_build)?;
    assert_eq!(
        prepare_doc["jobs"]["build"]["strategy"]["matrix"]["include"],
        release_build_doc["jobs"]["build"]["strategy"]["matrix"]["include"],
        "release-prepare.yml and release-build.yml must build the exact same platform matrix"
    );
    assert_eq!(
        prepare_doc["jobs"]["build"]["env"]["MACOSX_DEPLOYMENT_TARGET"],
        release_build_doc["jobs"]["build"]["env"]["MACOSX_DEPLOYMENT_TARGET"],
    );
    let action = fs::read_to_string(
        repo_root()?.join(".github/actions/setup-release-toolchain/action.yml"),
    )?;
    assert!(action.contains("musl-tools"));
    assert!(action.contains("-C target-feature=+crt-static"));
    assert!(release_build.contains("uses: ./.github/actions/setup-release-toolchain"));
    assert!(prepare.contains("uses: ./.github/actions/setup-release-toolchain"));

    // Preparation-only checks never appear in shared packaging or the release stage.
    let non_prepare = format!(
        "{release_top}\n{release_build}\n{release_package}\n{release_verify}\n{release_publish}"
    );
    for prep_only in [
        "check-tags",
        "check-milestone",
        "workflows/ci.yml/runs",
        "editors/vscode/package.json",
        "npm run check-package",
        "npm run settings -- --check",
        "npm run assets -- --check",
        "tools/verify-linux-packages.sh",
        "release-acceptance",
        "installer-smoke --assets",
    ] {
        assert!(prepare.contains(prep_only), "prepare missing {prep_only}");
        assert!(
            !non_prepare.contains(prep_only),
            "release or packaging workflow must not repeat {prep_only}"
        );
    }

    // Release-only checks never appear in preparation or shared packaging.
    let release_stage =
        format!("{release_top}\n{release_build}\n{release_verify}\n{release_publish}");
    let non_release = format!("{prepare}\n{release_package}");
    for release_only in [
        "--profile dist",
        "tools/pgo.sh",
        "tools/release-smoke.sh",
        "tools/verify-macos-release.sh",
        "tools/verify-windows-release.ps1",
        "tools/verify-release.sh",
        "release-first-use",
        "cargo install --locked --git",
        "actions/attest-build-provenance@",
    ] {
        assert!(
            release_stage.contains(release_only),
            "release stage missing {release_only}"
        );
        assert!(
            !non_release.contains(release_only),
            "prepare or packaging workflow must not repeat {release_only}"
        );
    }

    // Every matrix job uses `fail-fast: false` and every `upload-artifact` sets
    // `overwrite: true` so a failed job in either stage can be re-run cleanly.
    for (name, text) in [
        ("release-prepare", &prepare),
        ("release", &release_top),
        ("release-build", &release_build),
        ("release-package", &release_package),
        ("release-verify", &release_verify),
        ("release-publish", &release_publish),
    ] {
        let parsed: Value = oneyaml::from_str(text)?;
        for (job_name, job) in parsed["jobs"].as_object().context("jobs object")? {
            if job.get("strategy").is_some() {
                assert_eq!(
                    job["strategy"]["fail-fast"],
                    Value::Bool(false),
                    "{name}/{job_name} must set fail-fast: false"
                );
            }
            for step in job["steps"].as_array().into_iter().flatten() {
                let uses = step["uses"].as_str().unwrap_or("");
                if uses.starts_with("actions/upload-artifact@") {
                    assert_eq!(
                        step["with"]["overwrite"],
                        Value::Bool(true),
                        "{name}/{job_name} upload-artifact must set overwrite: true for re-runs"
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn tag_without_successful_preparation_stops_release_before_any_build() -> Result<()> {
    let release_top = workflow("release")?;
    let parsed: Value = oneyaml::from_str(&release_top)?;
    assert_eq!(parsed["jobs"]["build"]["needs"], "meta");

    let meta_script = parsed["jobs"]["meta"]["steps"]
        .as_array()
        .context("meta steps")?
        .iter()
        .find(|step| step["id"] == "version")
        .and_then(|step| step["run"].as_str())
        .context("meta version step script")?;

    // Preparation runs on any ref at an ancestor commit of `origin/main`, so
    // the release gate must not filter out non-`main` branch runs.
    assert!(
        !meta_script.contains("branch=main"),
        "release preparation query must match by commit rather than branch=main"
    );

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let repo = root.join("repo");
    let bin = root.join("bin");
    fs::create_dir(&repo)?;
    fs::create_dir(&bin)?;

    let git = |args: &[&str]| -> Result<()> {
        let status = Command::new("git")
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "tag.gpgSign=false",
                "-c",
                "core.hooksPath=.no-hooks",
            ])
            .args(args)
            .current_dir(&repo)
            .status()?;
        anyhow::ensure!(status.success(), "git {args:?} failed");
        Ok(())
    };
    git(&["init", "-q", "-b", "main"])?;
    git(&[
        "commit",
        "--allow-empty",
        "-qm",
        "chore: release v0.0.5-pre-alpha",
    ])?;
    git(&["update-ref", "refs/remotes/origin/main", "HEAD"])?;
    let commit = String::from_utf8(
        Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&repo)
            .output()?
            .stdout,
    )?
    .trim()
    .to_owned();

    write_executable(
        bin.join("cargo"),
        r#"#!/bin/sh
echo '{"packages":[{"name":"vlie","version":"0.0.5-pre-alpha"}]}'
"#,
    )?;
    write_executable(
        bin.join("gh"),
        r#"#!/bin/bash
case "$*" in
  *git/ref/tags/*) echo "tagsha123" ;;
  *git/tags/tagsha123*) echo "true" ;;
  *actions/workflows/release-prepare.yml/runs*)
    if [ -n "${GH_API_FAIL:-}" ]; then
      echo "gh: HTTP 500 Internal Server Error" >&2
      exit 1
    fi
    printf '%s\n' "${PREP_RUNS_JSON}" | jq -r "$4"
    ;;
  *) exit 1 ;;
esac
"#,
    )?;

    let run_meta =
        |event: &str, prep_runs_json: &str, fail_api: bool| -> Result<(Output, String)> {
            let output_file = root.join("github-output");
            fs::write(&output_file, "")?;
            let mut cmd = Command::new("bash");
            cmd.args(["-c", meta_script])
                .current_dir(&repo)
                .env("PATH", prepend_path(&bin)?)
                .env("EVENT", event)
                .env("REF_NAME", "v0.0.5-pre-alpha")
                .env("GITHUB_REPOSITORY", "vlie-dev/vlie")
                .env("GITHUB_OUTPUT", &output_file)
                .env("PREP_RUNS_JSON", prep_runs_json);
            if fail_api {
                cmd.env("GH_API_FAIL", "1");
            }
            let out = cmd.output()?;
            let outputs = fs::read_to_string(&output_file)?;
            Ok((out, outputs))
        };

    // Missing, wrong-commit, or non-success preparation stops before any build.
    for (label, runs) in [
        ("none", json!({"workflow_runs": []})),
        (
            "other-commit",
            json!({"workflow_runs": [{"id": 77, "head_sha": "deadbeef", "conclusion": "success"}]}),
        ),
        (
            "failed",
            json!({"workflow_runs": [{"id": 78, "head_sha": commit, "conclusion": "failure"}]}),
        ),
    ] {
        let (out, _) = run_meta("push", &runs.to_string(), false)?;
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!out.status.success(), "{label}: unexpectedly succeeded");
        assert!(
            combined.contains(".github/workflows/release-prepare.yml"),
            "{label}: {combined}"
        );
    }

    // An API error must propagate its own error instead of reporting a missing preparation.
    let (out, _) = run_meta("push", r#"{"workflow_runs":[]}"#, true)?;
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!out.status.success());
    assert!(combined.contains("HTTP 500"), "{combined}");
    assert!(
        !combined.contains("run Release preparation"),
        "API failure should not be masked as missing preparation: {combined}"
    );

    // Passing preparation on the exact commit unlocks the build and forwards its run ID,
    // even when dispatched from another branch pointing at that commit of `main`.
    let passing = json!({
        "workflow_runs": [{
            "id": 4242,
            "head_branch": "release/0.0.5",
            "head_sha": commit,
            "conclusion": "success"
        }]
    });
    let (out, outputs) = run_meta("push", &passing.to_string(), false)?;
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(outputs.contains("publish=true\n"), "{outputs}");
    assert!(outputs.contains("prep_run=4242\n"), "{outputs}");

    // Manual workflow_dispatch remains possible without preparation, and never publishes.
    let (out, outputs) = run_meta("workflow_dispatch", r#"{"workflow_runs":[]}"#, false)?;
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(outputs.contains("publish=false\n"), "{outputs}");
    Ok(())
}
