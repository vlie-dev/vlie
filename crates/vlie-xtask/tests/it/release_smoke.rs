// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression tests for `release-smoke` and its release workflow wiring.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output};

use anyhow::Result;

use crate::support::{prepend_path, release_workflows, repo_root, workflow_jobs};

// A stand-in speaks framed JSON-RPC and enforces the client's request order.
const SERVER: &str = r#"
import json
import os
from pathlib import Path
import sys

mode = os.environ.get("SMOKE_FAILURE")
codes = {"JavaSmoke.java": "J08001", "KotlinSmoke.kt": "K08001"}
assert "VLIE_NO_DAEMON" not in os.environ and "VLIE_DAEMON_ADDR" not in os.environ
if mode != f"no-daemon-{sys.argv[1]}":
    method = "lsp" if sys.argv[1] == "lsp" else "command"
    log = Path(os.environ["VLIE_DAEMON_DIR"]) / "vlie" / "vlied.log"
    log.parent.mkdir(exist_ok=True)
    with log.open("a") as daemon:
        daemon.write(f"vlied: started process=1\nvlied: a worker runs a {method} call\n"
                     "vlied: stopped, as no client is connected\n")
if sys.argv[1] == "check":
    assert sys.argv[2:7] == ["--no-sync", "--format", "json", "--limit", "0"]
    assert Path(sys.argv[7]).resolve() == Path.cwd()
    for name, code in codes.items():
        assert Path(name).is_file()
        if mode != "missing-cli" or name != "KotlinSmoke.kt":
            print(json.dumps({"file": name, "code": code, "severity": "error"}))
    if mode == "skipped-extensions":
        print(json.dumps({"skipped_extensions": ["own"], "message": "Workspace extensions skipped"}))
    if mode == "missing-severity":
        print(json.dumps({"file": "JavaSmoke.java", "code": "J08001"}))
    sys.exit(2 if mode == "cli-exit" else 1)

assert sys.argv[1:] == ["lsp"]
def read(method):
    stream = sys.stdin.buffer
    header = stream.readline()
    assert header.startswith(b"Content-Length: "), header
    assert stream.readline() == b"\r\n"
    request = json.loads(stream.read(int(header.split(b":", 1)[1])))
    assert request["method"] == method, request
    return request

def send(message):
    body = json.dumps({"jsonrpc": "2.0", **message}, ensure_ascii=False).encode("utf-8")
    sys.stdout.buffer.write(f"Content-Length: {len(body)}\r\n\r\n".encode() + body)
    sys.stdout.buffer.flush()

def reply(request, result):
    send({"id": request["id"], "result": result})

def fail(request, code):
    send({"id": request["id"], "error": {"code": code, "message": "injected error"}})

request = read("initialize")
if mode == "initialize-cancelled":
    fail(request, -32802)
    sys.exit(0)
if mode == "initialize-crash":
    sys.exit("injected initialize panic")
reply(request, {"capabilities": {"diagnosticProvider": {}}})
read("initialized")
send({"method": "$/logTrace", "params": {"message": "indexed café"}})
for name, code in codes.items():
    doc = read("textDocument/didOpen")["params"]["textDocument"]
    assert doc["uri"] == Path(name).resolve().as_uri()
    assert doc["languageId"] == ("java" if name.endswith(".java") else "kotlin")
    assert doc["text"] == Path(name).read_text(encoding="utf-8")
    request = read("textDocument/diagnostic")
    assert request["params"]["textDocument"]["uri"] == doc["uri"]
    if mode == "pull-error":
        fail(request, -32603)
        sys.exit(0)
    while mode == "pull-always-cancelled" or (mode == "pull-cancelled-once" and name == "JavaSmoke.java"):
        fail(request, -32802)
        retry = read("textDocument/diagnostic")
        assert retry["id"] > request["id"], retry
        assert retry["params"] == request["params"], retry
        request = retry
        if mode == "pull-cancelled-once":
            break
    if mode == "missing-lsp":
        items = []
    elif mode == "codeless-lsp" and name == "JavaSmoke.java":
        items = [{"code": code, "severity": 1}, {"severity": 1}]
    elif mode == "non-string-code-lsp" and name == "JavaSmoke.java":
        items = [{"code": code, "severity": 1}, {"code": 123, "severity": 1}]
    else:
        items = [{"code": code, "severity": 1}]
    reply(request, {"kind": "full", "items": items})
reply(read("shutdown"), None)
read("exit")
sys.exit(3 if mode == "lsp-exit" else 0)
"#;

