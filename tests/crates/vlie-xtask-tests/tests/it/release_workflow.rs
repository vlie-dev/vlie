// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression checks for the release workflow scripts and job wiring.

#![cfg(unix)]

use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::process::{Command, Output};

use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::support::{
    prepend_path, release_workflows, repo_root, sha256_hex, tools_dir, workflow, workflow_jobs,
    write_cargo_xtask, write_tar_gz,
};
use vlie_test_support::write_executable;

// --- ReleaseAcceptance workflow tests ---

#[test]
fn release_acceptance_assembled_artifacts_and_acceptance_gate_publication() -> Result<()> {
    let shared = workflow("release-acceptance")?;
    let shared_jobs = workflow_jobs(&shared)?;
    let editors = shared_jobs["editors"];
    assert!(editors.contains("release-acceptance dist \"$VERSION\""));
    assert!(editors.contains("artifact: xtask-linux-x64-glibc"));
    assert!(editors.contains("name: ${{ inputs.artifact }}"));
    assert!(!shared.contains("cargo build"));

    // The debug pairs of the preparation and the final pairs of the release
    // pass the same jobs.
    let prepare = workflow("release-prepare")?;
    let prepare_jobs = workflow_jobs(&prepare)?;
    let release = release_workflows()?;
    let jobs = workflow_jobs(&release)?;
    for (stage, artifact) in [
        (&prepare_jobs, "needs.packaging.outputs.artifact"),
        (&jobs, "inputs.artifact"),
    ] {
        let acceptance = stage["acceptance"];
        assert!(acceptance.contains("uses: ./.github/workflows/release-acceptance.yml"));
        assert!(acceptance.contains(&format!("artifact: ${{{{ {artifact} }}}}")));
    }
    assert!(prepare_jobs["acceptance"].contains("needs: [meta, packaging]"));
    assert!(prepare_jobs["meta"].contains("mise run release:check-prepare"));

    assert!(jobs["first-use"].contains("needs: [verify]"));
    assert!(jobs["first-use"].contains("uses: ./.github/workflows/first-use.yml"));
    assert!(jobs["first-use"].contains("distribution: ${{ inputs.artifact }}"));
    assert!(jobs["first-use"].contains("checks-only: true"));
    assert!(jobs["publish"].contains("needs: [meta, packaging, verify, report]"));
    assert!(jobs["publish"].contains("preparation_run: ${{ needs.meta.outputs.prep_run }}"));
    assert!(jobs["release"].contains("needs: [draft, verify-installers]"));
    assert!(jobs["draft"].contains("PREP_RUN_ID: ${{ inputs.preparation_run }}"));
    Ok(())
}

/// `setup-editor` installs the editor that the job names, at the version of the
/// editor's own `mise.toml`, and touches no cache.
#[test]
fn a_release_takes_its_editors_from_their_pins() -> Result<()> {
    let version = regex::Regex::new(r"\b(?:neovim|vim)@")?;
    for (name, job, editor) in [
        ("release-acceptance", "editors", "neovim"),
        ("release-publish", "npm-coc-vlie", "vim"),
    ] {
        let text = workflow(name)?;
        assert!(!version.is_match(&text), "{name}.yml names a version");
        let parsed: Value = oneyaml::from_str(&text)?;
        let steps = parsed["jobs"][job]["steps"].as_array().context("steps")?;
        let setups: Vec<_> = steps
            .iter()
            .filter(|step| step["uses"] == "./.github/actions/setup-editor")
            .map(|step| &step["with"])
            .collect();
        // Without `release`, that is the oldest pinned one.
        assert_eq!(
            setups,
            [&json!({"editor": editor, "cache": false})],
            "{name}"
        );
    }
    Ok(())
}

/// A job of a release that has an `xtask` to download doesn't compile one, and
/// none reads a cache, which a run of another branch could have filled.
#[test]
fn only_the_first_job_and_the_native_builds_compile() -> Result<()> {
    let compiles = regex::Regex::new(r"\bcargo (?:--locked )?(?:build|run|test|check|xtask)\b")?;
    let mut compiling = Vec::new();
    for name in [
        "release-prepare",
        "release-acceptance",
        "release",
        "release-build",
        "release-package",
        "release-verify",
        "release-publish",
    ] {
        let text = workflow(name)?;
        for cache in ["setup-xtask", "actions/cache", "rust-cache"] {
            assert!(!text.contains(cache), "{name}.yml uses {cache}");
        }
        let parsed: Value = oneyaml::from_str(&text)?;
        let jobs = parsed["jobs"].as_object().context("jobs")?.values();
        for step in jobs.flat_map(|job| job["steps"].as_array().into_iter().flatten()) {
            if step["uses"] == "./.github/actions/setup-editor" {
                assert_eq!(step["with"]["cache"], false, "{name}.yml: {step}");
            }
        }
        for (job, body) in workflow_jobs(&text)? {
            if compiles.is_match(body) {
                compiling.push(format!("{name}/{job}"));
            }
        }
    }
    assert_eq!(
        compiling,
        [
            "release-prepare/build",
            "release-prepare/meta",
            "release/meta",
            "release/verify-cargo-install",
            "release-build/build",
        ]
    );
    Ok(())
}

