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
        "pgo:",
        "pgo-train",
        "llvm-tools",
        "install-bolt",
        "sign-macos",
        "secrets.",
        "codesign",
        "notarytool",
        "artifact-signing-action",
        "actions/attest",
        "gh release create",
        "release:publish",
        "cargo install",
    ] {
        assert!(
            !prepare.contains(forbidden),
            "release-prepare.yml must not contain {forbidden}"
        );
    }
    assert!(prepare.contains("workflow_dispatch:"));
    assert!(!prepare.contains("push:"));
    // `release.rs` tests what these commands refuse.
    assert!(jobs["meta"].contains("mise run release:check-prepare"));
    assert!(jobs["meta"].contains("mise run release:check-tools"));
    assert!(jobs["build"].contains("uses: ./.github/actions/setup-release-toolchain"));
    assert!(jobs["build"].contains("cargo build --locked -p vlie -p vlied -p vlie-xtask"));
    assert_eq!(jobs["build"].matches("- platform:").count(), 8);
    assert!(jobs["check-vscode"].contains("mise run //vscode:build"));
    let tasks: toml::Table = toml::from_str(&fs::read_to_string(
        repo_root()?.join("editors/vscode/mise.toml"),
    )?)?;
    let build = tasks["tasks"]["build"]["run"].to_string();
    for check in [
        "npm run -s check-package",
        "npm run -s settings -- --check",
        "npm run -s assets -- --check",
    ] {
        assert!(build.contains(check), "{check}: {build}");
    }
    assert!(jobs["packaging"].contains("uses: ./.github/workflows/release-package.yml"));
    assert!(jobs["verify-local-installers"].contains("installer-smoke --assets dist"));
    assert!(jobs["verify-local-installers"].contains("installer-smoke --assets /dist"));
    assert!(jobs["acceptance"].contains("uses: ./.github/workflows/release-acceptance.yml"));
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

    // Both `build` jobs share the exact same platforms, targets and runners, and
    // the toolchain action. Only the release names the JDKs of its training, and
    // the platforms that BOLT supports.
    let prepare_doc: Value = oneyaml::from_str(&prepare)?;
    let release_build_doc: Value = oneyaml::from_str(&release_build)?;
    let rows = |doc: &Value| -> Result<Vec<Value>> {
        let rows = doc["jobs"]["build"]["strategy"]["matrix"]["include"]
            .as_array()
            .context("the matrix")?;
        Ok(rows
            .iter()
            .cloned()
            .map(|mut row| {
                if let Some(row) = row.as_object_mut() {
                    row.remove("toolchain");
                    row.remove("bolt");
                }
                row
            })
            .collect())
    };
    assert_eq!(
        rows(&prepare_doc)?,
        rows(&release_build_doc)?,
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
        "release:check-prepare",
        "mise run //vscode:build",
        "installer-smoke --assets",
    ] {
        assert!(prepare.contains(prep_only), "prepare missing {prep_only}");
        assert!(
            !non_prepare.contains(prep_only),
            "release or packaging workflow must not repeat {prep_only}"
        );
    }

    // The final binaries come from other compiler passes than the debug ones, so
    // both stages use the assembled packages and editors.
    for text in [&prepare, &release_verify] {
        assert!(text.contains("uses: ./.github/workflows/release-acceptance.yml"));
    }

    // Release-only checks never appear in preparation or shared packaging.
    let release_stage =
        format!("{release_top}\n{release_build}\n{release_verify}\n{release_publish}");
    let non_release = format!("{prepare}\n{release_package}");
    for release_only in [
        "--profile dist",
        "mise run pgo:",
        "release-smoke",
        "mise run release:verify-archive",
        "tools/verify-release.sh",
        "uses: ./.github/workflows/first-use.yml",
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
        ("release-acceptance", &workflow("release-acceptance")?),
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

    let gate = parsed["jobs"]["meta"]["steps"]
        .as_array()
        .context("meta steps")?
        .iter()
        .find(|step| step["id"] == "version")
        .context("meta version step")?;
    assert_eq!(gate["run"], "mise run release:check-tag");
    assert_eq!(gate["env"]["GH_TOKEN"], "${{ github.token }}");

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
    fs::write(
        repo.join("Cargo.toml"),
        "[workspace]\n[workspace.package]\nversion = \"0.0.5-pre-alpha\"\n",
    )?;
    git(&["add", "."])?;
    git(&["commit", "-qm", "chore: release v0.0.5-pre-alpha"])?;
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
        bin.join("gh"),
        r#"#!/bin/sh
case "$*" in
  *git/ref/tags/v0.0.5-pre-alpha)
    echo "{\"object\": {\"type\": \"${TAG_TYPE:-tag}\", \"sha\": \"tagsha123\"}}" ;;
  *git/tags/tagsha123)
    echo "{\"tag\": \"${SIGNED_TAG:-v0.0.5-pre-alpha}\", \"object\": {\"type\": \"${SIGNED_TYPE:-commit}\", \"sha\": \"${SIGNED_COMMIT:-$(git rev-parse HEAD)}\"}, \"verification\": {\"verified\": ${TAG_VERIFIED:-true}}}" ;;
  *branch=main*) exit 1 ;;
  *actions/workflows/release-prepare.yml/runs*)
    if [ -n "${GH_API_FAIL:-}" ]; then
      echo "gh: Forbidden (HTTP 403)" >&2
      exit 1
    fi
    printf '%s\n' "$PREP_RUNS_JSON" ;;
  *) exit 1 ;;
