// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit daemon management commands and graceful shutdown.

use std::process::Stdio;

use super::process::{kill, left_by};
use super::{Home, PATIENCE, assert_checked, check, eventually, is_running, project};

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
    let stopped: serde_json::Value =
        serde_json::from_str(&command(&["status", "--format", "json"])).unwrap();
    assert_eq!(stopped["running"], false);
    assert!(
        stopped["log"].as_str().unwrap().ends_with(".log"),
        "{stopped}"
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
    assert_eq!(
        list[0]["files"],
        1,
        "list: {list}\nlog: {}",
        std::fs::read_to_string(status["log"].as_str().unwrap())
            .unwrap_or_else(|error| error.to_string())
    );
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
fn daemon_indexes_workspace_with_build_directory_suffix() {
    let home = Home::new();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join(".tmp123bin");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("A.java"), "class A {}").unwrap();
    std::fs::write(root.join("B.kt"), "class B").unwrap();
    let checked = check(home.vlie(), &root);
    assert!(checked.status.success(), "{checked:?}");
    let output = home
        .vlie()
        .args(["daemon", "list", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let list: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(list[0]["files"], 2, "{list}");
}

#[cfg(unix)]
#[test]
fn daemon_check_reports_unreadable_sources() {
    use std::os::unix::fs::PermissionsExt;

    let home = Home::new();
    // Each failure must be reported on a cold and a retained check, and the
    // session must recover after access is restored. Privileged users may
    // still be able to read mode 000.
    for directory_unreadable in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("sources");
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("A.java");
        std::fs::write(&file, "class A {}").unwrap();
        std::fs::write(dir.join("B.kt"), "class B").unwrap();
        let path = if directory_unreadable { &dir } else { &file };
        let permissions = path.metadata().unwrap().permissions();
        for _ in 0..2 {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o0)).unwrap();
            let denied = if directory_unreadable {
                std::fs::read_dir(path).is_err()
            } else {
                std::fs::read(path).is_err()
            };
            let output = check(home.vlie(), root.path());
            std::fs::set_permissions(path, permissions.clone()).unwrap();
            if denied {
                assert_eq!(output.status.code(), Some(2), "{output:?}");
                assert!(
                    String::from_utf8_lossy(&output.stderr).contains(path.to_str().unwrap()),
                    "{output:?}"
                );
            }
            let recovered = check(home.vlie(), root.path());
            assert!(recovered.status.success(), "{recovered:?}");
            let output = home
                .vlie()
                .args(["daemon", "list", "--format", "json"])
                .output()
                .unwrap();
            let list: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            let canonical = root.path().canonicalize().unwrap();
            let entry = list
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["root"] == canonical.to_str().unwrap())
                .unwrap_or_else(|| panic!("{list}"));
            assert_eq!(entry["files"], 2, "{list}");
        }
    }
}

#[cfg(unix)]
#[test]
fn daemon_check_reports_unreadable_new_directory() {
    use std::os::unix::fs::PermissionsExt;

    let home = Home::new();
    let root = tempfile::tempdir().unwrap();
    let checked = check(home.vlie(), root.path());
    assert!(checked.status.success(), "{checked:?}");
    let dir = root.path().join("sources");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("A.kt"), "class A").unwrap();
    let permissions = dir.metadata().unwrap().permissions();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o0)).unwrap();
    let denied = std::fs::read_dir(&dir).is_err();
    // There are no known files for the scanner to report. Only the source
    // name walk can notice the unreadable directory.
    let checked = check(home.vlie(), root.path());
    std::fs::set_permissions(&dir, permissions).unwrap();
    if denied {
        assert_eq!(checked.status.code(), Some(2), "{checked:?}");
        assert!(
            String::from_utf8_lossy(&checked.stderr).contains(dir.to_str().unwrap()),
            "{checked:?}"
        );
    }
    let recovered = check(home.vlie(), root.path());
    assert!(recovered.status.success(), "{recovered:?}");
    let output = home
        .vlie()
        .args(["daemon", "list", "--format", "json"])
        .output()
        .unwrap();
    let list: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(list[0]["files"], 1, "{list}");
}