/// The signing secrets of Apple are out of reach of the build scripts and of
/// the training projects.
#[test]
fn the_apple_secrets_are_read_by_the_signing_step_alone() -> Result<()> {
    let build = workflow("release-build")?;
    let parsed: Value = oneyaml::from_str(&build)?;
    let mut readers = Vec::new();
    for (name, job) in parsed["jobs"].as_object().context("jobs")? {
        for (index, step) in job["steps"].as_array().context("steps")?.iter().enumerate() {
            if step.to_string().contains("secrets.APPLE_") {
                readers.push((name.as_str(), index, step));
            }
        }
        let mut job = job.clone();
        job["steps"] = Value::Null;
        assert!(!job.to_string().contains("secrets."), "{name}");
    }
    let [(job, _, step)] = readers[..] else {
        panic!("{} steps read the secrets", readers.len());
    };
    assert_eq!(job, "sign-macos");
    assert_eq!(
        step["run"],
        "mise run release:sign-macos \"$PLATFORM\" handoff"
    );
    for secret in [
        "APPLE_CERTIFICATE_P12",
        "APPLE_CERTIFICATE_PASSWORD",
        "APPLE_TEAM_ID",
        "APPLE_ID",
        "APPLE_APP_PASSWORD",
    ] {
        assert_eq!(step["env"][secret], format!("${{{{ secrets.{secret} }}}}"));
    }
    let jobs = workflow_jobs(&build)?;
    let sign = jobs["sign-macos"];
    assert!(sign.contains("needs: [build]"));
    for needle in ["cargo", "pgo:", "rustup"] {
        assert!(!sign.contains(needle), "sign-macos runs {needle}");
    }
    // Both executables start after they were rewritten (REQ-9962).
    let signed = sign
        .find("release:sign-macos")
        .context("the signing step")?;
    for check in [
        "release-smoke handoff/vlie",
        "release:verify-pair handoff/vlie",
    ] {
        assert!(sign.find(check).context(check)? > signed);
    }
    Ok(())
}

/// The report judges the runs, so it is written after a failure too, and it
/// comes before the publication. The first job builds the `xtask` that writes
/// it, and hands it on before a check of its own can fail. Without that build
/// the report fails and says so.
#[test]
fn each_stage_ends_with_a_report() -> Result<()> {
    for (name, stage) in [("release-prepare", "prepare"), ("release", "release")] {
        let parsed: Value = oneyaml::from_str(&workflow(name)?)?;
        let report = &parsed["jobs"]["report"];
        assert_eq!(report["if"], "${{ !cancelled() }}");
        let meta = &parsed["jobs"]["meta"];
        assert_eq!(meta["outputs"]["xtask"], "${{ steps.xtask.outcome }}");
        let steps = meta["steps"].as_array().context("steps")?;
        let build = steps
            .iter()
            .position(|step| step["name"] == "Build xtask")
            .context("the build of xtask")?;
        assert_eq!(steps[build + 1]["id"], "xtask", "{name}");
        assert_eq!(steps[build + 1]["with"]["name"], "xtask-tools", "{name}");
        let is_check = |step: &Value| step["run"].to_string().contains("release:check-");
        assert!(!steps[..build].iter().any(is_check), "{name}");
        assert!(steps[build..].iter().any(is_check), "{name}");
        let first = &report["steps"][0];
        assert_eq!(first["if"], "${{ needs.meta.outputs.xtask != 'success' }}");
        assert!(first["run"].to_string().contains("exit 1"), "{name}");
        let mut needed: Vec<_> = report["needs"]
            .as_array()
            .context("needs")?
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let mut others: Vec<_> = parsed["jobs"]
            .as_object()
            .context("jobs")?
            .keys()
            .map(String::as_str)
            .filter(|job| !["report", "publish"].contains(job))
            .collect();
        needed.sort_unstable();
        others.sort_unstable();
        assert_eq!(needed, others, "{name}");
        let command = format!("mise run release:report --stage {stage} ");
        assert!(report["steps"].to_string().contains(&command), "{name}");
    }
    Ok(())
}

/// A release that isn't ready has a report too. No other job ran then, and none
/// of their artifacts is missing.
#[test]
fn a_rejected_release_still_has_a_report() -> Result<()> {
    for (name, stage) in [("release-prepare", "prepare"), ("release", "release")] {
        let parsed: Value = oneyaml::from_str(&workflow(name)?)?;
        let jobs = parsed["jobs"]["report"]["needs"]
            .as_array()
            .context("needs")?;
        let needs: serde_json::Map<String, Value> = jobs
            .iter()
            .filter_map(Value::as_str)
            .map(|job| {
                let result = if job == "meta" { "failure" } else { "skipped" };
                (job.to_owned(), json!({"result": result, "outputs": {}}))
            })
            .collect();
        let directory = tempfile::tempdir()?;
        let artifacts = directory.path().join("artifacts");
        let out = directory.path().join("report");
        fs::create_dir(&artifacts)?;
        let output = Command::new(crate::xtask())
            .args(["release", "report", "--stage", stage, "--artifacts"])
            .arg(&artifacts)
            .arg("--out")
            .arg(&out)
            .env("NEEDS_JSON", Value::Object(needs).to_string())
            .env_remove("GITHUB_STEP_SUMMARY")
            .output()?;
        assert_eq!(output.status.code(), Some(1), "{name}");
        let report: Value = serde_json::from_slice(&fs::read(out.join("report.json"))?)?;
        assert_eq!(report["schema_version"], 1);
        assert_eq!(report["status"], "fail");
        let findings = json!([
            {"severity": "fail", "section": "jobs", "message": "meta ended with failure"}
        ]);
        assert_eq!(report["findings"], findings, "{name}");
        for file in ["summary.md", "perf-snapshot.json"] {
            assert!(out.join(file).is_file(), "{name}: {file}");
        }
    }
    Ok(())
}

