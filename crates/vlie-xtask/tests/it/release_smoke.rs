// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression tests for `release-smoke` and its release workflow wiring.

#![cfg(unix)]

use std::process::{Command, Output};

use anyhow::Result;

use crate::support::{release_workflows, workflow_jobs};
use vlie_test_support::write_executable;

fn sh_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn write_smoke_stub(path: &std::path::Path) -> Result<()> {
    let stub = crate::test_stub().to_string_lossy().into_owned();
    write_executable(
        path,
        format!(
            "#!/bin/sh\nVLIE_TEST_STUB_MODE=smoke exec {} \"$@\"\n",
            sh_quote(&stub)
        ),
    )?;
    Ok(())
}

fn smoke(failure: &str) -> Result<Output> {
    let dir = tempfile::tempdir()?;
    let binary = dir.path().join("stand-in vlie");
    write_smoke_stub(&binary)?;
    Ok(Command::new(crate::xtask())
        .arg("release-smoke")
        .arg(&binary)
        .env("SMOKE_FAILURE", failure)
        .env("VLIE_NO_DAEMON", "1")
        .env("VLIE_DAEMON_ADDR", "elsewhere")
        .env("VLIE_DAEMON_ENABLED", "false")
        .env("VLIE_DAEMON_IDLE_TIMEOUT_SECS", "600")
        .output()?)
}

#[test]
fn release_smoke_requires_cli_diagnostics_and_an_lsp_round_trip() -> Result<()> {
    let result = smoke("")?;
    let stdout = String::from_utf8_lossy(&result.stdout);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(0), "{stdout}{stderr}");
    assert!(stdout.contains("LSP initialize, diagnostics, and shutdown passed"));
    Ok(())
}

#[test]
fn release_smoke_skipped_extension_notice_is_not_a_diagnostic() -> Result<()> {
    let result = smoke("skipped-extensions")?;
    let stdout = String::from_utf8_lossy(&result.stdout);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(0), "{stdout}{stderr}");
    Ok(())
}

#[test]
fn release_smoke_fails_when_the_daemon_did_not_run_a_call() -> Result<()> {
    for (call, counts) in [
        ("check", "'command': 0, 'lsp': 1"),
        ("lsp", "'command': 1, 'lsp': 0"),
    ] {
        let result = smoke(&format!("no-daemon-{call}"))?;
        assert_eq!(result.status.code(), Some(1), "call={call}");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(counts), "call={call}: {stderr}");
    }
    Ok(())
}

#[test]
fn release_smoke_fails_when_no_daemon_start_was_logged() -> Result<()> {
    let result = smoke("daemon-lifetime-unlogged")?;
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("logged no start"), "{stderr}");
    Ok(())
}

#[test]
fn release_smoke_daemon_is_private_whatever_the_caller_sets() -> Result<()> {
    let result = smoke("caller-environment")?;
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(0), "{stderr}");
    Ok(())
}

#[test]
fn release_smoke_fails_when_the_binary_panics_during_initialize() -> Result<()> {
    let result = smoke("initialize-crash")?;
    assert_eq!(result.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&result.stdout);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stdout.contains("Java and Kotlin CLI diagnostics passed"));
    assert!(stderr.contains("injected initialize panic"));
    assert!(stderr.contains("initialize: server closed stdout"));
    Ok(())
}

#[test]
fn release_smoke_fails_when_diagnostics_or_exit_status_are_wrong() -> Result<()> {
    for (failure, message) in [
        ("missing-cli", "check returned"),
        ("missing-severity", "missing severity"),
        ("cli-exit", "check exited 2, expected 1"),
        ("missing-lsp", "diagnostic pull for JavaSmoke.java"),
        ("codeless-lsp", "diagnostic pull for JavaSmoke.java"),
        ("non-string-code-lsp", "diagnostic pull for JavaSmoke.java"),
        ("lsp-exit", "lsp exited 3, expected 0"),
    ] {
        let result = smoke(failure)?;
        assert_eq!(result.status.code(), Some(1), "failure={failure}");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(message), "failure={failure}: {stderr}");
    }
    Ok(())
}