#[test]
fn daemon_management_stop_drains_a_running_check() {
    use std::io::BufRead as _;
    let home = Home::new();
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("A.java"), "class A {}").unwrap();
    let mut running = home
        .vlie()
        .args([
            "check",
            "--all",
            "--no-sync",
            "--session-probe",
            "drain",
            "--project",
        ])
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

/// Foreground process logging and retained session logging are independent.
#[test]
fn daemon_management_foreground_json_keeps_shared_check_human() {
    let home = Home::new();
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("A.java"), "class A {}").unwrap();
    let client = || {
        let mut command = home.vlie();
        command
            .env("VLIE_LOG", "info,vlied::daemon=debug")
            .env_remove("VLIE_PHASES")
            .env_remove("VLIE_ALLOC_STATS")
            .env_remove("VLIE_TIMINGS")
            .env_remove("VLIE_MEMORY")
            .env_remove("VLIE_STACK_SIZE");
        command
    };
    let mut foreground = client()
        .args(["daemon", "start", "--foreground", "--log-format", "json"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    eventually("foreground daemon accepts administration calls", || {
        assert!(foreground.try_wait().unwrap().is_none());
        let status = client()
            .args(["daemon", "status", "--format", "json"])
            .output()
            .unwrap();
        status.status.success()
            && serde_json::from_slice::<serde_json::Value>(&status.stdout)
                .is_ok_and(|status| status["pid"].is_number())
    });
    let checked = client()
        .args(["check", "--all", "--quiet", "--no-sync", "--project"])
        .arg(root.path())
        .output()
        .unwrap();
    assert!(
        client()
            .args(["daemon", "stop"])
            .status()
            .unwrap()
            .success()
    );
    let output = foreground.wait_with_output().unwrap();
    assert!(checked.status.success(), "{checked:?}");
    assert!(
        String::from_utf8_lossy(&checked.stderr).contains("INFO running command"),
        "{checked:?}"
    );
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    let records: Vec<serde_json::Value> = stderr
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}")))
        .collect();
    assert!(
        records
            .iter()
            .any(|record| record["fields"]["message"] == "this process runs a command call"),
        "{stderr}"
    );
    assert!(
        records
            .iter()
            .all(|record| record["level"].is_string() && record["target"].is_string()),
        "{stderr}"
    );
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

/// A directory the daemon accepts as its run directory too.
fn create_private(directory: &std::path::Path) {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(directory).unwrap();
}

/// The status names the log, `logs` prints its end, a full log rotates, and a
/// session's panic is recorded whatever the filter says, without its message.
#[test]
fn the_daemon_log_is_shown_rotated_and_keeps_panics() {
    let home = Home::new();
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("A.java"), "class A {}").unwrap();
    let vlie = |args: &[&str]| {
        let output = home
            .vlie()
            .env("VLIE_LOG", "off")
            .args(args)
            .output()
            .unwrap();
        // A check that panics exits 2.
        assert!(
            matches!(output.status.code(), Some(0 | 2)),
            "{args:?}: {output:?}"
        );
        String::from_utf8(output.stdout).unwrap()
    };
    let status: serde_json::Value =
        serde_json::from_str(&vlie(&["daemon", "status", "--format", "json"])).unwrap();
    let log = std::path::PathBuf::from(status["log"].as_str().unwrap());
    assert!(log.starts_with(home.dir.path()), "{status}");
    create_private(log.parent().unwrap());
    std::fs::write(&log, "old record\n".repeat(1024 * 1024)).unwrap();

    vlie(&["daemon", "start"]);
    let text = vlie(&["daemon", "status"]);
    assert!(text.contains(&format!("Log: {}", log.display())), "{text}");
    let project_dir = project.path().to_str().unwrap();
    // In the daemon's own process, then in a worker.
    for verbose in [&[][..], &["--verbose"]] {
        let mut args = vec![
            "check",
            "--all",
            "--no-sync",
            "--session-probe",
            "panic",
            "--project",
            project_dir,
        ];
        args.extend(verbose);
        vlie(&args);
    }
    vlie(&["daemon", "stop"]);
    eventually("the daemon records its stop", || {
        std::fs::read_to_string(&log)
            .unwrap()
            .contains("stopped, as")
    });

    let mut rotated = log.clone().into_os_string();
    rotated.push(".1");
    assert!(std::fs::metadata(rotated).unwrap().len() > 10 * 1024 * 1024);
    assert!(std::fs::metadata(&log).unwrap().len() < 10 * 1024 * 1024);
    let records = std::fs::read_to_string(&log).unwrap();
    let root = project.path().canonicalize().unwrap();
    let panics: Vec<_> = records
        .lines()
        .filter(|line| line.contains("a panic"))
        .collect();
    assert_eq!(panics.len(), 2, "{records}");
    for panic in panics {
        assert!(panic.contains("request=\"check\""), "{panic}");
        let name = root.file_name().unwrap().to_str().unwrap();
        assert!(panic.contains(name), "{panic}");
    }
    assert!(!records.contains("injected workspace"), "{records}");
    let last = vlie(&["daemon", "logs", "--lines", "2"]);
    let tail: Vec<_> = records.lines().rev().take(2).collect();
    assert_eq!(last.lines().rev().collect::<Vec<_>>(), tail, "{last}");
}

