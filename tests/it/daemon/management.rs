// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit daemon management commands and graceful shutdown.

use std::process::Stdio;

use super::{Home, check, eventually, is_running};

#[test]
fn version_reports_daemon_state_without_starting_one() {
    let home = Home::new();
    let version = |remote: bool| {
        let mut command = home.vlie();
        if remote {
            command.env("VLIE_DAEMON_ADDR", "example.invalid:1234");
        }
        let output = command.args(["version", "--json"]).output().unwrap();
        assert!(output.status.success());
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    assert_eq!(version(false)["daemon_state"], "none");
    assert_eq!(version(true)["daemon_state"], "remote");
    assert!(home.daemons().is_empty());
    assert!(
        home.vlie()
            .args(["daemon", "start"])
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(version(false)["daemon_state"], "local");
    assert_eq!(version(true)["daemon_state"], "remote");
    assert!(
        home.vlie()
            .args(["daemon", "stop"])
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn daemon_management_lifecycle() {
    let home = Home::new();
    let command = |args: &[&str]| {
        let output = home.vlie().args(["daemon"]).args(args).output().unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    for args in [
        &["status"][..],
        &["list"],
        &["stop"],
        &["evict", "."],
        &["gc"],
    ] {
        let output = command(args);
        if matches!(args[0], "status" | "list") {
            assert!(output.contains("No daemon running"));
        }
    }
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&command(&["status", "--format", "json"]))
            .unwrap(),
        serde_json::json!({"running": false})
    );
    assert!(home.daemons().is_empty());
    command(&["start"]);
    let pid = home.only_daemon();
    command(&["start"]);
    command(&["start", "--foreground"]);
    assert!(command(&["status"]).contains("PID:"));
    let status: serde_json::Value =
        serde_json::from_str(&command(&["status", "--format", "json"])).unwrap();
    assert_eq!(status["pid"], pid);
    assert_eq!(status["sessions"], serde_json::json!([]));
    assert!(status["connected_clients"].as_u64().unwrap() >= 1);
    assert!(status["rss_bytes"].as_u64().unwrap() > 0);
    assert!(status["uptime_secs"].is_u64());
    assert!(status["stub_memo_size"].is_u64());
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("A.java"),
        "class A { String s; int length() { return s.length(); } }",
    )
    .unwrap();
    assert!(check(home.vlie(), root.path()).status.success());
    assert!(
        command(&["list"]).contains(&root.path().canonicalize().unwrap().display().to_string())
    );
    let list: serde_json::Value =
        serde_json::from_str(&command(&["list", "--format", "json"])).unwrap();
    assert_eq!(list[0]["files"], 1);
    assert_eq!(list[0]["busy"], false);
    assert!(list[0]["memory_bytes"].as_u64().unwrap() > 0);
    let other = tempfile::tempdir().unwrap();
    std::fs::write(other.path().join("B.kt"), "class B").unwrap();
    assert!(check(home.vlie(), other.path()).status.success());
    let before: serde_json::Value =
        serde_json::from_str(&command(&["status", "--format", "json"])).unwrap();
    assert!(before["stub_memo_size"].as_u64().unwrap() > 0);
    command(&["gc"]);
    let after: serde_json::Value =
        serde_json::from_str(&command(&["status", "--format", "json"])).unwrap();
    assert_eq!(after["stub_memo_size"], 0);
    command(&["evict", root.path().to_str().unwrap()]);
    assert!(
        !command(&["list"]).contains(&root.path().canonicalize().unwrap().display().to_string())
    );
    assert!(
        command(&["list"]).contains(&other.path().canonicalize().unwrap().display().to_string())
    );
    command(&["stop"]);
    eventually("daemon stops", || !is_running(pid));
}

#[test]
fn daemon_management_stop_drains_a_running_check() {
    use std::io::BufRead as _;
    let home = Home::new();
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("A.java"), "class A {}").unwrap();
    let mut running = home
        .vlie()
        .args(["check", "--no-sync", "--session-probe", "drain"])
        .arg(root.path())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = std::io::BufReader::new(running.stderr.take().unwrap());
    loop {
        let mut line = String::new();
        assert_ne!(stderr.read_line(&mut line).unwrap(), 0, "check ended early");
        if line.contains("session probe entered") {
            break;
        }
    }
    let pid = home.only_daemon();
    let status = home
        .vlie()
        .args(["daemon", "status", "--format", "json"])
        .output()
        .unwrap();
    assert!(status.status.success());
    let status: serde_json::Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(status["sessions"][0]["busy"], true);
    assert!(status["sessions"][0]["files"].is_null());
    assert!(status["sessions"][0]["memory_bytes"].is_null());
    let mut evict = home
        .vlie()
        .args(["daemon", "evict"])
        .arg(root.path())
        .spawn()
        .unwrap();
    assert!(
        home.vlie()
            .args(["daemon", "stop"])
            .status()
            .unwrap()
            .success()
    );
    assert!(is_running(pid));
    assert!(running.try_wait().unwrap().is_none());
    for args in [
        ["status", "--format", "json"].as_slice(),
        &["stop"],
        &["start"],
    ] {
        let output = home.vlie().arg("daemon").args(args).output().unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
        if args[0] == "status" {
            let draining: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(draining["pid"], pid);
        }
    }
    let other = super::project();
    let output = check(home.vlie(), other.path());
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(evict.try_wait().unwrap().is_none());
    std::fs::write(root.path().join(".vlie-probe-release"), "").unwrap();
    // Drain the check's output so it can finish normally.
    std::io::copy(&mut stderr, &mut std::io::sink()).unwrap();
    assert!(running.wait().unwrap().success());
    assert!(evict.wait().unwrap().success());
    eventually("daemon stops after check", || !is_running(pid));
}

#[test]
fn daemon_management_foreground_stays_attached_until_stopped() {
    let home = Home::new();
    let mut foreground = home
        .vlie()
        .args(["daemon", "start", "--foreground"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = std::io::BufReader::new(foreground.stderr.take().unwrap());
    use std::io::BufRead as _;
    loop {
        let mut line = String::new();
        assert_ne!(
            stderr.read_line(&mut line).unwrap(),
            0,
            "foreground ended early"
        );
        if line.contains("started process=") {
            break;
        }
    }
    assert!(foreground.try_wait().unwrap().is_none());
    assert!(
        home.vlie()
            .args(["daemon", "stop"])
            .status()
            .unwrap()
            .success()
    );
    assert!(foreground.wait().unwrap().success());
}

/// Foreground startup is one execution, with the engine's filter and log.
#[test]
fn daemon_management_foreground_uses_verbose_and_reports_invalid_filter_once() {
    for (filter, notices) in [("warn", 0), ("[", 1)] {
        let home = Home::new();
        let mut foreground = home
            .vlie()
            .args(["daemon", "start", "--foreground", "-v"])
            .env("VLIE_LOG", filter)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        eventually("foreground daemon accepts administration calls", || {
            assert!(foreground.try_wait().unwrap().is_none());
            let status = home
                .vlie()
                .args(["daemon", "status", "--format", "json"])
                .output()
                .unwrap();
            status.status.success()
                && serde_json::from_slice::<serde_json::Value>(&status.stdout)
                    .is_ok_and(|status| status["pid"].is_number())
        });
        assert!(
            home.vlie()
                .args(["daemon", "stop"])
                .status()
                .unwrap()
                .success()
        );
        let output = foreground.wait_with_output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        assert!(output.stdout.is_empty());
        assert_eq!(
            stderr.matches("Ignoring the log filter").count(),
            notices,
            "{stderr}"
        );
        let started = stderr
            .lines()
            .find(|line| line.contains("started process="))
            .unwrap_or_else(|| panic!("missing daemon startup log: {stderr}"));
        assert!(started.contains("INFO vlied::daemon:"), "{started}");
        let timestamp = started.split_whitespace().next().unwrap();
        assert!(
            timestamp.contains('T') && timestamp.ends_with('Z'),
            "{started}"
        );
    }
}

#[test]
fn daemon_management_rejects_unsupported_options() {
    let home = Home::new();
    for format in ["compact", "sarif", "agent"] {
        assert_eq!(
            home.vlie()
                .args(["daemon", "status", "--format", format])
                .output()
                .unwrap()
                .status
                .code(),
            Some(2)
        );
    }
    assert_eq!(
        home.vlie()
            .env("VLIE_DAEMON_ADDR", "")
            .args(["daemon", "status"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(2)
    );
    assert!(home.daemons().is_empty());
}

#[test]
fn daemon_management_checks_racing_stop_have_an_answer() {
    let home = Home::new();
    let project = super::project();
    for _ in 0..4 {
        assert!(
            home.vlie()
                .args(["daemon", "start"])
                .status()
                .unwrap()
                .success()
        );
        std::thread::scope(|scope| {
            let stop = scope.spawn(|| home.vlie().args(["daemon", "stop"]).output().unwrap());
            let checks: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| check(home.vlie(), project.path())))
                .collect();
            assert!(stop.join().unwrap().status.success());
            for check in checks {
                assert_eq!(check.join().unwrap().status.code(), Some(1));
            }
        });
    }
}

#[cfg(unix)]
#[test]
fn daemon_management_foreground_interrupt_drains() {
    use std::io::BufRead as _;
    let home = Home::new();
    let mut foreground = home
        .vlie()
        .args(["daemon", "start", "--foreground"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = std::io::BufReader::new(foreground.stderr.take().unwrap());
    loop {
        let mut line = String::new();
        assert_ne!(stderr.read_line(&mut line).unwrap(), 0);
        if line.contains("started process=") {
            break;
        }
    }
    super::process::interrupt(foreground.id());
    eventually("foreground exits", || {
        foreground.try_wait().unwrap().is_some()
    });
    assert!(foreground.wait().unwrap().success());
    let output = home.vlie().args(["daemon", "status"]).output().unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("No daemon running"));
}