fn smoke(failure: &str) -> Result<Output> {
    let dir = tempfile::tempdir()?;
    let binary = dir.path().join("stand-in vlie");
    fs::write(&binary, format!("#!/usr/bin/env python3\n{SERVER}"))?;
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755))?;
    Ok(Command::new("bash")
        .arg(repo_root()?.join("tools/release-smoke.sh"))
        .arg(&binary)
        .env("VLIE_XTASK", crate::xtask())
        .env("SMOKE_FAILURE", failure)
        .env("VLIE_NO_DAEMON", "1")
        .env("VLIE_DAEMON_ADDR", "elsewhere")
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
fn release_smoke_wrapper_works_from_outside_repository_without_vlie_xtask() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let caller_dir = dir.path().canonicalize()?;
    let repo = repo_root()?;
    // Put a bogus toolchain pin in the caller's directory and a stub `cargo` on
    // `PATH` to verify the wrapper resolves the relative binary against the
    // caller's working directory and enters the repository before invoking
    // `cargo --locked xtask`, without compiling Rust on nextest archive shards.
    fs::write(
        caller_dir.join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"nonexistent-caller-toolchain\"\n",
    )?;
    let bin_dir = caller_dir.join("stub-bin");
    fs::create_dir(&bin_dir)?;
    let stub_cargo = bin_dir.join("cargo");
    fs::write(
        &stub_cargo,
        r#"#!/bin/sh
set -eu
test "$(pwd -P)" = "$EXPECTED_REPO"
test "$1" = "--locked"
test "$2" = "xtask"
test "$3" = "release-smoke"
test "$4" = "$EXPECTED_BINARY"
shift 2
exec "$XTASK_BINARY" "$@"
"#,
    )?;
    fs::set_permissions(&stub_cargo, fs::Permissions::from_mode(0o755))?;
    let binary = caller_dir.join("stand-in-vlie");
    fs::write(&binary, format!("#!/usr/bin/env python3\n{SERVER}"))?;
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755))?;
    let path = prepend_path(&bin_dir)?;
    let result = Command::new("bash")
        .arg(repo.join("tools/release-smoke.sh"))
        .arg("stand-in-vlie")
        .current_dir(&caller_dir)
        .env("PATH", &path)
        .env("EXPECTED_REPO", &repo)
        .env("EXPECTED_BINARY", &binary)
        .env("XTASK_BINARY", crate::xtask())
        .env_remove("VLIE_XTASK")
        .env_remove("RUSTUP_TOOLCHAIN")
        .env("SMOKE_FAILURE", "")
        .output()?;
    let stdout = String::from_utf8_lossy(&result.stdout);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(0), "{stdout}{stderr}");
    assert!(stdout.contains("LSP initialize, diagnostics, and shutdown passed"));

    if which::which("pwsh").is_ok() {
        let ps = Command::new("pwsh")
            .args(["-NoProfile", "-File"])
            .arg(repo.join("tools/release-smoke.ps1"))
            .args(["-Binary", "stand-in-vlie"])
            .current_dir(&caller_dir)
            .env("PATH", &path)
            .env("EXPECTED_REPO", &repo)
            .env("EXPECTED_BINARY", &binary)
            .env("XTASK_BINARY", crate::xtask())
            .env_remove("VLIE_XTASK")
            .env_remove("RUSTUP_TOOLCHAIN")
            .env("SMOKE_FAILURE", "")
            .output()?;
        let ps_out = String::from_utf8_lossy(&ps.stdout);
        let ps_err = String::from_utf8_lossy(&ps.stderr);
        assert_eq!(ps.status.code(), Some(0), "{ps_out}{ps_err}");
        assert!(ps_out.contains("LSP initialize, diagnostics, and shutdown passed"));
    } else if std::env::var_os("CI").is_some() {
        anyhow::bail!("PowerShell 7 (pwsh) is required in CI");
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
        "if: runner.os != 'Windows' && !endsWith(matrix.target, '-musl')\n        run: tools/release-smoke.sh \"$BIN\""
    ));
    assert!(build.contains(
        "if: runner.os == 'Windows'\n        shell: pwsh\n        run: ./tools/release-smoke.ps1 -Binary $env:BIN"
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
    assert!(
        build.find("tools/release-smoke.ps1").unwrap()
            < build.find("Keep the unsigned binaries").unwrap()
    );
    assert!(
        build.find("tools/release-smoke.sh").unwrap()
            < build.find("Keep the final binaries").unwrap()
    );
    assert!(build.contains("name: xtask-${{ matrix.platform }}"));
    assert!(jobs["verify-macos"].contains("tools/verify-macos-release.sh \"$download\""));
    assert!(jobs["verify-macos"].contains("name: xtask-${{ matrix.platform }}"));
    assert!(jobs["verify-windows"].contains("./tools/release-smoke.ps1 -Binary"));
    assert!(jobs["verify-windows"].contains("name: xtask-${{ matrix.platform }}"));
    assert!(jobs["package"].contains("needs: [build, sign-windows, check-windows]"));
    assert!(jobs["publish"].contains("uses: ./.github/workflows/release-publish.yml"));
    assert!(
        jobs["publish"].contains(
            "needs: [meta, build, verify]\n    if: needs.meta.outputs.publish == 'true'\n"
        )
    );
    assert!(jobs["release"].contains("needs: [draft, verify-installers]"));
    assert!(jobs["verify-installers"].contains("installer-smoke \"$VERSION\""));
    assert!(jobs["verify-installers"].contains("name: xtask-${{ matrix.platform }}"));
    assert!(jobs["bundle"].contains("cp install.sh install.ps1 dist/"));
    Ok(())
}
