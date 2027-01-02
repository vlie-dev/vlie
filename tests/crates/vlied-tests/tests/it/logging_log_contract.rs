// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API contract tests for `vlied_logging::{log, logging}` covering bare
//! relative paths, Unix permissions, `relay`/`stderr` edge cases, `request_of`
//! for every CLI subcommand, `init_command`, `WorkerLog`, `stack_warning`, and
//! duplicate subscriber installation.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use clap::Parser as _;
use vlie::cli::{Cli, LogFormat};
use vlie_sync_dispatch::config::LogLevel;
use vlied_logging::log::{RELAY_ARG, RecordLimit, RotatingLog, relay, stderr};
use vlied_logging::logging::{
    LogMode, LogSettings, WorkerLog, init_command, install, stack_warning,
};
use vlied_logging::request_of;

#[test]
fn rotating_log_bare_relative_path_and_unix_modes() {
    const CHILD: &str = "VLIE_TEST_BARE_REL_LOG";
    if std::env::var_os(CHILD).is_some() {
        let mut log = RotatingLog::open(Path::new("bare.log")).expect("open bare relative path");
        log.write_all(b"hello bare\n").expect("write");
        log.flush().expect("flush");
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "logging_log_contract::rotating_log_bare_relative_path_and_unix_modes",
            "--nocapture",
        ])
        .current_dir(dir.path())
        .env(CHILD, "1")
        .status()
        .expect("spawn child");
    assert!(status.success(), "{status:?}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("bare.log")).expect("read bare.log"),
        "hello bare\n"
    );

    // Nested directory creation enforces 0o700 dir and 0o600 file permissions on Unix.
    let nested_dir = dir.path().join("private-logs");
    let nested_file = nested_dir.join("vlied.log");
    let mut log = RotatingLog::with_limit(&nested_file, 128).expect("open nested");
    log.write_all(b"line\n").expect("write");
    log.flush().expect("flush");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let dir_mode = std::fs::metadata(&nested_dir).unwrap().permissions().mode() & 0o777;
        let file_mode = std::fs::metadata(&nested_file)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700, "log dir must be owner-only");
        assert_eq!(file_mode, 0o600, "log file must be owner-only");
    }

    // RecordLimit boundary cases for 0, 1, 2, exact-fit, and oversized records.
    let payload = b"abcd";
    assert_eq!(RecordLimit::new(0).bounded(payload), (&b""[..], &b""[..]));
    assert_eq!(RecordLimit::new(1).bounded(payload), (&b""[..], &b"~"[..]));
    assert_eq!(
        RecordLimit::new(2).bounded(payload),
        (&b""[..], &b"~\n"[..])
    );
    assert_eq!(
        RecordLimit::new(3).bounded(payload),
        (&b"a"[..], &b"~\n"[..])
    );
    assert_eq!(
        RecordLimit::new(4).bounded(payload),
        (&b"abcd"[..], &b""[..])
    );
}

