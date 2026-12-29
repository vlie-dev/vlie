// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Calls that end early: interrupted, left by their client or their daemon,
//! or never started (`REQ-0768`, `REQ-8265`).

use std::io::Read as _;
use std::path::Path;
use std::process::{Child, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use super::parity::write_build;
use super::process::{children, descendants, interrupt, interruptible, is_running, kill};
use super::{Home, eventually, hold, project};

/// Starts a command that runs until something ends it, and waits until it has
/// started.
fn watch(home: &Home, project: &Path) -> Child {
    let mut watch = interruptible(&mut home.vlie())
        .args(["check", "--all", "--watch", "--project"])
        .arg(project)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = watch.stderr.take().unwrap();
    let (ready, started) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut seen = Vec::new();
        while !seen.ends_with(b"Ctrl+C to stop.\n") {
            let mut byte = [0];
            if stderr.read(&mut byte).ok() != Some(1) {
                break;
            }
            seen.push(byte[0]);
        }
        let _ = ready.send((stderr, seen));
    });
    let Ok((stderr, seen)) = started.recv_timeout(Duration::from_secs(30)) else {
        let _ = watch.kill();
        panic!("daemon watch: did not start");
    };
    watch.stderr = Some(stderr);
    assert!(
        seen.ends_with(b"Ctrl+C to stop.\n"),
        "the watch ended: {seen:?}"
    );
    let seen = String::from_utf8_lossy(&seen);
    assert!(!seen.contains("without the daemon"), "{seen}");
    watch
}

/// Starts a sync whose build runs a tool that doesn't end by itself, and waits
/// until that tool runs.
fn endless_sync(home: &Home, project: &Path) -> Child {
    sync_running(
        home,
        project,
        "touch started\nsleep 600",
        "echo started > started\nping -n 600 127.0.0.1 >nul",
    )
}

/// Starts a sync whose build runs `script`, or `batch` on Windows, and waits
/// until that has written `started` and runs a tool.
pub(super) fn sync_running(home: &Home, project: &Path, script: &str, batch: &str) -> Child {
    write_build(project, script, batch);
    let sync = interruptible(&mut home.vlie())
        .args(["sync", "--trust"])
        .current_dir(project)
        // An interrupted sync leaves its init script there.
        .env(if cfg!(windows) { "TEMP" } else { "TMPDIR" }, project)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let daemon = home.daemon_of_a_call();
    eventually("the build tool runs", || {
        // The wrapper and the tool, below the worker of this call.
        project.join("started").exists()
            && children(daemon)
                .into_iter()
                .any(|worker| descendants(worker).len() >= 2)
    });
    sync
}

impl Home {
    /// The daemon, once a client has started it and it runs a call.
    fn daemon_of_a_call(&self) -> u32 {
        eventually("a call runs", || self.answered() > 0);
        self.only_daemon()
    }
}

fn assert_interrupted(status: ExitStatus, case: &str) {
    #[cfg(unix)]
    let interrupted = std::os::unix::process::ExitStatusExt::signal(&status) == Some(libc::SIGINT);
    // `STATUS_CONTROL_C_EXIT`.
    #[cfg(windows)]
    let interrupted = status.code() == Some(0xC000_013A_u32.cast_signed());
    assert!(interrupted, "{case}: {status}");
}