esac
"#,
    )?;

    let check_tag = |event: &str, runs: &str, env: &[(&str, &str)]| -> Result<(Output, String)> {
        let output_file = root.join("github-output");
        fs::write(&output_file, "")?;
        let out = Command::new(crate::xtask())
            .args(["release", "check-tag"])
            .current_dir(&repo)
            .env("PATH", prepend_path(&bin)?)
            .env("GITHUB_EVENT_NAME", event)
            .env("GITHUB_REF_NAME", "v0.0.5-pre-alpha")
            .env("GITHUB_REPOSITORY", "vlie-dev/vlie")
            .env("GITHUB_OUTPUT", &output_file)
            .env("PREP_RUNS_JSON", runs)
            .envs(env.iter().copied())
            .output()?;
        Ok((out, fs::read_to_string(&output_file)?))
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
        let (out, _) = check_tag("push", &runs.to_string(), &[])?;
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
    let (out, _) = check_tag("push", r#"{"workflow_runs":[]}"#, &[("GH_API_FAIL", "1")])?;
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!out.status.success());
    assert!(combined.contains("HTTP 403"), "{combined}");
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
    let (out, outputs) = check_tag("push", &passing.to_string(), &[])?;
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(outputs.contains("publish=true\n"), "{outputs}");
    assert!(outputs.contains("prep_run=4242\n"), "{outputs}");

    // A tag builds without PGO and BOLT, also when something asks for them.
    let asked = [("PGO", "true"), ("BOLT", "true"), ("MEASURE", "true")];
    let empty = asked.map(|(name, _)| (name, ""));
    for env in [&asked, &empty] {
        let (out, outputs) = check_tag("push", &passing.to_string(), env)?;
        assert!(out.status.success(), "{out:?}");
        assert!(outputs.contains("pgo=false\nbolt=false\n"), "{outputs}");
    }

    // The tag must be annotated and signed, name the version, and be on `main`.
    for (env, message) in [
        (("TAG_TYPE", "commit"), "must be an annotated, signed tag"),
        (("TAG_VERIFIED", "false"), "has no verified signature"),
        (("SIGNED_TAG", "v0.0.4"), "signed as tag 'v0.0.4'"),
        (("SIGNED_TYPE", "tag"), "of type 'tag'"),
        (
            ("SIGNED_COMMIT", "deadbeef"),
            "the tag of commit 'deadbeef'",
        ),
        (
            ("GITHUB_REF_NAME", "v0.0.6"),
            "doesn't name the workspace version",
        ),
    ] {
        let (out, outputs) = check_tag("push", &passing.to_string(), &[env])?;
        assert_eq!(out.status.code(), Some(1), "{message}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(message), "{message}: {stderr}");
        assert_eq!(outputs, "");
    }

    // Manual workflow_dispatch remains possible without preparation, and never publishes.
    let (out, outputs) = check_tag("workflow_dispatch", r#"{"workflow_runs":[]}"#, &[])?;
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(outputs.contains("publish=false\n"), "{outputs}");

    // It has the passes that it asks for. The inputs are empty on a tag.
    for (pgo, bolt) in [
        ("", ""),
        ("false", "false"),
        ("false", "true"),
        ("true", "false"),
        ("true", "true"),
    ] {
        let asked = [("PGO", pgo), ("BOLT", bolt)];
        let (out, outputs) = check_tag("workflow_dispatch", "", &asked)?;
        assert!(out.status.success(), "{out:?}");
        let expected = format!("pgo={}\nbolt={}\n", pgo == "true", bolt == "true");
        assert!(outputs.contains(&expected), "{outputs}");
        // Without a pass there is nothing to compare with the plain build.
        let measured = [asked[0], asked[1], ("MEASURE", "true")];
        let (out, outputs) = check_tag("workflow_dispatch", "", &measured)?;
        let any = pgo == "true" || bolt == "true";
        assert_eq!(out.status.success(), any, "{out:?}");
        assert_eq!(outputs.is_empty(), !any, "{outputs}");
    }

    git(&["commit", "--allow-empty", "-qm", "fix(cli): not on main"])?;
    let (out, _) = check_tag("push", &passing.to_string(), &[])?;
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("a release needs a commit of main"));
    Ok(())
}