#[test]
fn relay_and_stderr_handle_io_and_bare_relative_paths() {
    const CHILD_RELAY: &str = "VLIE_TEST_LOG_RELAY_EXEC";
    const CHILD_STDERR: &str = "VLIE_TEST_LOG_STDERR_BARE";
    const CHILD_NESTED_STDERR: &str = "VLIE_TEST_LOG_STDERR_NESTED";

    if let Ok(path) = std::env::var(CHILD_RELAY) {
        let code = relay(Path::new(&path));
        assert_eq!(code, 0, "relay should succeed");
        return;
    }
    if std::env::var_os(CHILD_STDERR).is_some() {
        // Regression: bare relative filename must not pass empty `current_dir("")` to spawn_relay.
        let stdio = stderr(Path::new("vlied-bare.log")).expect("stderr on bare relative log");
        drop(stdio);
        return;
    }
    if std::env::var_os(CHILD_NESTED_STDERR).is_some() {
        // Sibling regression: nested relative path (`logs/vlied.log`) must not
        // resolve relative to `current_dir("logs")` and create `logs/logs/vlied.log`.
        let stdio = stderr(Path::new("logs/vlied.log")).expect("stderr on nested relative log");
        drop(stdio);
        return;
    }

    assert_eq!(RELAY_ARG, "--log-relay");

    // 1. `relay` on a directory path fails cleanly with exit code 1.
    let dir = tempfile::tempdir().expect("tempdir");
    assert_eq!(relay(dir.path()), 1);

    // 2. `stderr` on a directory path fails cleanly with an I/O error.
    assert!(stderr(dir.path()).is_err());

    // 3. `relay` in a child process drains stdin into the log and exits 0.
    let target = dir.path().join("relayed.log");
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "logging_log_contract::relay_and_stderr_handle_io_and_bare_relative_paths",
            "--nocapture",
        ])
        .env(CHILD_RELAY, &target)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn relay child");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"daemon fatal line\n")
        .expect("write stdin");
    let out = child.wait_with_output().expect("wait relay");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        std::fs::read_to_string(&target).expect("read relayed.log"),
        "daemon fatal line\n"
    );

    // 4. `stderr` on a bare relative filename succeeds without failing on `current_dir("")`.
    let bare_dir = tempfile::tempdir().expect("bare tempdir");
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "logging_log_contract::relay_and_stderr_handle_io_and_bare_relative_paths",
            "--nocapture",
        ])
        .current_dir(bare_dir.path())
        .env(CHILD_STDERR, "1")
        .status()
        .expect("spawn bare stderr child");
    assert!(status.success(), "{status:?}");
    assert!(bare_dir.path().join("vlied-bare.log").is_file());
    let log_text = std::fs::read_to_string(bare_dir.path().join("vlied-bare.log")).unwrap();
    assert!(
        !log_text.contains("No such file or directory"),
        "bare relative path must not fail spawn_relay with ENOENT: {log_text:?}"
    );

    // 5. `stderr` on a nested relative path (`logs/vlied.log`) must not create `logs/logs/vlied.log`.
    let nested_dir = tempfile::tempdir().expect("nested tempdir");
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "logging_log_contract::relay_and_stderr_handle_io_and_bare_relative_paths",
            "--nocapture",
        ])
        .current_dir(nested_dir.path())
        .env(CHILD_NESTED_STDERR, "1")
        .status()
        .expect("spawn nested stderr child");
    assert!(status.success(), "{status:?}");
    assert!(nested_dir.path().join("logs/vlied.log").is_file());
    assert!(
        !nested_dir.path().join("logs/logs").exists(),
        "spawn_relay must pass an absolute log path so nested relative paths do not double-nest"
    );
}

#[test]
fn request_of_covers_all_cli_subcommands_and_fallbacks() {
    for (args, expected_req, expected_ws) in [
        (&["doctor", "--project", "doc-ws"][..], "doctor", "doc-ws"),
        (&["doctor"][..], "doctor", "."),
        (
            &["rename", "--root", "ren-ws", "A#m", "n"][..],
            "rename",
            "ren-ws",
        ),
        (
            &["refactor", "--root", "ref-ws", "--list", "A.java:1:1"][..],
            "refactor",
            "ref-ws",
        ),
        (&["refactor", "--list", "A.java:1:1"][..], "refactor", "."),
        (&["init"][..], "init", "."),
        (&["agent", "status"][..], "agent", "."),
        (
            &["fix", "--project-dir", "fix-ws", "--restore", "r1"][..],
            "fix",
            "fix-ws",
        ),
        (&["fmt"][..], "fmt", "."),
        (&["trust"][..], "trust", "."),
        (
            &["bench", "query", "bq-ws", "symbols"][..],
            "bench query",
            "bq-ws",
        ),
        (
            &["bench", "workspace", "bw-ws"][..],
            "bench workspace",
            "bw-ws",
        ),
        (&["version"][..], "command", "."),
    ] {
        let cli = Cli::try_parse_from(["vlie"].iter().chain(args))
            .unwrap_or_else(|e| panic!("failed to parse {args:?}: {e}"));
        assert_eq!(
            request_of(&cli),
            (expected_req, PathBuf::from(expected_ws)),
            "{args:?}"
        );
    }

    // Bare `vlie` without subcommand falls back to ("command", ".").
    let bare = Cli::try_parse_from(["vlie"]).expect("parse bare");
    assert_eq!(request_of(&bare), ("command", PathBuf::from(".")));
}