#[test]
fn the_user_guide_publishes_after_the_github_release() -> Result<()> {
    let workflow = release_workflows()?;
    let jobs = workflow_jobs(&workflow)?;
    let site = jobs["site"];
    assert!(site.contains("needs: [release]"));
    assert!(site.contains("if: vars.PUBLISH_SITE == 'true'"));
    assert!(site.contains("mise run guide-links"));
    assert!(site.contains("path: target/guide"));
    assert!(site.contains("actions/deploy-pages@"));
    assert!(jobs["publish"].contains("pages: write"));
    Ok(())
}

#[test]
fn workspace_declares_and_inherits_rust_version_and_checks_msrv_in_ci() -> Result<()> {
    let root = repo_root()?;
    let workspace_toml = fs::read_to_string(root.join("Cargo.toml"))?;
    let ws_pkg = workspace_toml
        .split("[workspace.package]")
        .nth(1)
        .and_then(|rest| rest.split("\n[").next())
        .unwrap_or_default();
    assert!(
        ws_pkg.contains("rust-version = \""),
        "root Cargo.toml [workspace.package] must declare rust-version"
    );
    assert!(
        ws_pkg.contains("publish = false"),
        "workspace must keep publish = false"
    );
    assert!(
        workspace_toml.contains("rust-version.workspace = true"),
        "root vlie package must inherit rust-version"
    );
    for entry in fs::read_dir(root.join("crates"))? {
        let manifest = entry?.path().join("Cargo.toml");
        if manifest.is_file() {
            let text = fs::read_to_string(&manifest)?;
            assert!(
                text.contains("rust-version.workspace = true"),
                "{} must inherit rust-version.workspace = true",
                manifest.display()
            );
        }
    }

    let code_checks = fs::read_to_string(root.join(".github/workflows/code-checks.yml"))?;
    let ci_jobs = workflow_jobs(&code_checks)?;
    let msrv = ci_jobs["msrv"];
    assert!(msrv.contains("rust-version = "));
    assert!(msrv.contains("rustup toolchain install \"$msrv\""));
    assert!(msrv.contains("RUSTUP_TOOLCHAIN=$msrv"));
    assert!(msrv.contains("cargo build --locked -p vlie -p vlied"));
    Ok(())
}

#[test]
fn release_verification_checks_cargo_install_on_linux_macos_and_windows() -> Result<()> {
    let workflow = release_workflows()?;
    let jobs = workflow_jobs(&workflow)?;
    let job = jobs["verify-cargo-install"];
    for runner in ["ubuntu-24.04", "macos-15", "windows-2025"] {
        assert!(job.contains(runner), "missing runner {runner}");
    }
    assert!(job.contains("cargo install --locked --git"));
    assert!(job.contains("--tag \"$TAG\""));
    assert!(job.contains("--rev \"$COMMIT\""));
    assert!(job.contains("--root \"$root\" vlie vlied"));
    assert!(job.contains("mise run release:verify-pair"));
    // The oldest Rust that the workspace supports builds it.
    assert!(job.contains("s/^rust-version = "));
    assert!(job.contains("RUSTUP_TOOLCHAIN=$rust"));
    // It fails beside the builds, and the report then stops the publication.
    assert!(job.contains("needs: meta\n"));
    let release: Value = oneyaml::from_str(&self::workflow("release")?)?;
    let needs = |job: &str| release["jobs"][job]["needs"].to_string();
    assert!(needs("report").contains("\"verify-cargo-install\""));
    assert!(needs("publish").contains("\"report\""));
    Ok(())
}

#[test]
fn release_acceptance_maven_model_cache_retries_using_the_mirror() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let project = root.join("maven");
    fs::create_dir(&project)?;
    let bin = root.join("bin");
    fs::create_dir(&bin)?;
    let log = root.join("mvn.log");
    let count = root.join("mvn.count");
    let captured = root.join("captured-settings.xml");

    let mvn = bin.join("mvn");
    write_executable(
        &mvn,
        format!(
            r#"#!/bin/sh
set -eu
n=0
if [ -f "{count}" ]; then n=$(cat "{count}"); fi
n=$((n + 1))
echo "$n" > "{count}"
printf '%s\n' "$*" >> "{log}"
prev=""
for arg in "$@"; do
    if [ "$prev" = "-s" ]; then
        cp "$arg" "{captured}"
    fi
    prev="$arg"
done
if [ "$n" -eq 1 ]; then
    exit 1
fi
exit 0
"#,
            count = count.display(),
            log = log.display(),
            captured = captured.display(),
        ),
    )?;

    let out = Command::new(crate::xtask())
        .args(["editor-test", "prepare-e2e", "--model-project"])
        .arg(&project)
        .env("PATH", prepend_path(&bin)?)
        .output()?;
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let settings = fs::read_to_string(&captured)?;
    assert!(
        settings.contains("maven-central.storage-download.googleapis.com"),
        "{settings}"
    );
    let calls: Vec<String> = fs::read_to_string(&log)?
        .lines()
        .map(ToOwned::to_owned)
        .collect();
    let goals = "help:effective-pom process-test-sources -Dmaven.main.skip=true dependency:tree dependency:list";
    assert_eq!(calls.len(), 3, "{calls:?}");
    assert_eq!(calls[0], format!("-B {goals}"));
    assert!(
        calls[1].starts_with("-B -s ")
            && calls[1].contains("mirror-settings.xml -U ")
            && calls[1].ends_with(goals),
        "{}",
        calls[1]
    );
    assert_eq!(calls[2], format!("-B -o {goals}"));
    Ok(())
}

// --- ServerPairVerification ---

