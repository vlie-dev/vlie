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
use serde_json::json;

use crate::support::{
    prepend_path, release_workflows, repo_root, sha256_hex, tools_dir, workflow, workflow_jobs,
    write_cargo_xtask, write_tar_gz,
};
use vlie_test_support::write_executable;

// --- ReleaseAcceptance workflow tests ---

#[test]
fn release_acceptance_assembled_artifacts_and_acceptance_gate_publication() -> Result<()> {
    let prepare = workflow("release-prepare")?;
    let prepare_jobs = workflow_jobs(&prepare)?;
    let acceptance = prepare_jobs["acceptance"];
    assert!(acceptance.contains("needs: [meta, packaging]"));
    assert!(acceptance.contains("needs.packaging.outputs.artifact"));
    assert!(acceptance.contains("release-acceptance dist \"$VERSION\""));
    assert!(acceptance.contains("name: xtask-linux-x64-glibc"));
    assert!(!acceptance.contains("cargo build"));
    assert!(prepare_jobs["meta"].contains("milestones?state=all"));
    assert!(prepare_jobs["meta"].contains("check-milestone"));

    let release = release_workflows()?;
    let jobs = workflow_jobs(&release)?;
    assert!(!jobs.contains_key("acceptance"));
    assert!(jobs["first-use"].contains("needs: [verify]"));
    assert!(jobs["first-use"].contains("release-first-use dist \"$VERSION\""));
    assert!(jobs["publish"].contains("needs: [meta, packaging, verify]"));
    assert!(jobs["publish"].contains("preparation_run: ${{ needs.meta.outputs.prep_run }}"));
    assert!(jobs["release"].contains("needs: [draft, verify-installers]"));
    assert!(jobs["draft"].contains("release acceptance run"));
    assert!(jobs["draft"].contains("$PREP_RUN_ID"));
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
    assert!(job.contains("--root \"$root_cargo\" vlie vlied"));
    assert!(job.contains("tools/verify-server-pair.sh"));
    assert!(jobs["publish"].contains("needs: [meta, packaging, verify]"));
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

#[test]
fn release_server_pair_accepts_matching_build_ids_from_native_windows_tools() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let stubs = [
        (
            "vlie.exe",
            r#"if [ "$2" = "--json" ]; then
  printf '{"build_id":"fixture-build"}\r\n'
else
  printf 'vlie 1.2.3\r\n'
fi"#,
        ),
        ("vlied.exe", r#"printf 'fixture-build\r\n'"#),
        (
            "jq",
            r#"read -r json
case "$json" in
  *'"build_id":"fixture-build"'*) printf 'fixture-build\r\n' ;;
  *) exit 1 ;;
esac"#,
        ),
    ];
    for (name, body) in stubs {
        let stub = root.join(name);
        write_executable(&stub, format!("#!/bin/sh\n{body}\n"))?;
    }
    let result = Command::new("bash")
        .arg(tools_dir()?.join("verify-server-pair.sh"))
        .arg(root.join("vlie.exe"))
        .arg(root.join("vlied.exe"))
        .arg("1.2.3")
        .env("PATH", prepend_path(root)?)
        .output()?;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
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

