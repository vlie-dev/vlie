// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The background daemon's log: what it keeps, how `daemon logs` shows it, and
//! the relay that writes the daemon's standard error to it.

use std::process::Stdio;

use super::ends::sync_running;
use super::process::{children, descendants, kill, left_by};
use super::{Home, PATIENCE, assert_checked, check, eventually, is_running, project};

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

/// REQ-0764: the relay of a background daemon's standard error outlives the
/// process that started both, and ends with the daemon, however that ends and
/// whatever it leaves running.
#[test]
fn the_log_relay_runs_as_long_as_the_daemon() {
    let (home, project) = (Home::new(), project());
    let mut starter = home
        .configured(crate::vlied_beside(&crate::vlie_bin()))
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

    // A build tool that nothing ends with its call, as a build tool's own
    // daemon: it ignores what ends the worker's group on Unix, and has a
    // console of its own on Windows. The wrapper there runs another, so that
    // the build doesn't end first.
    let mut sync = sync_running(
        &home,
        project.path(),
        "trap '' TERM\ntouch started\nsleep 600",
        "start \"\" /min ping -n 600 127.0.0.1\necho started > started\nping -n 600 127.0.0.1 >nul",
    );
    let workers = children(daemon);
    let mut tools = descendants(daemon);
    tools.retain(|process| !workers.contains(process));
    let tools = Ended(tools);
    kill(daemon);
    assert_eq!(sync.wait().unwrap().code(), Some(2));
    eventually("the worker ends", || {
        !workers.iter().any(|&process| is_running(process))
    });
    eventually("the relay ends", || relays().is_empty());
    assert!(
        tools.0.iter().any(|&process| is_running(process)),
        "a build tool outlives the daemon"
    );
}

/// Processes that end with the test, however the test ends.
struct Ended(Vec<u32>);

impl Drop for Ended {
    fn drop(&mut self) {
        for &process in &self.0 {
            kill(process);
        }
    }
}