/// Runs `release verify-pair` on two stand-ins.
fn verify_pair(client: &str, engine: &str) -> Result<Output> {
    let dir = tempfile::tempdir()?;
    let paths = [("vlie.exe", client), ("vlied.exe", engine)]
        .map(|(name, body)| (dir.path().join(name), body));
    for (path, body) in &paths {
        write_executable(path, format!("#!/bin/sh\n{body}\n"))?;
    }
    Ok(Command::new(crate::xtask())
        .args(["release", "verify-pair"])
        .args(paths.map(|(path, _)| path))
        .arg("1.2.3")
        .output()?)
}

#[test]
fn release_server_pair_accepts_matching_build_ids_from_native_windows_tools() -> Result<()> {
    let client = r#"if [ "$2" = "--json" ]; then
  printf '{"build_id":"fixture-build"}\r\n'
else
  printf 'vlie 1.2.3\r\n'
fi"#;
    let result = verify_pair(client, r"printf 'fixture-build\r\n'")?;
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{stderr}");

    let no_id = client.replace("build_id", "other");
    let long_only = format!("test \"$1\" = version || exit 2\n{client}");
    for (client, engine, message) in [
        (client, "echo another-build", "expected 'fixture-build'"),
        (client, "exit 2", "vlied --build-id failed"),
        (no_id.as_str(), "echo fixture-build", "reported no build ID"),
        (
            long_only.as_str(),
            "echo fixture-build",
            "vlie --version failed",
        ),
        ("echo 'vlie 9.9.9'", "echo b", "printed 'vlie 9.9.9'"),
    ] {
        let result = verify_pair(client, engine)?;
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.code(), Some(1), "{message}");
        assert!(stderr.contains("::error::"), "{stderr}");
        assert!(stderr.contains(message), "{message}: {stderr}");
    }
    Ok(())
}

// --- MacosVerification ---

const MACOS_SIGNATURE: &str = "\
CodeDirectory v=20500 size=1 flags=0x10000(runtime) hashes=1+0 location=embedded\n\
Authority=Developer ID Application: Example (TEAM123456)\n\
Timestamp=22 Dec 2026 at 12:00:00\n\
TeamIdentifier=TEAM123456\n";

const MACOS_CLIENT: &str = r#"if [ "$2" = "--json" ]; then
  echo '{"build_id":"fixture-build"}'
else
  echo 'vlie 1.2.3'
fi"#;

/// A stand-in client that answers the smoke test after the version.
fn macos_client(version: &str) -> String {
    format!(
        "if [ \"$1\" = version ] || [ \"$1\" = --version ]; then\n{version}\nexit\nfi\nVLIE_TEST_STUB_MODE=smoke exec '{}' \"$@\"",
        crate::test_stub().display()
    )
}

fn run_macos_verify(
    status_arg: Option<&str>,
    version: &str,
    engine: &str,
    checksum: Option<&str>,
    extra_env: &[(&str, &str)],
) -> Result<Output> {
    run_macos_verifier(true, status_arg, version, engine, checksum, extra_env)
}

/// Runs `tools/verify-macos-release.sh` with stand-ins for the tools of macOS.
/// `prebuilt` names xtask in `VLIE_XTASK`, and otherwise a `cargo` answers.
fn run_macos_verifier(
    prebuilt: bool,
    status_arg: Option<&str>,
    version: &str,
    engine: &str,
    checksum: Option<&str>,
    extra_env: &[(&str, &str)],
) -> Result<Output> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let stubs = [
        ("uname", r#"echo "${STUB_ARCH:-arm64}""#),
        ("sw_vers", "echo 15.0"),
        ("xattr", "exit 0"),
        (
            "lipo",
            r#"case "$2" in */vlied) echo "${STUB_FILE_ARCH:-arm64}" ;; *) echo arm64 ;; esac"#,
        ),
        (
            "codesign",
            r#"
case "$*" in
  *--display*) printf '%s' "$STUB_SIGNATURE" >&2 ;;
  *--test-requirement*)
    case "$*" in */vlied) [ "${STUB_FAIL:-}" != engine_notarization ] || exit 1 ;; esac
    case "$*" in *--check-notarization*) ;; *) exit 1 ;; esac
    [ "${STUB_FAIL:-}" != notarization ] ;;
  *) [ "${STUB_FAIL:-}" != signature ] ;;
esac"#,
        ),
    ];
    for (name, body) in stubs {
        let stub = root.join(name);
        write_executable(&stub, format!("#!/bin/sh\n{body}\n"))?;
    }

    let archive = root.join("vlie-1.2.3-darwin-arm64.tar.gz");
    let vlie_body = format!("#!/bin/sh\n{}\n", macos_client(version));
    let vlied_body = format!("#!/bin/sh\n{engine}\n");
    write_tar_gz(
        &archive,
        &[
            ("LICENSE", b"license", 0o644),
            ("THIRD-PARTY-NOTICES.txt", b"notices", 0o644),
            ("vlie", vlie_body.as_bytes(), 0o755),
            ("vlied", vlied_body.as_bytes(), 0o755),
        ],
    )?;
    let digest = match checksum {
        Some(c) => c.to_owned(),
        None => sha256_hex(&archive)?,
    };
    fs::write(
        root.join("SHA256SUMS"),
        format!("{digest}  vlie-1.2.3-darwin-arm64.tar.gz\n"),
    )?;

    let mut cmd = Command::new("bash");
    cmd.arg(tools_dir()?.join("verify-macos-release.sh"))
        .args([".", "1.2.3", "darwin-arm64"])
        .args(status_arg)
        .current_dir(root)
        .env("STUB_SIGNATURE", MACOS_SIGNATURE)
        .env("SMOKE_FAILURE", "")
        .env("VLIE_NO_DAEMON", "1");
    if prebuilt {
        cmd.env("VLIE_XTASK", crate::xtask());
    } else {
        write_cargo_xtask(root)?;
        cmd.env_remove("VLIE_XTASK");
    }
    cmd.env("PATH", prepend_path(root)?);
    for &(k, v) in extra_env {
        cmd.env(k, v);
    }
    Ok(cmd.output()?)
}