fn run_macos_verify(
    status_arg: Option<&str>,
    binary: &str,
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
    let verifier = root.join("verify-macos-release.sh");
    vlie_test_support::copy_executable(tools_dir()?.join("verify-macos-release.sh"), &verifier)?;
    let pair_check = root.join("verify-server-pair.sh");
    write_executable(
        &pair_check,
        fs::read(tools_dir()?.join("verify-server-pair.sh"))?,
    )?;
    let smoke = root.join("release-smoke.sh");
    write_executable(
        &smoke,
        "#!/bin/sh\ntest -x \"$1\" && test \"${STUB_FAIL:-}\" != smoke\n",
    )?;

    let archive = root.join("vlie-1.2.3-darwin-arm64.tar.gz");
    let vlie_body = format!("#!/bin/sh\n{binary}\n");
    let vlied_body = format!("#!/bin/sh\n{engine}\n");
    write_tar_gz(
        &archive,
        &[
            ("LICENSE", b"license", 0o755),
            ("THIRD-PARTY-NOTICES.txt", b"notices", 0o755),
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
    cmd.arg(&verifier).arg(root).args(["1.2.3", "darwin-arm64"]);
    if let Some(status) = status_arg {
        cmd.arg(status);
    }
    cmd.env("PATH", prepend_path(root)?)
        .env("STUB_SIGNATURE", MACOS_SIGNATURE);
    for &(k, v) in extra_env {
        cmd.env(k, v);
    }
    Ok(cmd.output()?)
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
            "the signature does not verify",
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
            &[("STUB_FAIL", "smoke")],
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
            "vlied is not built for arm64",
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
            &[("STUB_FAIL", "smoke")],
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
    assert!(build.contains("tools/package-linux.sh \"$arch\" \"$VERSION\""));
    assert!(build.contains("for arch in x64 arm64; do"));
    assert!(!build.contains("cargo build"));
    assert!(jobs["bundle"].contains("needs: [checksums, vscode, linux-packages]"));
    assert!(
        jobs["bundle"].contains("sha256sum \"${extensions[@]}\" \"${packages[@]}\" >> SHA256SUMS")
    );
    for format in ["deb", "rpm"] {
        assert!(jobs["sbom"].contains(&format!("${{{{ matrix.target }}}}.{format}\n")));
    }
    assert!(!jobs.contains_key("verify-linux-packages"));
    let prepare = workflow("release-prepare")?;
    let prepare_jobs = workflow_jobs(&prepare)?;
    let verify = prepare_jobs["verify-linux-packages"];
    assert!(verify.contains("needs: [meta, packaging]"));
    assert!(verify.contains("runner: ubuntu-24.04-arm"));
    assert!(verify.contains("name: linux-packages-previous"));
    assert!(verify.contains("tools/verify-linux-packages.sh"));
    assert!(verify.contains("name: xtask-linux-${{ matrix.arch }}-glibc"));
    Ok(())
}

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
    assert!(jobs["build"].contains("cargo build --locked -p vlie -p vlied -p vlie-xtask"));
    assert_eq!(jobs["build"].matches("- platform:").count(), 8);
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

    // Preparation-only checks never appear in the release stage.
    let release_stage = format!(
        "{release_top}\n{release_build}\n{release_verify}\n{release_publish}"
    );
    for prep_only in [
        "check-tags",
        "check-milestone",
        "workflows/ci.yml/runs",
        "editors/vscode/package.json",
        "tools/verify-linux-packages.sh",
        "release-acceptance",
        "installer-smoke --assets",
    ] {
        assert!(prepare.contains(prep_only), "prepare missing {prep_only}");
        assert!(
            !release_stage.contains(prep_only),
            "release stage must not repeat {prep_only}"
        );
    }

    // Release-only checks never appear in preparation.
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
            !prepare.contains(release_only),
            "prepare must not repeat {release_only}"
        );
    }

    // Every matrix job in both stages uses fail-fast: false so a single failed
    // leg can be re-run without cancelling or repeating jobs that passed.
    for (name, text) in [
        ("release-prepare", &prepare),
        ("release", &release_top),
        ("release-build", &release_build),
        ("release-package", &release_package),
        ("release-verify", &release_verify),
        ("release-publish", &release_publish),
    ] {
        let parsed: serde_json::Value = oneyaml::from_str(text)?;
        for (job_name, job) in parsed["jobs"].as_object().context("jobs object")? {
            if job.get("strategy").is_some() {
                assert_eq!(
                    job["strategy"]["fail-fast"],
                    serde_json::Value::Bool(false),
                    "{name}/{job_name} must set fail-fast: false"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn tag_without_successful_preparation_stops_release_before_any_build() -> Result<()> {
    let release_top = workflow("release")?;
    let parsed: serde_json::Value = oneyaml::from_str(&release_top)?;
    assert_eq!(parsed["jobs"]["build"]["needs"], "meta");

    let meta_script = parsed["jobs"]["meta"]["steps"]
        .as_array()
        .context("meta steps")?
        .iter()
        .find(|step| step["id"] == "version")
        .and_then(|step| step["run"].as_str())
        .context("meta version step script")?;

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
    git(&["commit", "--allow-empty", "-qm", "chore: release v0.0.5-pre-alpha"])?;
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
    printf '%s\n' "${PREP_RUNS_JSON}" | jq -r "$4"
    ;;
  *) exit 1 ;;
esac
"#,
    )?;

    let run_meta = |event: &str, prep_runs_json: &str| -> Result<(Output, String)> {
        let output_file = root.join("github-output");
        fs::write(&output_file, "")?;
        let out = Command::new("bash")
            .args(["-c", meta_script])
            .current_dir(&repo)
            .env("PATH", prepend_path(&bin)?)
            .env("EVENT", event)
            .env("REF_NAME", "v0.0.5-pre-alpha")
            .env("GITHUB_REPOSITORY", "vlie-dev/vlie")
            .env("GITHUB_OUTPUT", &output_file)
            .env("PREP_RUNS_JSON", prep_runs_json)
            .output()?;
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
        let (out, _) = run_meta("push", &runs.to_string())?;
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

    // Passing preparation on the exact commit unlocks the build and forwards its run ID.
    let passing = json!({
        "workflow_runs": [{"id": 4242, "head_sha": commit, "conclusion": "success"}]
    });
    let (out, outputs) = run_meta("push", &passing.to_string())?;
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(outputs.contains("publish=true\n"), "{outputs}");
    assert!(outputs.contains("prep_run=4242\n"), "{outputs}");

    // Manual workflow_dispatch remains possible without preparation, and never publishes.
    let (out, outputs) = run_meta("workflow_dispatch", r#"{"workflow_runs":[]}"#)?;
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(outputs.contains("publish=false\n"), "{outputs}");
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
    let published = r#"publish-coc-vlie.sh "$VERSION" "$RUNNER_TEMP/coc-vlie-$VERSION.tgz""#;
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
    write_cargo_xtask(root)?;
    let tarball = root.join("coc-vlie.tgz");
    fs::write(&tarball, b"tested")?;
    if let Some(bytes) = served {
        fs::write(root.join("registry"), bytes)?;
    }
    let log_path = root.join("log");
    let mut cmd = Command::new("bash");
    cmd.arg(tools_dir()?.join("publish-coc-vlie.sh"))
        .arg(version)
        .arg(&tarball)
        .env("VLIE_XTASK", crate::xtask())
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
