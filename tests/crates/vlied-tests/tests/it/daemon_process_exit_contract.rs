// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie::handoff::Handoff;
use vlied::process::*;
use vlie::cli::OutputFormat;

#[test]
fn a_canceled_check_exits_2_with_an_error_line() {
    let _cache = crate::engine_test_cache();
    let mut stderr = Vec::new();
    let error = vlied_check::CheckError::Analysis(vlie_analysis::DriverError::Cancelled);
    assert_eq!(check_failure_exit(&error, &mut stderr), 2);
    let stderr = String::from_utf8(stderr).unwrap();
    assert!(stderr.starts_with("Error: "), "{stderr}");
}

#[test]
fn strict_check_structural_failure_exits_2() {
    let _cache = crate::engine_test_cache();
    let mut stderr = Vec::new();
    let error = vlied_check::CheckError::Structural("A.java: broken: ExprId out of range".into());
    assert_eq!(check_failure_exit(&error, &mut stderr), 2);
    let stderr = String::from_utf8(stderr).unwrap();
    assert!(
        stderr.contains("A.java: broken: ExprId out of range"),
        "{stderr}"
    );
}

struct FullDevice;

impl std::io::Write for FullDevice {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::from(std::io::ErrorKind::StorageFull))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Err(std::io::Error::from(std::io::ErrorKind::StorageFull))
    }
}

/// REQ-3227, issue #527: a panic in the worker is an internal failure,
/// so the process exits 2, never Rust's panic status 101 — even when
/// stderr itself fails on write.
#[test]
fn a_worker_panic_exits_2() {
    let _cache = crate::engine_test_cache();
    let result: std::thread::Result<i32> =
        std::thread::spawn(|| panic!("analysis failed")).join();

    assert_eq!(worker_exit_code(&result), 2);
    assert_eq!(worker_exit_code_with(&result, &mut FullDevice), 2);
}

#[test]
fn a_worker_that_returns_exits_with_its_code() {
    let _cache = crate::engine_test_cache();
    assert_eq!(worker_exit_code(&std::thread::spawn(|| 0).join()), 0);
    assert_eq!(worker_exit_code(&std::thread::spawn(|| 1).join()), 1);
    assert_eq!(worker_exit_code(&std::thread::spawn(|| 2).join()), 2);
}

/// REQ-3227: `vlie check --watch` exits 2 without panicking when either
/// stdout or stderr fails to write (such as `/dev/full`).
#[test]
fn watch_exits_2_when_either_output_stream_fails() {
    let _cache = crate::engine_test_cache();
    let _serial = vlied_watch::watch::TEST_INTERRUPT_LOCK.lock();
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();

    let options = vlied_watch::WatchOptions {
        strict: false,
        baseline: None,
        daemon_process: None,
        stale_build_files: &[],
        config_path: None,
        format: OutputFormat::Text,
        color: false,
        output_path: None,
        quiet: false,
        jobs: None,
        scope: vlied_check::WatchScope::All,
        synced: false,
        min_severity: None,
        limit: None,
    };

    let mut stderr = Vec::new();
    assert_eq!(
        run_watch_command(tmp.path(), &options, &mut FullDevice, &mut stderr),
        2
    );
    assert!(
        String::from_utf8(stderr).unwrap().starts_with("Error:"),
        "expected an Error line on healthy stderr when stdout fails"
    );

    let mut stdout = Vec::new();
    assert_eq!(
        run_watch_command(tmp.path(), &options, &mut stdout, &mut FullDevice),
        2
    );
}

#[test]
fn check_failure_exit_prints_baseline_error_chain() {
    let _cache = crate::engine_test_cache();
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing-baseline.jsonl");
    let baseline_err = vlie_workspace::read_baseline(&missing, dir.path()).unwrap_err();
    let error = vlied_check::CheckError::Baseline(baseline_err);
    let mut stderr = Vec::new();
    assert_eq!(check_failure_exit(&error, &mut stderr), 2);
    let stderr = String::from_utf8(stderr).unwrap();
    assert!(stderr.starts_with("Error: "), "{stderr}");
    assert!(stderr.contains("missing-baseline.jsonl"), "{stderr}");
}

#[test]
fn terminal_state_applies_handoff_overrides() {
    let _cache = crate::engine_test_cache();
    let handoff = Handoff {
        stdout_terminal: Some(true),
        stderr_terminal: Some(false),
        ..Handoff::default()
    };
    let state = terminal_state(&handoff);
    assert!(state.stdout_tty);
    assert!(!state.stderr_tty);

    let flipped = Handoff {
        stdout_terminal: Some(false),
        stderr_terminal: Some(true),
        ..Handoff::default()
    };
    let state = terminal_state(&flipped);
    assert!(!state.stdout_tty);
    assert!(state.stderr_tty);
}