#[test]
fn release_macos_script_builds_xtask_when_none_is_named() -> Result<()> {
    let result = run_macos_verifier(false, None, MACOS_CLIENT, "echo fixture-build", None, &[])?;
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{stderr}");
    let usage = Command::new("bash")
        .arg(tools_dir()?.join("verify-macos-release.sh"))
        .arg("downloads")
        .output()?;
    assert_eq!(usage.status.code(), Some(2));
    Ok(())
}

#[test]
fn release_macos_accepts_a_signed_and_notarized_binary() -> Result<()> {
    let result = run_macos_verify(None, MACOS_CLIENT, "echo fixture-build", None, &[])?;
    let stdout = String::from_utf8_lossy(&result.stdout);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{stdout}{stderr}");
    assert!(
        stdout
            .lines()
            .last()
            .unwrap()
            .contains("darwin-arm64 verified on arm64")
    );
    Ok(())
}

#[test]
fn release_macos_reports_every_failed_check() -> Result<()> {
    let bad_checksum = "0".repeat(64);
    let no_runtime = MACOS_SIGNATURE.replace("(runtime)", "(none)");
    let wrong_auth = MACOS_SIGNATURE.replace("Developer ID Application", "Apple Development");
    let no_ts = MACOS_SIGNATURE.replace("Timestamp=", "Signed=");
    type EnvPair<'a> = (&'a str, &'a str);
    let cases: &[(&str, &str, Option<&str>, &[EnvPair<'_>])] = &[
        (
            "does not match SHA256SUMS",
            MACOS_CLIENT,
            Some(&bad_checksum),
            &[],
        ),
        (
            "can't run a darwin-arm64 binary",
            MACOS_CLIENT,
            None,
            &[("STUB_ARCH", "x86_64")],
        ),
        (
            "the check of the signature failed",
            MACOS_CLIENT,
            None,
            &[("STUB_FAIL", "signature")],
        ),
        (
            "hardened runtime flag",
            MACOS_CLIENT,
            None,
            &[("STUB_SIGNATURE", &no_runtime)],
        ),
        (
            "not signed by a Developer ID",
            MACOS_CLIENT,
            None,
            &[("STUB_SIGNATURE", &wrong_auth)],
        ),
        (
            "no secure timestamp",
            MACOS_CLIENT,
            None,
            &[("STUB_SIGNATURE", &no_ts)],
        ),
        (
            "has not notarized",
            MACOS_CLIENT,
            None,
            &[("STUB_FAIL", "notarization")],
        ),
        (
            "release smoke test failed",
            MACOS_CLIENT,
            None,
            &[("SMOKE_FAILURE", "missing-cli")],
        ),
        ("printed 'vlie 9.9.9'", "echo 'vlie 9.9.9'", None, &[]),
        ("vlie version failed", "exit 2", None, &[]),
    ];
    for &(message, binary, checksum, env_vars) in cases {
        let result = run_macos_verify(None, binary, "echo fixture-build", checksum, env_vars)?;
        let output = format!(
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(result.status.code(), Some(1), "{message}: {output}");
        assert!(output.contains("::error::"), "{message}: {output}");
        assert!(output.contains(message), "{message}: {output}");
    }
    Ok(())
}

#[test]
fn release_macos_rejects_an_engine_with_wrong_build_arch_or_notarization() -> Result<()> {
    type EnvPair<'a> = (&'a str, &'a str);
    let cases: &[(&str, &str, &[EnvPair<'_>])] = &[
        ("expected 'fixture-build'", "echo incompatible-build", &[]),
        (
            "vlied is built for x86_64, not for arm64",
            "echo fixture-build",
            &[("STUB_FILE_ARCH", "x86_64")],
        ),
        (
            "Apple has not notarized the binary",
            "echo fixture-build",
            &[("STUB_FAIL", "engine_notarization")],
        ),
    ];
    for &(message, engine, env_vars) in cases {
        let result = run_macos_verify(None, MACOS_CLIENT, engine, None, env_vars)?;
        let output = format!(
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(result.status.code(), Some(1), "{message}: {output}");
        assert!(output.contains(message), "{message}: {output}");
    }
    Ok(())
}

#[test]
fn release_macos_checks_an_unsigned_binary_without_claiming_it_verified() -> Result<()> {
    let result = run_macos_verify(
        Some("unsigned"),
        MACOS_CLIENT,
        "echo fixture-build",
        None,
        &[("STUB_FAIL", "signature")],
    )?;
    let stdout = String::from_utf8_lossy(&result.stdout);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{stdout}{stderr}");
    assert!(
        stdout
            .lines()
            .last()
            .unwrap()
            .contains("darwin-arm64 not verified")
    );
    let bad_checksum = "0".repeat(64);
    assert_eq!(
        run_macos_verify(
            Some("unsigned"),
            MACOS_CLIENT,
            "echo fixture-build",
            Some(&bad_checksum),
            &[],
        )?
        .status
        .code(),
        Some(1)
    );
    assert_eq!(
        run_macos_verify(Some("unsigned"), "exit 3", "echo fixture-build", None, &[])?
            .status
            .code(),
        Some(1)
    );
    assert_eq!(
        run_macos_verify(
            Some("unsigned"),
            MACOS_CLIENT,
            "echo fixture-build",
            None,
            &[("SMOKE_FAILURE", "missing-cli")],
        )?
        .status
        .code(),
        Some(1)
    );
    assert_eq!(
        run_macos_verify(Some("null"), MACOS_CLIENT, "echo fixture-build", None, &[])?
            .status
            .code(),
        Some(1)
    );
    Ok(())
}

#[test]
fn linux_packages_are_built_checksummed_attested_and_verified_before_publication() -> Result<()> {
    let release = release_workflows()?;
    let jobs = workflow_jobs(&release)?;
    let build = jobs["linux-packages"];
    assert!(build.contains("needs: [checksums]"));
    assert!(build.contains("name: server-archives"));
    assert!(build.contains("mise run release:package-linux \"$VERSION\""));
    assert!(!build.contains("cargo build"));
    assert!(jobs["bundle"].contains("needs: [checksums, vscode, linux-packages]"));
    assert!(jobs["bundle"].contains("name: linux-packages\n"));
    assert!(jobs["bundle"].contains("mise run release:bundle dist \"$VERSION\""));
    for format in ["deb", "rpm"] {
        assert!(jobs["sbom"].contains(&format!("${{{{ matrix.target }}}}.{format}\n")));
    }
    // Both stages call this workflow.
    let acceptance = workflow("release-acceptance")?;
    let verify = workflow_jobs(&acceptance)?["linux-packages"];
    assert!(verify.contains("{ arch: x64, runner: ubuntu-24.04 }"));
    assert!(verify.contains("{ arch: arm64, runner: ubuntu-24.04-arm }"));
    assert!(verify.contains("mise run release:verify-linux-packages \"$ARCH\" \"$VERSION\" dist"));
    assert!(verify.contains("artifact: xtask-linux-${{ matrix.arch }}-glibc"));
    Ok(())
}

// --- VerifyRelease ---

fn on_path(name: &str) -> Result<PathBuf> {
    let path = std::env::var_os("PATH").context("PATH is set")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
        .with_context(|| format!("{name} is not on PATH"))
}

struct VerifyReleaseFixture {
    _tmp: tempfile::TempDir,
    assets: PathBuf,
    bin: PathBuf,
    log: PathBuf,
}

impl VerifyReleaseFixture {
    fn new() -> Result<Self> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let assets = root.join("assets");
        let bin = root.join("bin");
        fs::create_dir(&assets)?;
        fs::create_dir(&bin)?;
        let log = root.join("gh.log");

        let platforms = [
            "linux-x64-glibc",
            "linux-arm64-glibc",
            "linux-x64-musl",
            "linux-arm64-musl",
            "darwin-x64",
            "darwin-arm64",
            "win32-x64",
            "win32-arm64",
        ];
        let targets = [
            "linux-x64",
            "linux-arm64",
            "alpine-x64",
            "alpine-arm64",
            "darwin-x64",
            "darwin-arm64",
            "win32-x64",
            "win32-arm64",
        ];
        let mut names = Vec::new();
        for p in platforms {
            let ext = if p.starts_with("win32") {
                "zip"
            } else {
                "tar.gz"
            };
            names.push(format!("vlie-0.0.2-{p}.{ext}"));
            names.push(format!("vlie-0.0.2-{p}.cdx.json"));
        }
        for t in targets {
            names.push(format!("vlie-0.0.2-{t}.vsix"));
            names.push(format!("vlie-0.0.2-{t}.vsix.cdx.json"));
        }
        for t in ["linux-x64", "linux-arm64"] {
            names.push(format!("vlie-0.0.2-{t}.deb"));
            names.push(format!("vlie-0.0.2-{t}.rpm"));
        }
        for name in &names {
            fs::write(assets.join(name), json!({"asset": name}).to_string())?;
        }
        let mut sums = String::new();
        for name in names.iter().filter(|n| !n.ends_with(".json")) {
            let digest = sha256_hex(&assets.join(name))?;
            let _ = writeln!(sums, "{digest}  {name}");
        }
        fs::write(assets.join("SHA256SUMS"), sums)?;

        let gh = bin.join("gh");
        write_executable(
            &gh,
            r#"#!/usr/bin/env bash
echo "$*" >> "$GH_LOG"
if [[ "$*" == *--predicate-type* ]]; then
  if [ -n "${GH_SBOM_MISMATCH:-}" ]; then echo '[{"verificationResult":{"statement":{"predicate":{"x":1}}}}]'; exit 0; fi
  asset=$3; sbom="$asset.cdx.json"
  case "$asset" in
    *.vsix) ;;
    *.deb | *.rpm) sbom="${asset%.*}-glibc.cdx.json" ;;
    *) sbom="${asset%.tar.gz}"; sbom="${sbom%.zip}.cdx.json" ;;
  esac
  printf '[{"verificationResult":{"statement":{"predicate":%s}}}]' "$(cat "$sbom")"
  exit 0
fi
if [ -n "${GH_FAIL_ON:-}" ] && [[ "$3" == *"$GH_FAIL_ON"* ]]; then exit 1; fi
"#,
        )?;

        Ok(Self {
            _tmp: tmp,
            assets,
            bin,
            log,
        })
    }

    fn run(&self, ref_name: &str, extra_env: &[(&str, &str)]) -> Result<Output> {
        let mut cmd = Command::new(tools_dir()?.join("verify-release.sh"));
        cmd.arg(ref_name)
            .arg(&self.assets)
            .arg("vlie-dev/vlie")
            .env("PATH", prepend_path(&self.bin)?)
            .env("GH_LOG", &self.log);
        for &(k, v) in extra_env {
            cmd.env(k, v);
        }
        Ok(cmd.output()?)
    }
}

#[test]
fn release_verify_accepts_complete_attested_release_and_pins_ref() -> Result<()> {
    let f = VerifyReleaseFixture::new()?;
    let res = f.run("v0.0.2", &[])?;
    assert!(
        res.status.success(),
        "{}",
        String::from_utf8_lossy(&res.stderr)
    );
    let stdout = String::from_utf8_lossy(&res.stdout);
    assert_eq!(stdout.matches("verified ").count(), 20);
    assert!(stdout.contains("verified vlie-0.0.2-linux-arm64.rpm"));
    let log = fs::read_to_string(&f.log)?;
    assert!(log.contains("--source-ref refs/tags/v0.0.2"));
    assert!(log.contains("--signer-workflow vlie-dev/vlie/.github/workflows/release.yml"));
    Ok(())
}

#[test]
fn release_verify_uses_full_ref_as_given() -> Result<()> {
    let f = VerifyReleaseFixture::new()?;
    let res = f.run("refs/heads/work", &[])?;
    assert!(
        res.status.success(),
        "{}",
        String::from_utf8_lossy(&res.stderr)
    );
    let log = fs::read_to_string(&f.log)?;
    assert!(log.contains("--source-ref refs/heads/work"));
    Ok(())
}

#[test]
fn release_verify_rejects_tampered_missing_mismatched_and_wrong_count_assets() -> Result<()> {
    // Changed asset
    {
        let f = VerifyReleaseFixture::new()?;
        fs::write(f.assets.join("vlie-0.0.2-darwin-x64.vsix"), "tampered")?;
        assert!(!f.run("v0.0.2", &[])?.status.success());
    }
    // Missing attestation
    {
        let f = VerifyReleaseFixture::new()?;
        assert!(
            !f.run("v0.0.2", &[("GH_FAIL_ON", "vlie-0.0.2-win32-arm64.zip")])?
                .status
                .success()
        );
    }
    // Mismatched SBOM
    {
        let f = VerifyReleaseFixture::new()?;
        let res = f.run("v0.0.2", &[("GH_SBOM_MISMATCH", "1")])?;
        assert!(!res.status.success());
        assert!(String::from_utf8_lossy(&res.stderr).contains("differs from the SBOM attested"));
    }
    // An asset that SHA256SUMS leaves out, though its attestation holds
    for omitted in ["vlie-0.0.2-linux-arm64.rpm", "vlie-0.0.2-darwin-x64.tar.gz"] {
        let f = VerifyReleaseFixture::new()?;
        let sums = fs::read_to_string(f.assets.join("SHA256SUMS"))?;
        let kept: Vec<&str> = sums.lines().filter(|l| !l.ends_with(omitted)).collect();
        fs::write(
            f.assets.join("SHA256SUMS"),
            format!("{}\n", kept.join("\n")),
        )?;
        let res = f.run("v0.0.2", &[])?;
        assert!(!res.status.success(), "{omitted}");
        assert!(
            String::from_utf8_lossy(&res.stderr)
                .contains(&format!("has no checksum for {omitted}"))
        );
    }
    // A package replaced by another, so the count still holds
    {
        let f = VerifyReleaseFixture::new()?;
        let substitute = "vlie-0.0.2-linux-s390x.rpm";
        fs::rename(
            f.assets.join("vlie-0.0.2-linux-arm64.rpm"),
            f.assets.join(substitute),
        )?;
        let sums = fs::read_to_string(f.assets.join("SHA256SUMS"))?
            .replace("vlie-0.0.2-linux-arm64.rpm", substitute);
        fs::write(f.assets.join("SHA256SUMS"), sums)?;
        let res = f.run("v0.0.2", &[])?;
        assert!(!res.status.success());
        assert!(
            String::from_utf8_lossy(&res.stderr)
                .contains("package vlie-0.0.2-linux-arm64.rpm is missing")
        );
    }
    // A missing package
    {
        let f = VerifyReleaseFixture::new()?;
        fs::remove_file(f.assets.join("vlie-0.0.2-linux-x64.deb"))?;
        assert!(!f.run("v0.0.2", &[])?.status.success());
    }
    // Wrong asset count
    {
        let f = VerifyReleaseFixture::new()?;
        fs::remove_file(f.assets.join("vlie-0.0.2-linux-x64-musl.tar.gz"))?;
        let filtered: Vec<String> = fs::read_to_string(f.assets.join("SHA256SUMS"))?
            .lines()
            .filter(|l| !l.contains("linux-x64-musl"))
            .map(ToOwned::to_owned)
            .collect();
        fs::write(
            f.assets.join("SHA256SUMS"),
            format!("{}\n", filtered.join("\n")),
        )?;
        let res = f.run("v0.0.2", &[])?;
        assert!(!res.status.success());
        assert!(
            String::from_utf8_lossy(&res.stderr)
                .contains("expected 8 archives, 8 VSIX files and 4 Linux packages")
        );
    }
    Ok(())
}

#[test]
fn release_verify_requires_a_whole_checksum_record_with_either_checksum_tool() -> Result<()> {
    const ASSET: &str = "vlie-0.0.2-linux-arm64.rpm";
    for tool in ["sha256sum", "shasum"] {
        let f = VerifyReleaseFixture::new()?;
        // A PATH with one of the two checksum tools.
        let only = f.assets.with_file_name("only");
        fs::create_dir(&only)?;
        for name in ["bash", "cat", "grep", "jq", tool] {
            symlink(on_path(name)?, only.join(name))?;
        }
        let mut path = f.bin.clone().into_os_string();
        path.push(":");
        path.push(&only);
        let path = path.to_str().context("PATH is UTF-8")?;
        let sums = fs::read_to_string(f.assets.join("SHA256SUMS"))?;
        let res = f.run("v0.0.2", &[("PATH", path)])?;
        assert!(
            res.status.success(),
            "{tool}: {}",
            String::from_utf8_lossy(&res.stderr)
        );
        let record = sums
            .lines()
            .find(|line| line.ends_with(ASSET))
            .context("the asset's record")?;
        let digest = record.split_whitespace().next().context("a digest")?;
        for malformed in [
            format!("{}  {ASSET}", &digest[1..]),
            format!("z{}  {ASSET}", &digest[1..]),
            format!("{digest} {ASSET}"),
            format!("{digest}  ./{ASSET}"),
            format!("# {ASSET}"),
        ] {
            fs::write(
                f.assets.join("SHA256SUMS"),
                sums.replace(record, &malformed),
            )?;
            let res = f.run("v0.0.2", &[("PATH", path)])?;
            assert!(!res.status.success(), "{tool}: {malformed}");
        }
    }
    Ok(())
}

// --- CocVlieJob & CocVliePublish ---

#[test]
fn release_coc_vlie_job_publishes_only_tagged_tested_tarball_via_oidc() -> Result<()> {
    let workflow = release_workflows()?;
    let jobs = workflow_jobs(&workflow)?;
    let job = jobs["npm-coc-vlie"];
    assert!(job.contains("needs: [release]"));
    assert!(job.contains("if: vars.PUBLISH_NPM == 'true'\n"));
    assert!(job.contains("id-token: write"));
    for token in ["secrets.", "NODE_AUTH_TOKEN", "NPM_TOKEN", "registry-url:"] {
        assert!(!job.contains(token), "unexpected {token}");
    }
    let tested = r#"run.sh "$RUNNER_TEMP/server/vlie" "$RUNNER_TEMP/coc-vlie-$VERSION.tgz""#;
    let published =
        r#"mise run release:publish-npm "$VERSION" "$RUNNER_TEMP/coc-vlie-$VERSION.tgz""#;
    assert!(job.find(tested).unwrap() < job.find(published).unwrap());
    assert_eq!(job.matches("npm run build").count(), 1);
    Ok(())
}

const NPM_STUB: &str = r#"#!/bin/sh
echo "$*" >> "$LOG"
case "$1" in
  view)
    case "$3" in
      version)
        if [ -n "${VIEW_ERROR:-}" ]; then echo "npm error code $VIEW_ERROR" >&2; exit 1; fi
        if [ -f "$REGISTRY" ]; then echo "${2#coc-vlie@}"; else echo "npm error code E404" >&2; exit 1; fi ;;
      *) cat "$REGISTRY.${3#dist-tags.}" ;;
    esac ;;
  publish)
    cp "$2" "$REGISTRY"
    echo "$VERSION" > "$REGISTRY.$4" ;;
  install) ;;
  pack)
    while [ "$1" != --pack-destination ]; do shift; done
    cp "$REGISTRY" "$2/served.tgz"
    echo served.tgz ;;
