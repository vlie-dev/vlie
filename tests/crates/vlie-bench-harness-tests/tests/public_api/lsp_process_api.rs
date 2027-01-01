// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::{BufReader, Write};
#[cfg(unix)]
use std::path::Path;
#[cfg(unix)]
use std::process::Command;
use std::thread;
use std::time::Duration;
#[cfg(unix)]
use std::time::Instant;

#[cfg(unix)]
use serde_json::Value;
use serde_json::json;
#[cfg(unix)]
use sysinfo::{Pid, ProcessRefreshKind, System};
use vlie_bench_harness::lsp_client::test_support::{connected, frame, read_frame};
#[cfg(unix)]
use vlie_bench_harness::lsp_client::{Client, WaitError};

/// Whether `pid` runs: a process that ended and wasn't waited for yet
/// doesn't.
#[cfg(unix)]
fn runs(pid: u32) -> bool {
    use sysinfo::{ProcessStatus, ProcessesToUpdate};
    let pid = Pid::from_u32(pid);
    let mut system = System::new().unwrap();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().without_tasks(),
    );
    system
        .process(pid)
        .is_some_and(|p| !matches!(p.status(), ProcessStatus::Zombie | ProcessStatus::Dead))
}

/// The number a stub writes to `path` once it has started its child.
#[cfg(unix)]
fn written_pid(path: &Path) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        if let Some(pid) = text.strip_suffix('\n') {
            return pid.parse().unwrap();
        }
        assert!(Instant::now() < deadline, "the stub wrote no process id");
        thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(unix)]
fn assert_ends(pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while runs(pid) {
        if Instant::now() > deadline {
            let _ = Command::new("kill").arg(pid.to_string()).status();
            panic!("process {pid} still runs");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn finish_checked_reports_a_shutdown_error() {
    let (client, server) = connected();
    let worker = thread::spawn(move || {
        let mut input = BufReader::new(server);
        let request = read_frame(&mut input).unwrap();
        assert_eq!(request["method"], "shutdown");
        let response = json!({
            "jsonrpc": "2.0",
            "id": request["id"],
            "error": {"code": -32603, "message": "shutdown rejected"}
        });
        input.get_mut().write_all(&frame(&response)).unwrap();
    });
    let error = client.finish_checked(Duration::from_secs(2)).unwrap_err();
    worker.join().unwrap();
    assert!(error.to_string().contains("LSP shutdown failed"));
    assert!(error.to_string().contains("shutdown rejected"));
}

/// A launcher script keeps the real server as its child, which has to
/// end with it.
#[cfg(unix)]
#[test]
fn a_dropped_client_ends_what_its_server_started() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("pid");
    let mut command = Command::new("sh");
    command
        .args(["-c", "sleep 60 & echo $! > \"$0\"; wait"])
        .arg(&file);
    let client = Client::spawn(command, None, Box::new(|_| Value::Null)).unwrap();
    let grandchild = written_pid(&file);
    drop(client);
    assert_ends(grandchild);
}

/// The one a launcher's child started ends too, and what this process
/// started beside the server goes on.
#[cfg(unix)]
#[test]
fn ending_a_server_reaches_every_level_of_its_tree_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("pid");
    let mut beside = Command::new("sleep").arg("60").spawn().unwrap();
    let mut command = Command::new("sh");
    command
        .args([
            "-c",
            "sh -c 'sleep 60 & echo $! > \"$0\"; wait' \"$0\" & wait",
        ])
        .arg(&file);
    let client = Client::spawn(command, None, Box::new(|_| Value::Null)).unwrap();
    let grandchild = written_pid(&file);
    drop(client);
    assert_ends(grandchild);
    let untouched = beside.try_wait().unwrap().is_none();
    beside.kill().unwrap();
    beside.wait().unwrap();
    assert!(untouched, "a process beside the server was ended");
}

/// A server that never connects because it ended is a crash, not a slow
/// start.
#[cfg(unix)]
#[test]
fn a_server_that_ends_before_it_connects_reports_exited() {
    let mut command = Command::new("sh");
    command.args(["-c", "exit 1"]);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let error = Client::spawn_socket(
        command,
        None,
        listener,
        Duration::from_secs(10),
        Box::new(|_| Value::Null),
    )
    .err()
    .unwrap();
    assert_eq!(error.downcast_ref::<WaitError>(), Some(&WaitError::Exited));
}

/// The wait for a connection that never comes ends the server.
#[cfg(unix)]
#[test]
fn a_server_that_never_connects_is_ended() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("pid");
    let mut command = Command::new("sh");
    command
        .args(["-c", "sleep 60 & echo $! > \"$0\"; wait"])
        .arg(&file);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let error = Client::spawn_socket(
        command,
        None,
        listener,
        Duration::from_secs(2),
        Box::new(|_| Value::Null),
    )
    .err()
    .unwrap();
    assert_eq!(error.downcast_ref::<WaitError>(), Some(&WaitError::Timeout));
    assert_ends(written_pid(&file));
}