/// Interrupt and wait without closing stdin, even if the producer leaves
/// its end open. The deadline includes delivery of the interrupt.
fn interrupt_and_wait(
    child: &mut Child,
    engines: &[u32],
    case: &str,
    patience: Duration,
) -> ExitStatus {
    eprintln!("interrupting {case}");
    let deadline = Instant::now() + patience;
    interrupt(child.id());
    loop {
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("{case}: client or engine did not exit within {patience:?} of Ctrl+C");
        }
        if let Some(status) = child.try_wait().unwrap()
            && engines.iter().all(|&process| !is_running(process))
        {
            assert!(Instant::now() < deadline, "{case}: interrupt took too long");
            return status;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Ctrl+C reaches a command in the daemon and ends the client as it ends a
/// run without one: by the signal, or with exit 0 for a watch (REQ-8265).
#[test]
fn an_interrupt_ends_a_call_as_it_ends_a_run_without_the_daemon() {
    let (home, project) = (Home::new(), project());
    let mut alone = home.vlie();
    alone.arg("--no-daemon");
    for (with_daemon, case, mut vlie) in [
        (true, "daemon fmt --stdin", home.vlie()),
        (false, "standalone fmt --stdin", alone),
    ] {
        interruptible(&mut vlie);
        let mut held = hold(vlie, case);
        let processes = if with_daemon {
            children(home.only_daemon())
        } else {
            children(held.id())
        };
        // A standalone Unix client execs the engine; both other paths spawn it.
        assert_eq!(
            processes.len(),
            usize::from(with_daemon || cfg!(windows)),
            "{case}: expected engine process"
        );
        // Finish before the relay's five-second fallback can mask a stuck worker.
        let status = interrupt_and_wait(&mut held, &processes, case, Duration::from_secs(4));
        assert_interrupted(status, case);
    }
    let mut watch = watch(&home, project.path());
    let daemon = home.only_daemon();
    let workers = children(daemon);
    assert_eq!(workers.len(), 1, "daemon watch: expected worker");
    let status = interrupt_and_wait(
        &mut watch,
        &workers,
        "daemon watch",
        Duration::from_secs(20),
    );
    assert_eq!(status.code(), Some(0), "{status}");
    assert!(children(daemon).is_empty(), "daemon watch: worker remains");
    assert_eq!(home.answered(), 2, "{}", home.log());
}

/// Ctrl+C on a sync ends the build tool it runs, and what that started, as in
/// a terminal of their own.
#[test]
fn an_interrupt_reaches_the_build_tool_of_a_call() {
    let (home, project) = (Home::new(), project());
    let mut sync = endless_sync(&home, project.path());
    let running = descendants(home.only_daemon());
    interrupt(sync.id());
    assert_interrupted(sync.wait().unwrap(), "sync");
    eventually("the build tool ends", || {
        !running.iter().any(|&process| is_running(process))
    });
    home.only_daemon();
}

/// What a killed client asked for ends with it, build tools included.
#[test]
fn a_lost_client_takes_its_call_along() {
    let (home, project) = (Home::new(), project());
    let watched = watch(&home, project.path());
    let daemon = home.only_daemon();
    assert_eq!(children(daemon).len(), 1);
    let synced = endless_sync(&home, project.path());
    let running = descendants(daemon);
    for mut client in [watched, synced] {
        client.kill().unwrap();
        client.wait().unwrap();
    }
    eventually("the commands end", || {
        !running.iter().any(|&process| is_running(process))
    });
}

/// Windows sends Ctrl+C to the processes that a console has at that moment. A
/// tool that the build starts just after it ends with the call as well.
#[cfg(windows)]
#[test]
fn a_tool_that_starts_during_an_interrupt_ends_too() {
    let (home, project) = (Home::new(), project());
    let mut synced = sync_running(&home, project.path(), "", &super::process::late_tool());
    let daemon = home.only_daemon();
    let running = descendants(daemon);
    synced.kill().unwrap();
    synced.wait().unwrap();
    let mut late = None;
    eventually("the late tool starts", || {
        late = std::fs::read_to_string(project.path().join("late"))
            .ok()
            .and_then(|process| process.trim_end().strip_suffix('.')?.parse().ok());
        late.is_some()
    });
    eventually("the commands end", || {
        !running
            .iter()
            .chain(&late)
            .any(|&process| is_running(process))
    });
}

/// A client whose daemon dies says so and fails, because the command may have
/// done half its work, and that command ends too.
#[test]
fn a_lost_daemon_fails_the_call() {
    let (home, project) = (Home::new(), project());
    let held = watch(&home, project.path());
    let daemon = home.only_daemon();
    let workers = children(daemon);
    assert_eq!(workers.len(), 1);
    kill(daemon);
    let output = held.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("vlie: the daemon stopped before the command finished"),
        "{stderr}"
    );
    eventually("the command ends", || !is_running(workers[0]));
}

/// The two ways a command can be run, by name.
#[cfg(unix)]
fn both_ways(home: &Home) -> [(&'static str, std::process::Command); 2] {
    let mut alone = home.vlie();
    alone.arg("--no-daemon");
    [("in the daemon", home.vlie()), ("without it", alone)]
}

/// A reader that leaves either stream, as `head` does, ends the client by
/// `SIGPIPE`, as it ends a run without the daemon.
#[cfg(unix)]
#[test]
fn a_closed_stream_ends_the_client_as_a_pipe_does() {
    use std::os::unix::process::ExitStatusExt as _;

    let (home, project) = (Home::new(), project());
    for stream in ["stdout", "stderr"] {
        for (way, mut vlie) in both_ways(&home) {
            let (reader, writer) = std::io::pipe().unwrap();
            drop(reader);
            vlie.args(["check", "--all", "--project"])
                .arg(project.path());
            if stream == "stdout" {
                vlie.stdout(writer).stderr(Stdio::null());
            } else {
                vlie.stdout(Stdio::null()).stderr(writer);
            }
            let status = vlie.status().unwrap();
            assert_eq!(
                status.signal(),
                Some(libc::SIGPIPE),
                "{stream}, {way}: {status}"
            );
        }
    }
    assert_eq!(home.answered(), 2, "{}", home.log());
}

/// A daemon that can't start costs a line on stderr, not the command.
#[cfg(unix)]
#[test]
fn a_command_runs_without_a_daemon_that_cannot_start() {
    let (home, project) = (Home::new(), project());
    std::fs::create_dir(home.run_dir()).unwrap();
    // Anyone could put a socket of their own there (REQ-0770).
    std::fs::set_permissions(
        home.run_dir(),
        std::os::unix::fs::PermissionsExt::from_mode(0o777),
    )
    .unwrap();

    super::assert_checked(&super::check(home.vlie(), project.path()));
    let output = home
        .vlie()
        .args(["check", "--all", "--project"])
        .arg(project.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("vlie: running without the daemon, which is unavailable: "),
        "{stderr}"
    );
    assert!(home.daemons().is_empty());
}

/// REQ-0768: a call that the daemon can't start runs without it, on the whole
/// of the client's input.
#[cfg(unix)]
#[test]
fn a_call_that_never_started_keeps_its_input() {
    use std::io::Write as _;
    use std::os::unix::fs::PermissionsExt;

    let home = Home::new();
    let closed = tempfile::tempdir().unwrap();
    // The client is in the directory, and the daemon can't enter it.
    let script = "chmod 000 . && exec \"$0\" fmt --stdin --language java";
    let mut client = home
        .configured("sh")
        .args(["-c", script, &crate::vlie_bin()])
        .current_dir(closed.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let source = "class   A {}\n".repeat(20_000);
    let mut input = client.stdin.take().unwrap();
    let writer = std::thread::spawn(move || input.write_all(source.as_bytes()));
    let output = client.wait_with_output().unwrap();
    std::fs::set_permissions(closed.path(), PermissionsExt::from_mode(0o700)).unwrap();
    writer.join().unwrap().unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(
        stderr.contains("vlie: running without the daemon, which is unavailable: "),
        "{stderr}"
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout.matches("class A {").count(), 20_000);
    assert!(home.log().contains("didn't start"), "{}", home.log());
    assert_eq!(home.answered(), 0, "{}", home.log());
}

/// Interrupt a finite retained check while it holds its workspace and another
/// check queued for that same workspace. Neither may outlive its client, and
/// a different workspace must keep answering with its warm database.
#[test]
fn an_interrupt_ends_running_and_queued_daemon_checks() {
    let (home, root, other) = (Home::new(), project(), project());
    super::assert_checked(&super::check(home.vlie(), root.path()));
    super::assert_checked(&super::check(home.vlie(), other.path()));
    let mut running = interruptible(&mut home.vlie())
        .args([
            "check",
            "--all",
            "--no-sync",
            "--session-probe",
            "wait",
            "--project",
        ])
        .arg(root.path())
        .stderr(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let mut ready = Vec::new();
    let stderr = running.stderr.as_mut().unwrap();
    while !ready.ends_with(b"session probe entered\n") {
        let mut byte = [0];
        assert_eq!(stderr.read(&mut byte).unwrap(), 1, "check ended: {ready:?}");
        ready.push(byte[0]);
    }

    let mut queued = interruptible(&mut home.vlie())
        .args(["check", "--all", "--no-sync", "--project"])
        .arg(root.path())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    eventually("the queued check reached the daemon", || {
        home.answered() == 4
    });
    let elapsed = Instant::now();
    interrupt(queued.id());
    eventually("queued check ended", || {
        queued.try_wait().unwrap().is_some()
    });
    assert_interrupted(queued.wait().unwrap(), "queued check");
    assert!(
        elapsed.elapsed() < Duration::from_secs(3),
        "queued interrupt took {:?}",
        elapsed.elapsed()
    );
    assert!(
        running.try_wait().unwrap().is_none(),
        "interrupt touched the running call"
    );

    let healthy = home
        .vlie()
        .args(["check", "--all", "--no-sync", "--project"])
        .arg(other.path())
        .output()
        .unwrap();
    assert_eq!(healthy.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&healthy.stderr).contains("Warm run"),
        "{healthy:?}"
    );

    let elapsed = Instant::now();
    interrupt(running.id());
    eventually("running check ended", || {
        running.try_wait().unwrap().is_some()
    });
    assert_interrupted(running.wait().unwrap(), "running check");
    assert!(
        elapsed.elapsed() < Duration::from_secs(3),
        "running interrupt took {:?}",
        elapsed.elapsed()
    );
    for expected in ["Cold run", "Warm run"] {
        let output = home
            .vlie()
            .args(["check", "--all", "--no-sync", "--project"])
            .arg(root.path())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(expected),
            "{output:?}"
        );
    }
    home.only_daemon();
    assert_eq!(
        home.log()
            .matches("this process runs a command call")
            .count(),
        7
    );
}

/// A queued semantic eval releases its batch wait, and an active eval
/// observes its own stop flag while another command continues to answer.
#[test]
fn an_interrupt_ends_running_and_queued_daemon_scripts() {
    use std::time::{Duration, Instant};
    let (home, root) = (Home::new(), project());
    std::fs::write(
        root.path().join(".vlie.toml"),
        "[starlark]\nscript_ticks = 1000000000\nscript_deadline_seconds = 600\n",
    )
    .unwrap();
    let mut check = home.saturate(root.path());

    let mut queued = interruptible(&mut home.vlie())
        .args([
            "eval",
            "workspace.diagnostics().items",
            "--no-sync",
            "--root",
        ])
        .arg(root.path())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    eventually("the queued script reached the daemon", || {
        home.answered() == 2
    });
    eventually("the semantic script waits for batch admission", || {
        home.log()
            .contains("semantic script waiting for batch admission")
    });
    assert!(queued.try_wait().unwrap().is_none());
    let started = Instant::now();
    interrupt(queued.id());
    eventually("queued script ended", || {
        queued.try_wait().unwrap().is_some()
    });
    assert_interrupted(queued.wait().unwrap(), "queued script");
    assert!(started.elapsed() < Duration::from_secs(3));
    assert!(check.try_wait().unwrap().is_none());
    std::fs::write(root.path().join(".vlie-probe-release"), "").unwrap();
    eventually("saturated check ended", || {
        check.try_wait().unwrap().is_some()
    });

    let code = "def run():\n    workspace.files()\n    for _ in range(1000000000):\n        workspace.diagnostics()\nrun()";
    let mut running = interruptible(&mut home.vlie())
        .args(["eval", code, "--no-sync", "--root"])
        .arg(root.path())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    eventually("semantic script admitted", || {
        home.log().contains("semantic script admitted")
    });
    assert!(running.try_wait().unwrap().is_none());
    let started = Instant::now();
    interrupt(running.id());
    eventually("running script ended", || {
        running.try_wait().unwrap().is_some()
    });
    assert_interrupted(running.wait().unwrap(), "running script");
    assert!(started.elapsed() < Duration::from_secs(3));
    let next = home
        .vlie()
        .args(["eval", "40 + 2", "--no-sync", "--root"])
        .arg(root.path())
        .output()
        .unwrap();
    assert!(next.status.success(), "{next:?}");
    assert_eq!(next.stdout, b"42\n");
    home.only_daemon();
}

#[test]
fn daemon_management_stops_open_watch() {
    let home = Home::new();
    let project = super::project();
    let mut watched = watch(&home, project.path());
    let pid = home.only_daemon();
    assert!(
        home.vlie()
            .args(["daemon", "stop"])
            .status()
            .unwrap()
            .success()
    );
    super::eventually("watch ends", || watched.try_wait().unwrap().is_some());
    assert!(watched.wait().unwrap().success());
    super::eventually("watch daemon ends", || !is_running(pid));
}

/// A background daemon on Unix catches `SIGTERM` and `SIGINT`, drains cleanly,
/// removes its socket, and records the signal reason in its log.
#[cfg(unix)]
#[test]
fn a_background_daemon_records_sigterm_and_sigint() {
    for (send, expected) in [
        (super::process::terminate as fn(u32), "received SIGTERM"),
        (interrupt as fn(u32), "received SIGINT"),
    ] {
        let home = Home::new();
        let started = home.vlie().args(["daemon", "start"]).output().unwrap();
        assert!(started.status.success(), "{expected}: {started:?}");
        let pid = home.only_daemon();
        send(pid);
        eventually(&format!("background daemon exits on {expected}"), || {
            !is_running(pid)
        });
        assert!(
            home.file("sock").is_none(),
            "{expected}: socket stayed behind"
        );
        let log = home.log();
        assert!(
            log.contains(&format!("stopped, as {expected}")),
            "{expected}: missing stop record in daemon log:\n{log}"
        );
    }
}

/// A background daemon that fails while binding its listener records the serve
/// error in its unfiltered `RECORD_TARGET` stop record.
#[test]
fn a_daemon_that_fails_to_serve_records_the_error() {
    let home = Home::new();
    let occupied = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = occupied.local_addr().unwrap().port();
    let token_dir = tempfile::tempdir().unwrap();
    let token_file = token_dir.path().join("token");
    std::fs::write(&token_file, "test-token\n").unwrap();

    let output = home
        .vlie()
        .args([
            "daemon",
            "start",
            "--listen",
            &format!("tcp://127.0.0.1:{port}"),
            "--token-file",
        ])
        .arg(&token_file)
        .output()
        .unwrap();
    assert!(
        !output.status.success(),
        "daemon unexpectedly bound occupied port {port}: {output:?}"
    );
    let log = home.log();
    assert!(
        log.contains("stopped, as serving failed:"),
        "missing serve-failure stop record in daemon log:\n{log}"
    );
    drop(occupied);
}