esac
"#;

fn run_coc_publish(
    version: &str,
    served: Option<&[u8]>,
    extra_env: &[(&str, &str)],
) -> Result<(Output, Vec<String>)> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let npm = root.join("npm");
    write_executable(&npm, NPM_STUB)?;
    let tarball = root.join("coc-vlie.tgz");
    fs::write(&tarball, b"tested")?;
    if let Some(bytes) = served {
        fs::write(root.join("registry"), bytes)?;
    }
    let log_path = root.join("log");
    let mut cmd = Command::new(crate::xtask());
    cmd.args(["release", "publish-npm", version])
        .arg(&tarball)
        .env("PATH", prepend_path(root)?)
        .env("LOG", &log_path)
        .env("REGISTRY", root.join("registry"))
        .env("VERSION", version)
        .env("PUBLISH_RETRY_SECONDS", "0");
    for &(k, v) in extra_env {
        cmd.env(k, v);
    }
    let out = cmd.output()?;
    let published = fs::read_to_string(&log_path)
        .unwrap_or_default()
        .lines()
        .filter(|line| line.starts_with("publish "))
        .map(ToOwned::to_owned)
        .collect();
    Ok((out, published))
}

#[test]
fn release_coc_vlie_publish_channels_and_idempotency() -> Result<()> {
    for (version, tag) in [
        ("0.0.2-pre-alpha", "next"),
        ("0.1.0-alpha", "next"),
        ("0.22.0-beta", "next"),
        ("1.1.0-beta", "next"),
        ("0.2.0", "latest"),
        ("1.0.0", "latest"),
    ] {
        let (res, published) = run_coc_publish(version, None, &[])?;
        assert!(
            res.status.success(),
            "{version}: {}",
            String::from_utf8_lossy(&res.stderr)
        );
        assert_eq!(published.len(), 1);
        assert!(published[0].contains(&format!("--tag {tag} ")));
    }

    let (res, published) = run_coc_publish("0.2.0", Some(b"tested"), &[])?;
    assert!(
        res.status.success(),
        "{}",
        String::from_utf8_lossy(&res.stderr)
    );
    assert!(published.is_empty());

    let (res, _) = run_coc_publish("0.2.0", Some(b"other"), &[])?;
    assert_eq!(res.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&res.stderr).contains("differs from the tested tarball"));

    let (res, published) = run_coc_publish("0.2.0", None, &[("VIEW_ERROR", "E500")])?;
    assert_eq!(res.status.code(), Some(1));
    assert!(published.is_empty());
    Ok(())
}