/// `logs --lines 5` prints the last five records, across a rotation.
#[test]
fn logs_prints_the_last_five_records() {
    let home = Home::new();
    let log = stopped_log(&home);
    create_private(log.parent().unwrap());
    let mut rotated = log.clone().into_os_string();
    rotated.push(".1");
    std::fs::write(rotated, "1\n2\n3\n4\n").unwrap();
    std::fs::write(&log, "5\n6\n7\n").unwrap();
    let output = home
        .vlie()
        .args(["daemon", "logs", "--lines", "5"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "3\n4\n5\n6\n7\n");
}

/// The log a daemon of `home` would write, while none runs.
fn stopped_log(home: &Home) -> std::path::PathBuf {
    let status = home
        .vlie()
        .args(["daemon", "status", "--format", "json"])
        .output()
        .unwrap();
    let status: serde_json::Value = serde_json::from_slice(&status.stdout).unwrap();
    status["log"].as_str().unwrap().into()
}

/// A child that ends with the test, however the test ends.
struct Killed(std::process::Child);

impl Drop for Killed {
    fn drop(&mut self) {
        // It fails only for a child that has ended.
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

/// `logs --follow` prints what is added, across a rotation.
#[test]
fn a_follower_stays_with_the_log_as_it_rotates() {
    use std::io::{BufRead as _, BufReader, Write as _};

    let home = Home::new();
    let log = stopped_log(&home);
    create_private(log.parent().unwrap());
    std::fs::write(&log, "first\nsecond\n").unwrap();
    let mut follower = Killed(
        home.vlie()
            .args(["daemon", "logs", "--follow", "--lines", "1"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let stdout = BufReader::new(follower.0.stdout.take().unwrap());
    let (sender, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in stdout.lines() {
            if sender.send(line.unwrap()).is_err() {
                return;
            }
        }
    });
    let next = || lines.recv_timeout(PATIENCE).expect("a followed line");
    assert_eq!(next(), "second");
    let append = |text: &str| {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
    };
    append("third\n");
    assert_eq!(next(), "third");
    let mut rotated = log.clone().into_os_string();
    rotated.push(".1");
    std::fs::rename(&log, rotated).unwrap();
    append("new\n");
    assert_eq!(next(), "new");
}

/// Workers that write at once share the daemon's rotation.
#[test]
fn concurrent_panicking_workers_keep_the_log_bounded() {
    let home = Home::new();
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("A.java"), "class A {}").unwrap();
    let log = stopped_log(&home);
    create_private(log.parent().unwrap());
    let limit = 10 * 1024 * 1024;
    std::fs::write(&log, vec![b'\n'; limit - 100]).unwrap();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let output = home
                    .vlie()
                    .args([
                        "check",
                        "--all",
                        "--verbose",
                        "--no-sync",
                        "--session-probe",
                        "panic",
                        "--project",
                    ])
                    .arg(project.path())
                    .output()
                    .unwrap();
                assert_eq!(output.status.code(), Some(2), "{output:?}");
            });
        }
    });
    let mut records = String::new();
    for generation in [".2", ".1", ""] {
        let mut path = log.clone().into_os_string();
        path.push(generation);
        if let Ok(text) = std::fs::read_to_string(path) {
            assert!(text.len() <= limit, "{generation}: {}", text.len());
            records.push_str(&text);
        }
    }
    assert_eq!(records.matches("a panic").count(), 4);
}