#[test]
fn logging_init_command_worker_log_stack_warning_and_double_install() {
    const CHILD: &str = "VLIE_TEST_INIT_COMMAND_CONTRACT";
    if let Ok(case) = std::env::var(CHILD) {
        match case.as_str() {
            "init_with_log" => {
                let dir = PathBuf::from(std::env::var("VLIE_TEST_LOG_DIR").unwrap());
                let log_path = dir.join("daemon.log");
                let cli = Cli::try_parse_from(["vlie", "--verbose", "lsp"]).unwrap();
                init_command(LogMode::Lsp, &cli, Some(&log_path));
                stack_warning();
                tracing::info!(
                    target: vlie_lsp_protocol::logging::RECORD_TARGET,
                    "worker-origin-record"
                );
                // Second install hits the already-installed global subscriber error branch cleanly.
                let _ = install(
                    LogSettings {
                        mode: LogMode::Daemon,
                        verbose: true,
                        format: LogFormat::Human,
                        level: Some(LogLevel::Debug),
                    },
                    None,
                );
            }
            "init_without_log" => {
                let cli = Cli::try_parse_from(["vlie", "check"]).unwrap();
                init_command(LogMode::Cli, &cli, None);
                stack_warning();
                tracing::warn!("cli-without-log-warning");
            }
            other => panic!("unknown case {other}"),
        }
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    // 1. WorkerLog fallback write & flush succeed even when log open fails.
    let mut fallback = WorkerLog::open(dir.path());
    assert!(fallback.is_fallback());
    fallback
        .write_all(b"fallback-line\n")
        .expect("fallback write");
    fallback.flush().expect("fallback flush");

    // 2. WorkerLog backed by a real file flushes and writes records cleanly.
    let file_path = dir.path().join("worker.log");
    let mut backed = WorkerLog::open(&file_path);
    assert!(!backed.is_fallback());
    backed.write_all(b"backed-line\n").expect("backed write");
    backed.flush().expect("backed flush");
    assert_eq!(
        std::fs::read_to_string(&file_path).unwrap(),
        "backed-line\n"
    );

    // 3. `init_command` with daemon_log installs subscriber, writes RECORD_TARGET to daemon log,
    //    and reports duplicate global subscriber install on stderr.
    let out1 = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "logging_log_contract::logging_init_command_worker_log_stack_warning_and_double_install",
            "--nocapture",
        ])
        .env(CHILD, "init_with_log")
        .env("VLIE_TEST_LOG_DIR", dir.path())
        .env_remove("VLIE_LOG")
        .output()
        .expect("run init_with_log");
    let stderr1 = String::from_utf8_lossy(&out1.stderr);
    assert!(out1.status.success(), "{stderr1}");
    assert!(
        stderr1.contains("The log isn't installed:"),
        "duplicate install must report error: {stderr1}"
    );
    let daemon_log = std::fs::read_to_string(dir.path().join("daemon.log")).expect("daemon.log");
    assert!(
        daemon_log.contains("worker-origin-record"),
        "daemon log must capture RECORD_TARGET: {daemon_log}"
    );

    // 4. `init_command` without daemon_log routes warnings to stderr cleanly.
    let out2 = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "logging_log_contract::logging_init_command_worker_log_stack_warning_and_double_install",
            "--nocapture",
        ])
        .env(CHILD, "init_without_log")
        .env_remove("VLIE_LOG")
        .output()
        .expect("run init_without_log");
    let stderr2 = String::from_utf8_lossy(&out2.stderr);
    assert!(out2.status.success(), "{stderr2}");
    assert!(
        stderr2.contains("cli-without-log-warning"),
        "stderr must contain warning: {stderr2}"
    );
}