#[test]
fn release_smoke_retries_a_server_cancelled_pull_with_a_fresh_id() -> Result<()> {
    let result = smoke("pull-cancelled-once")?;
    let stdout = String::from_utf8_lossy(&result.stdout);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(0), "{stdout}{stderr}");
    assert!(stdout.contains("LSP initialize, diagnostics, and shutdown passed"));
    Ok(())
}

#[test]
fn release_smoke_fails_when_the_server_keeps_cancelling_pulls() -> Result<()> {
    let result = smoke("pull-always-cancelled")?;
    assert_eq!(result.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("textDocument/diagnostic: server cancelled all 5 attempts"));
    Ok(())
}

#[test]
fn release_smoke_other_lsp_errors_remain_fatal() -> Result<()> {
    for (failure, method, code) in [
        ("initialize-cancelled", "initialize", "-32802"),
        ("pull-error", "textDocument/diagnostic", "-32603"),
    ] {
        let result = smoke(failure)?;
        assert_eq!(result.status.code(), Some(1), "failure={failure}");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            stderr.contains(&format!("{method}: unexpected response")),
            "failure={failure}: {stderr}"
        );
        assert!(stderr.contains(code), "failure={failure}: {stderr}");
    }
    Ok(())
}

#[test]
fn release_smoke_resolves_the_binary_from_the_caller_s_directory() -> Result<()> {
    let dir = tempfile::tempdir()?;
    write_smoke_stub(&dir.path().join("stand-in-vlie"))?;
    for binary in ["stand-in-vlie", "./stand-in-vlie"] {
        let result = Command::new(crate::xtask())
            .args(["release-smoke", binary])
            .current_dir(&dir)
            .env("SMOKE_FAILURE", "")
            .output()?;
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.code(), Some(0), "{binary}: {stderr}");
    }
    Ok(())
}

#[test]
fn release_smoke_build_and_download_verification_gate_publication() -> Result<()> {
    let workflow = release_workflows()?;
    let jobs = workflow_jobs(&workflow)?;

    let build = jobs["build"];
    assert_eq!(build.matches("- platform:").count(), 8);
    assert!(build.contains(
        "if: ${{ !endsWith(matrix.target, '-musl') }}\n        run: '\"$VLIE_XTASK\" release-smoke \"$BIN\"'"
    ));
    let alpine = build
        .split("- name: Verify static Linux linkage and smoke test in Alpine")
        .nth(1)
        .unwrap()
        .split("\n      - name: ")
        .next()
        .unwrap();
    assert!(alpine.contains("if: endsWith(matrix.target, '-musl')"));
    assert!(alpine.contains("docker run --rm --network none"));
    assert!(alpine.contains("xtask release-smoke /usr/local/bin/vlie"));
    assert!(build.find("Lay out the engine with BOLT").unwrap() < build.find(alpine).unwrap());
    let smoke = build.find("release-smoke \"$BIN\"").unwrap();
    assert!(smoke < build.find("Keep the binaries").unwrap());
    assert!(build.find(alpine).unwrap() < build.find("Keep the binaries").unwrap());
    assert!(build.contains("name: xtask-${{ matrix.platform }}"));
    // This command makes the smoke test of the unpacked pair.
    for job in ["verify-macos", "verify-windows"] {
        assert!(jobs[job].contains("mise run release:verify-archive "));
        assert!(jobs[job].contains("artifact: xtask-${{ matrix.platform }}"));
    }
    assert!(jobs["packaging"].contains("needs: [meta, build]"));
    assert!(jobs["packaging"].contains("uses: ./.github/workflows/release-package.yml"));
    assert!(jobs["check-windows"].contains("name: binary-${{ matrix.platform }}"));
    assert!(jobs["publish"].contains("uses: ./.github/workflows/release-publish.yml"));
    assert!(jobs["publish"].contains(
        "needs: [meta, packaging, verify, report]\n    if: needs.meta.outputs.publish == 'true'\n"
    ));
    assert!(jobs["release"].contains("needs: [draft, verify-installers]"));
    assert!(jobs["verify-installers"].contains("installer-smoke \"$VERSION\""));
    assert!(jobs["verify-installers"].contains("artifact: xtask-${{ matrix.platform }}"));
    Ok(())
}