#[test]
fn version_reports_effective_daemon_address() {
    let home = Home::new();
    let version = |mut command: std::process::Command| {
        let output = command.args(["version", "--json"]).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        value["daemon_state"].clone()
    };
    assert_eq!(version(home.vlie()), "none");
    for key in ["VLIE_DAEMON_ADDRESS", "VLIE_DAEMON_ADDR"] {
        let mut command = home.vlie();
        command.env(key, "example.invalid:1234");
        assert_eq!(version(command), "remote");
    }
    let config = home.dir.path().join("config/vlie");
    std::fs::create_dir_all(&config).unwrap();
    let path = config.join("config.toml");
    std::fs::write(&path, "[daemon]\naddress = 'example.invalid:1234'\n").unwrap();
    assert_eq!(version(home.vlie()), "remote");
    assert!(home.daemons().is_empty());
    std::fs::remove_file(path).unwrap();
    assert!(
        home.vlie()
            .args(["daemon", "start"])
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(version(home.vlie()), "local");
    assert!(
        home.vlie()
            .args(["daemon", "stop"])
            .status()
            .unwrap()
            .success()
    );
}

/// REQ-0764: the relay of a background daemon's standard error outlives the
/// process that started both, and ends with the daemon, however that ends.
#[test]
fn the_log_relay_runs_as_long_as_the_daemon() {
    let (home, project) = (Home::new(), project());
    let engine = std::path::Path::new(&crate::vlie_bin())
        .with_file_name(format!("vlied{}", std::env::consts::EXE_SUFFIX));
    let mut starter = home
        .configured(engine)
        .arg("--background")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    assert!(starter.wait().unwrap().success(), "{}", home.log());
    let daemon = home.only_daemon();
    assert_checked(&check(home.vlie(), project.path()));

    let relays = || {
        let mut left = left_by(starter.id(), &home.run_dir());
        left.retain(|&process| process != daemon);
        left
    };
    assert_eq!(relays().len(), 1, "{}", home.log());
    kill(daemon);
    eventually("the relay ends", || relays().is_empty());
}

/// REQ-0761: a daemon started with options keeps no pipe of the command that
/// started it, so whoever reads the command's output sees it end.
#[test]
fn a_daemon_started_with_options_holds_no_stream_of_its_starter() {
    let (home, project) = (Home::new(), project());
    let mut start = home.vlie();
    start
        .args(["daemon", "start", "--allow-root"])
        .arg(project.path())
        .stdin(Stdio::null());
    let (ended, end) = std::sync::mpsc::channel();
    std::thread::spawn(move || ended.send(start.output()));
    let output = end.recv_timeout(PATIENCE);

    let daemon = home.only_daemon();
    let output = output.expect("the output ends").unwrap();
    assert!(output.status.success(), "{output:?}\n{}", home.log());
    assert!(is_running(daemon), "{}", home.log());
}
