// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The background daemon as its clients see it (`SPC-0755`): one per user and
//! build, started by the first command that needs it (`REQ-0761`), avoided on
//! request (`REQ-0762`), gone once idle (`REQ-0763`), and otherwise not to be
//! told from a run without it (`REQ-0768`).

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use vlie_testsuite::RuntimeDir;

use self::process::{is_running, kill};

mod address;
mod ends;
mod log;
mod management;
mod mcp;
mod memory;
mod parity;
pub(crate) mod process;
mod trace;
#[cfg(vlie_test_upgrade_build)]
mod upgrade;
mod worktrees;

/// How long anything a test waits for may take on a loaded machine.
const PATIENCE: Duration = Duration::from_secs(60);

/// What a session logs unless told otherwise, and the calls the daemon runs.
pub(crate) const LOG_FILTER: &str = "warn,vlied::daemon=debug";

/// A run directory of a test's own, with its own configuration and cache, so
/// its clients share a daemon with no other test and none of the user's.
pub(crate) struct Home {
    dir: RuntimeDir,
    idle_secs: Option<&'static str>,
}

impl Home {
    /// A home whose daemon stays for the whole test.
    pub(crate) fn new() -> Self {
        Self::idle_after(Some("600"))
    }

    /// A home whose daemon leaves after `idle_secs` seconds, or when the
    /// user's configuration says.
    fn idle_after(idle_secs: Option<&'static str>) -> Self {
        Self {
            dir: RuntimeDir::new(),
            idle_secs,
        }
    }

    /// The directory this home's daemon runs in.
    pub(crate) fn runtime(&self) -> &RuntimeDir {
        &self.dir
    }

    /// `vlie`, using this home's daemon.
    pub(crate) fn vlie(&self) -> Command {
        self.configured(crate::vlie_bin())
    }

    /// `program`, in this home's environment. The daemon it starts logs each
    /// call it runs, for [`answered`](Self::answered).
    pub(crate) fn configured(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut program = Command::new(program);
        self.dir.configure(&mut program);
        program.env("VLIE_LOG", LOG_FILTER);
        if let Some(secs) = self.idle_secs {
            program.env("VLIE_DAEMON_IDLE_SECS", secs);
        }
        program
    }

    /// Starts a check of `project` that holds every batch worker, and waits
    /// until it does. It goes on once `.vlie-probe-release` is there.
    fn saturate(&self, project: &Path) -> Child {
        let mut check = self
            .vlie()
            .args([
                "check",
                "--all",
                "--no-sync",
                "--jobs",
                "0",
                "--session-probe",
                "saturate",
                "--project",
            ])
            .arg(project)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut ready = Vec::new();
        let stderr = check.stderr.as_mut().unwrap();
        while !ready.ends_with(b"session batch saturated\n") {
            let mut byte = [0];
            assert_eq!(stderr.read(&mut byte).unwrap(), 1, "check ended: {ready:?}");
            ready.push(byte[0]);
        }
        check
    }

    /// The simulated source of memory pressure, which Linux daemons watch.
    #[cfg(target_os = "linux")]
    fn pressure_file(&self) -> PathBuf {
        self.dir.path().join("pressure")
    }

    /// Write `text` as the user's configuration.
    fn configure(&self, text: &str) {
        let config = self.dir.path().join("config/vlie");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(config.join("config.toml"), text).unwrap();
    }

    /// Where the daemon keeps its files, once a command wanted one.
    fn run_dir(&self) -> PathBuf {
        self.dir.path().join("vlie")
    }

    /// The daemon's file with `extension`, once there is one.
    fn file(&self, extension: &str) -> Option<PathBuf> {
        std::fs::read_dir(self.run_dir())
            .ok()?
            .map(|entry| entry.unwrap().path())
            .find(|path| path.extension().is_some_and(|e| e == extension))
    }

    pub(crate) fn log(&self) -> String {
        std::fs::read_dir(self.run_dir())
            .into_iter()
            .flatten()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "log"))
            .map(|path| std::fs::read_to_string(path).unwrap())
            .collect()
    }

    /// How many calls this home's daemons ran. A call that has started is
    /// never run another way, so one that ended well was answered there.
    pub(crate) fn answered(&self) -> usize {
        self.log().matches(" runs a ").count()
    }

    /// The process of every daemon this home ever had, by its log.
    fn daemons(&self) -> Vec<u32> {
        self.log()
            .lines()
            .filter(|line| line.contains("started process="))
            .filter_map(|line| {
                let (_, rest) = line.split_once("process=")?;
                rest.split(' ').next()?.parse().ok()
            })
            .collect()
    }

    /// The one daemon this home ever had, which still runs.
    pub(crate) fn only_daemon(&self) -> u32 {
        // A daemon takes connections, which is what a start waits for,
        // shortly before it logs that it started.
        eventually("a daemon logs that it started", || {
            !self.daemons().is_empty()
        });
        let daemons = self.daemons();
        assert_eq!(daemons.len(), 1, "one daemon was started: {}", self.log());
        assert!(is_running(daemons[0]), "it runs: {}", self.log());
        daemons[0]
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        for daemon in self.daemons() {
            kill(daemon);
        }
    }
}

pub(crate) fn eventually(what: &str, mut holds: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !holds() {
        assert!(Instant::now() < deadline, "not in time: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A project with one clean file and one syntax error, so `check` has a
/// finding and `fmt` something to change.
fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("A.java"), "class   A {}\n").unwrap();
    std::fs::write(dir.path().join("B.java"), "class B {").unwrap();
    dir
}

fn check(mut vlie: Command, project: &Path) -> Output {
    vlie.args(["check", "--all", "--quiet", "--project"])
        .arg(project)
        .output()
        .expect("vlie runs")
}

fn assert_checked(output: &Output) {
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(!output.stdout.is_empty(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
}

/// REQ-0761: a user or a service manager can start the daemon ahead of any
/// client, and a second start finds the first.
#[test]
fn the_engine_starts_its_daemon_by_itself() {
    let (home, project) = (Home::new(), project());
    for _ in 0..2 {
        let started = home
            .configured(crate::vlied_beside(&crate::vlie_bin()))
            .arg("--background")
            .output()
            .unwrap();
        assert!(started.status.success(), "{started:?}");
        assert!(started.stderr.is_empty(), "{started:?}");
        home.only_daemon();
    }
    assert_checked(&check(home.vlie(), project.path()));
    home.only_daemon();
    assert_eq!(home.answered(), 1, "{}", home.log());
}

/// Ten clients of `home` at once.
fn check_together(home: &Home, project: &Path) {
    std::thread::scope(|scope| {
        let checks: Vec<_> = (0..10)
            .map(|_| scope.spawn(|| check(home.vlie(), project)))
            .collect();
        for check in checks {
            assert_checked(&check.join().unwrap());
        }
    });
}

/// REQ-0761: one daemon answers all ten, and the checks that come after them.
#[test]
fn clients_that_start_together_share_one_daemon_with_later_ones() {
    let (home, project) = (Home::new(), project());
    check_together(&home, project.path());
    let daemon = home.only_daemon();
    assert_eq!(home.answered(), 10, "{}", home.log());
    for later in 1..=2 {
        assert_checked(&check(home.vlie(), project.path()));
        assert_eq!(home.only_daemon(), daemon);
        assert_eq!(home.answered(), 10 + later, "{}", home.log());
    }
}

/// REQ-0771: what a killed daemon leaves behind stops nobody, and clients
/// that find it together replace the daemon once and are answered by the new
/// one.
#[test]
fn a_killed_daemon_is_replaced() {
    let (home, project) = (Home::new(), project());
    assert_checked(&check(home.vlie(), project.path()));
    assert_eq!(home.answered(), 1, "{}", home.log());
    let killed = home.only_daemon();
    kill(killed);
    eventually("the daemon ends", || !is_running(killed));
    if cfg!(unix) {
        assert!(home.file("sock").is_some(), "its socket stays behind");
    }

    check_together(&home, project.path());
    let daemons = home.daemons();
    assert_eq!(daemons.len(), 2, "{}", home.log());
    assert!(is_running(daemons[1]), "{}", home.log());
    assert_eq!(home.answered(), 1 + 10, "{}", home.log());
}

/// REQ-0762: each way to do without the daemon starts none, and neither does
/// a command that has no use for one.
#[test]
fn a_run_without_the_daemon_starts_none() {
    let (home, project) = (Home::new(), project());
    let with = |name: &str, value: &str| {
        let mut vlie = home.vlie();
        vlie.env(name, value);
        vlie
    };
    let mut flag = home.vlie();
    flag.arg("--no-daemon");
    for vlie in [flag, with("VLIE_NO_DAEMON", "1")] {
        assert_checked(&check(vlie, project.path()));
    }
    let version = home.vlie().arg("version").output().unwrap();
    assert!(version.status.success(), "{version:?}");
    assert!(!home.run_dir().exists());
}

#[test]
fn daemon_user_configuration_controls_forwarding_and_workspace_keys_warn() {
    let (home, project) = (Home::new(), project());
    let config = home.dir.path().join("config/vlie");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("config.toml"), "[daemon]\nenabled = false\n").unwrap();
    std::fs::write(
        project.path().join(".vlie.toml"),
        "[daemon]\nenabled = true\n",
    )
    .unwrap();
    let output = check(home.vlie(), project.path());
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("[daemon] in workspace configuration")
    );
    assert!(!home.run_dir().exists());
    let forwarded = || {
        home.vlie()
            .env("VLIE_DAEMON_ENABLED", "true")
            .args(["check", "--all", "--no-sync", "--project"])
            .arg(project.path())
            .output()
            .unwrap()
    };
    let assert_warning = |output: &Output, warm: bool, warning: bool| {
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            stderr
                .matches("[daemon] in workspace configuration")
                .count(),
            usize::from(warning),
            "{stderr}"
        );
        assert_eq!(stderr.contains("Warm run"), warm, "{stderr}");
    };
    assert_warning(&forwarded(), false, true);
    let daemon = home.only_daemon();
    assert_warning(&forwarded(), true, true);
    // Changing only the daemon table keeps the workspace bootstrap warm.
    std::fs::write(project.path().join(".vlie.toml"), "").unwrap();
    assert_warning(&forwarded(), true, false);
    std::fs::write(
        project.path().join(".vlie.toml"),
        "[daemon]\nenabled = false\n",
    )
    .unwrap();
    assert_warning(&forwarded(), true, true);
    // Actual workspace settings still invalidate the bootstrap.
    std::fs::write(
        project.path().join(".vlie.toml"),
        "[daemon]\nenabled = false\n[analysis]\njobs = 1\n",
    )
    .unwrap();
    assert_warning(&forwarded(), false, true);
    assert_warning(&forwarded(), true, true);
    // Removing the actual config file can invalidate the bootstrap path.
    std::fs::remove_file(project.path().join(".vlie.toml")).unwrap();
    assert_warning(&forwarded(), false, false);
    assert_eq!(home.only_daemon(), daemon);
    assert_eq!(home.answered(), 7);
}

#[test]
fn daemon_background_startup_ignores_relative_user_roots_and_installs_log_level() {
    let (home, project) = (Home::idle_after(None), project());
    let absolute_home = home.dir.path().join("home");
    let config = absolute_home.join(".config/vlie");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("config.toml"),
        "[daemon]\nidle_timeout_secs = 37\nlog_level = 'info'\n",
    )
    .unwrap();
    let decoy = project.path().join("relative/vlie");
    std::fs::create_dir_all(&decoy).unwrap();
    std::fs::write(decoy.join("config.toml"), "[daemon]\nenabled = false\n").unwrap();

    let mut command = home.vlie();
    command
        .current_dir(project.path())
        .env("XDG_CONFIG_HOME", "relative")
        .env("HOME", absolute_home);
    // Relative environment paths require a worker with its own log filter.
    assert_checked(&check(command, project.path()));
    home.only_daemon();
    let log = home.log();
    assert!(log.contains("idle_secs=37"), "{log}");
    assert!(!log.contains(" runs a "), "{log}");
}

#[test]
fn daemon_startup_uses_environment_log_level_and_legacy_filter() {
    for (file_level, level, vlie_log, rust_log, debug, session_info) in [
        (
            "[daemon]\nlog_level = 'info'\n",
            Some("debug"),
            Some("info"),
            None,
            true,
            true,
        ),
        (
            "[daemon]\nlog_level = 'info'\n",
            None,
            Some(LOG_FILTER),
            None,
            false,
            true,
        ),
        ("[daemon]\n", None, Some(LOG_FILTER), None, true, false),
        ("[daemon]\n", None, None, Some(LOG_FILTER), true, false),
        ("[daemon]\n", None, None, None, false, false),
        (
            "[daemon]\n",
            None,
            Some("info"),
            Some(LOG_FILTER),
            false,
            true,
        ),
    ] {
        let (home, project) = (Home::new(), project());
        home.configure(file_level);
        let mut command = home.vlie();
        for (key, value) in [
            ("VLIE_DAEMON_LOG_LEVEL", level),
            ("VLIE_LOG", vlie_log),
            ("RUST_LOG", rust_log),
        ] {
            if let Some(value) = value {
                command.env(key, value);
            } else {
                command.env_remove(key);
            }
        }
        let output = check(command, project.path());
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("error[J01004]"), "{stdout}");
        assert!(!stdout.contains("running command"), "{stdout}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            stderr.contains("INFO running command"),
            session_info,
            "{stderr}"
        );
        if !session_info {
            assert!(stderr.is_empty(), "{stderr}");
        }
        home.only_daemon();
        assert_eq!(home.answered(), usize::from(debug), "{}", home.log());
    }
}

/// REQ-0763: the idle time runs from the end of the last connection, and an
/// open one holds it off however long it is silent.
#[test]
fn an_idle_daemon_leaves_and_a_connected_client_keeps_it() {
    let home = Home::idle_after(None);
    home.configure("[daemon]\nidle_timeout_secs = 1\n");

    let mut held = hold(home.vlie(), "daemon fmt --stdin");
    let daemon = home.only_daemon();
    std::thread::sleep(Duration::from_millis(2500));
    assert!(is_running(daemon), "it left its client: {}", home.log());

    drop(held.stdin.take());
    assert!(held.wait_with_output().unwrap().status.success());
    eventually("the daemon leaves", || !is_running(daemon));
    assert!(home.file("sock").is_none(), "its socket is gone");
    assert!(home.log().contains("stopped"), "{}", home.log());
}

/// REQ-0763, REQ-0771: a client that connects while the daemon leaves is
/// answered by that daemon or by the next, never by none.
#[test]
fn clients_that_meet_a_leaving_daemon_are_answered_by_one() {
    const CLIENTS: usize = 4;
    const CHECKS: usize = 8;

    let (home, project) = (Home::idle_after(Some("0")), project());
    std::thread::scope(|scope| {
        for _ in 0..CLIENTS {
            scope.spawn(|| {
                for _ in 0..CHECKS {
                    assert_checked(&check(home.vlie(), project.path()));
                }
            });
        }
    });
    assert_eq!(home.answered(), CLIENTS * CHECKS, "{}", home.log());
    // Each found the address free before it listened there.
    eventually("the last one leaves", || {
        home.daemons().iter().all(|&daemon| !is_running(daemon))
    });
    let log = home.log();
    assert_eq!(
        log.matches("started process=").count(),
        log.matches("stopped, as").count(),
        "{log}"
    );
}

/// Starts a command that runs until its input ends, and waits until it has
/// started.
fn hold(vlie: Command, case: &str) -> Child {
    use std::io::Write as _;

    let mut vlie = vlie;
    let mut held = vlie
        .args(["fmt", "--stdin", "--language", "java"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // More than the pipes and queues in between hold, so the write returns
    // only once the command reads.
    let mut input = held.stdin.take().unwrap();
    let (ready, written) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = input
            .write_all(b"class A {}\n")
            .and_then(|()| input.write_all(&vec![b'\n'; 4 * 1024 * 1024]));
        let _ = ready.send((input, result));
    });
    match written.recv_timeout(Duration::from_secs(20)) {
        Ok((input, Ok(()))) => held.stdin = Some(input),
        result => {
            let _ = held.kill();
            panic!("{case}: writing input did not complete: {result:?}");
        }
    }
    held
}

/// REQ-8851, REQ-3225: the client hands its standard input to a `check
/// --stdin` run by the daemon, and the next check of the workspace doesn't
/// see that text.
#[test]
fn a_stdin_check_runs_through_the_daemon() {
    use std::io::Write as _;

    let home = Home::new();
    let project = project();
    std::fs::write(project.path().join(".vlie.toml"), "").unwrap();
    let mut child = home
        .vlie()
        .current_dir(project.path())
        .args(["check", "--stdin", "--language", "java", "--quiet"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"class C {").unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("<stdin>"), "{stdout}");
    assert!(!stdout.contains("B.java"), "{stdout}");
    let output = check(home.vlie(), project.path());
    assert_checked(&output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains("<stdin>"), "{stdout}");
}

/// REQ-0668 and REQ-0722: a proposed source is private to its call.
#[test]
fn overlay_check_is_isolated_and_matches_standalone() {
    use std::io::Write as _;

    let home = Home::new();
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    std::fs::write(root.join("A.java"), "class A {}\n").unwrap();
    assert!(check(home.vlie(), root).status.success());
    let proposed = "class A { int n = \"bad\"; }";
    std::fs::write(root.join("proposed.txt"), proposed).unwrap();
    let args = ["check", "--quiet", "--no-sync", "--overlay", "A.java=-"];
    let run = |mut command: Command| {
        let mut child = command
            .current_dir(root)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(proposed.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    let daemon = run(home.vlie());
    let standalone = run(crate::vlie_command());
    assert_eq!(daemon.status.code(), Some(1), "{daemon:?}");
    assert_eq!(daemon.status, standalone.status);
    assert_eq!(daemon.stdout, standalone.stdout);
    let retained = home
        .vlie()
        .current_dir(root)
        .args([
            "check",
            "--quiet",
            "--no-sync",
            "--overlay",
            "A.java=proposed.txt",
        ])
        .output()
        .unwrap();
    assert_eq!(retained.status, standalone.status);
    assert_eq!(retained.stdout, standalone.stdout);
    assert!(check(home.vlie(), root).status.success());
    assert_eq!(
        std::fs::read_to_string(root.join("A.java")).unwrap(),
        "class A {}\n"
    );
}

/// REQ-0760 and REQ-0766: independent roots stay warm and disk edits are
/// visible on the next call, even when the requests arrive together.
#[test]
fn workspace_checks_stay_warm_and_see_disk_edits() {
    let home = Home::new();
    let projects = [project(), project(), project()];
    for project in &projects {
        assert_checked(&check(home.vlie(), project.path()));
    }
    std::fs::write(projects[0].path().join("B.java"), "class B {}\n").unwrap();
    std::thread::scope(|scope| {
        let calls: Vec<_> = projects
            .iter()
            .map(|project| {
                scope.spawn(|| {
                    home.vlie()
                        .args(["check", "--all", "--no-sync", "--project"])
                        .arg(project.path())
                        .output()
                        .unwrap()
                })
            })
            .collect();
        for (index, call) in calls.into_iter().enumerate() {
            let answer = call.join().unwrap();
            assert_eq!(
                answer.status.code(),
                Some(i32::from(index != 0)),
                "{answer:?}"
            );
            assert!(
                String::from_utf8_lossy(&answer.stderr).contains("Warm run"),
                "{answer:?}"
            );
        }
    });
    home.only_daemon();
}

/// The benchmark uses service requests on the same session as `check`.
#[test]
fn service_queries_reuse_a_checked_workspace() {
    let home = Home::new();
    let project = tempfile::tempdir().unwrap();
    let source = "class A { public void member() {} void use() { member(); } }";
    let file = project.path().join("A.java");
    std::fs::write(&file, source).unwrap();
    let checked = check(home.vlie(), project.path());
    assert!(checked.status.success(), "{checked:?}");
    let offset = source.find("member").unwrap().to_string();
    for (operation, expected) in [
        ("references", Some(2)),
        ("rename", Some(2)),
        ("symbols", None),
    ] {
        let answer = home
            .vlie()
            .args(["bench", "query"])
            .arg(project.path())
            .arg(operation)
            .arg("--file")
            .arg(&file)
            .args(["--offset", &offset])
            .output()
            .unwrap();
        assert!(answer.status.success(), "{answer:?}");
        assert!(
            String::from_utf8_lossy(&answer.stderr).contains("Warm run"),
            "{answer:?}"
        );
        let count = String::from_utf8_lossy(&answer.stdout)
            .trim()
            .parse::<usize>()
            .unwrap();
        if let Some(expected) = expected {
            assert_eq!(count, expected);
        } else {
            assert!(count > 0);
        }
    }
}

/// The warm path reports skipped and refused extensions exactly as a fresh
/// process, including when trust changes and the daemon log filter is enabled.
#[test]
fn a_warm_check_reports_extension_refusals_once() {
    let home = Home::new();
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("A.java"), "class A {}").unwrap();
    let extension = project.path().join(".vlie/extensions/bad");
    std::fs::create_dir_all(&extension).unwrap();
    std::fs::write(extension.join("vlie-extension.toml"), "bad").unwrap();
    for (trust_command, warning) in [
        (None, "Workspace extensions skipped until trusted:"),
        (Some("--grant"), "wasn't loaded"),
        (
            Some("--revoke"),
            "Workspace extensions skipped until trusted:",
        ),
    ] {
        if let Some(trust_command) = trust_command {
            let trust = home
                .vlie()
                .args(["trust", trust_command])
                .arg(project.path())
                .output()
                .unwrap();
            assert!(trust.status.success(), "{trust:?}");
        }
        let cold = check(
            {
                let mut command = home.vlie();
                command.args(["--no-daemon", "--format", "json"]);
                command
            },
            project.path(),
        );
        assert!(cold.status.success());
        assert_eq!(
            String::from_utf8_lossy(&cold.stderr)
                .matches(warning)
                .count(),
            1
        );
        for _ in 0..2 {
            let mut command = home.vlie();
            command.args(["--format", "json"]);
            let answer = check(command, project.path());
            assert_eq!(answer.status, cold.status);
            assert_eq!(answer.stderr, cold.stderr);
            assert_eq!(answer.stdout, cold.stdout);
        }
    }
    std::fs::remove_dir_all(&extension).unwrap();
    let mut command = home.vlie();
    command.args(["--format", "json"]);
    let answer = check(command, project.path());
    assert!(answer.status.success());
    assert!(!String::from_utf8_lossy(&answer.stderr).contains("Workspace extensions skipped"));
    assert!(!String::from_utf8_lossy(&answer.stdout).contains("skipped_extensions"));
}

/// REQ-0760: scheduling and severity are inputs of each call, so changing
/// them preserves both the analysis session and the standalone answer.
#[test]
fn alternating_check_options_keep_the_session_warm() {
    let home = Home::new();
    let project = tempfile::tempdir().unwrap();
    std::fs::write(
        project.path().join("A.java"),
        "class A { boolean bad = 1; }",
    )
    .unwrap();
    std::fs::write(
        project.path().join("W.kt"),
        "class Consumer<in T>\nclass S\nfun f(): Consumer<in S>? = null\n",
    )
    .unwrap();
    let mut reports = Vec::new();
    for (index, options) in [
        &[][..],
        &["--min-severity", "error"],
        &[],
        &["--jobs", "2"],
        &[],
    ]
    .into_iter()
    .enumerate()
    {
        let run = |mut command: Command| {
            command
                .args(["check", "--no-sync", "--format", "json", "--project"])
                .arg(project.path())
                .args(options)
                .output()
                .unwrap()
        };
        let warm = run(home.vlie());
        let mut alone = home.vlie();
        alone.arg("--no-daemon");
        let cold = run(alone);
        assert_eq!(warm.status, cold.status, "{warm:?}");
        assert_eq!(warm.stdout, cold.stdout, "{options:?}");
        let stderr = String::from_utf8_lossy(&warm.stderr);
        assert!(
            stderr.contains(if index == 0 { "Cold run" } else { "Warm run" }),
            "{stderr}"
        );
        if options.contains(&"--jobs") {
            assert!(stderr.contains("2 workers"), "{stderr}");
        }
        reports.push(warm.stdout);
    }
    assert_ne!(
        reports[0], reports[1],
        "the severity floor must change the answer"
    );
    assert_eq!(reports[0], reports[2]);
    assert_eq!(reports[0], reports[3]);
    assert_eq!(reports[0], reports[4]);
    assert_eq!(
        home.log()
            .matches("this process runs a command call")
            .count(),
        5
    );
}

/// REQ-0760: contain an actual check panic in the daemon and rebuild just its
/// session, while checks in two other sessions retain their analysis.
#[test]
fn a_panicked_daemon_check_discards_only_its_workspace() {
    let home = Home::new();
    let roots = [project(), project(), project()];
    let run = |root: &Path, probe: &[&str]| {
        home.vlie()
            .args(["check", "--all", "--no-sync", "--project"])
            .arg(root)
            .args(probe)
            .output()
            .unwrap()
    };
    for root in &roots {
        assert_eq!(run(root.path(), &[]).status.code(), Some(1));
    }
    let panic = std::thread::scope(|scope| {
        let first = scope.spawn(|| run(roots[0].path(), &["--session-probe", "panic"]));
        let second = scope.spawn(|| run(roots[1].path(), &[]));
        let third = scope.spawn(|| run(roots[2].path(), &[]));
        for call in [second, third] {
            let output = call.join().unwrap();
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            assert!(
                String::from_utf8_lossy(&output.stderr).contains("Warm run"),
                "{output:?}"
            );
            assert!(
                !String::from_utf8_lossy(&output.stderr).contains("panicked"),
                "{output:?}"
            );
        }
        first.join().unwrap()
    });
    assert_eq!(panic.status.code(), Some(2), "{panic:?}");
    assert!(
        String::from_utf8_lossy(&panic.stderr)
            .contains("Error: internal failure; the analysis panicked"),
        "{panic:?}"
    );
    for expected in ["Cold run", "Warm run"] {
        let output = run(roots[0].path(), &[]);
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
        8
    );
}

/// REQ-0766: class directories and equal-length jars can change without
/// altering the timestamp of their classpath entry.
#[test]
fn changed_classpath_content_invalidates_the_daemon_session() {
    use std::io::Write as _;
    let javac = std::env::var_os("JAVA_HOME")
        .map(PathBuf::from)
        .map(|home| {
            home.join("bin")
                .join(format!("javac{}", std::env::consts::EXE_SUFFIX))
        })
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from("javac"));
    if !Command::new(&javac)
        .arg("-version")
        .output()
        .is_ok_and(|output| output.status.success())
    {
        assert!(
            std::env::var_os("CI").is_none(),
            "CI requires javac for the classpath freshness fixture"
        );
        eprintln!("test skipped: no javac");
        return;
    }
    let home = Home::new();
    let dependency = tempfile::tempdir().unwrap();
    let java = dependency.path().join("Library.java");
    let classes = dependency.path().join("classes");
    std::fs::create_dir(&classes).unwrap();
    let jar = dependency.path().join("library.jar");
    let compile = |method: &str| {
        std::fs::write(
            &java,
            format!("package dep; public class Library {{ public void {method}() {{}} }}"),
        )
        .unwrap();
        let output = Command::new(&javac)
            .args(["-g:none", "-d"])
            .arg(&classes)
            .arg(&java)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
        zip.start_file(
            "dep/Library.class",
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
        zip.write_all(&std::fs::read(classes.join("dep/Library.class")).unwrap())
            .unwrap();
        zip.finish().unwrap();
    };
    compile("foo");
    // Let the original jar settle so the bootstrap can cache its status stamp.
    std::thread::sleep(Duration::from_millis(1100));
    let roots = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    for (root, archive) in roots.iter().zip([&classes, &jar]) {
        let src = root.path().join("src");
        std::fs::create_dir(&src).unwrap();
        std::fs::write(
            src.join("Use.java"),
            "import dep.Library; class Use { void f() { new Library().foo(); } }",
        )
        .unwrap();
        std::fs::create_dir(root.path().join(".vlie")).unwrap();
        let model = serde_json::json!({"version": 2,
            "model_features": vlie_project::MODEL_FEATURES,
            "build_files": {},
            "modules": [{
            "id": ":app", "path": ".", "source_roots": [{"path": src, "kind": "source", "language": "java", "generated": false}],
            "dependencies": [{"id": "dep:library:1", "group": "dep", "artifact": "library", "version": "1", "path": archive, "scope": "compile"}]
        }]});
        std::fs::write(root.path().join(".vlie/project.json"), model.to_string()).unwrap();
        for expected in ["Cold run", "Warm run"] {
            let output = home
                .vlie()
                .args(["check", "--all", "--no-sync", "--project"])
                .arg(root.path())
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            assert!(
                String::from_utf8_lossy(&output.stderr).contains(expected),
                "{output:?}"
            );
        }
    }
    let old_dir = classes.metadata().unwrap();
    let old_jar = jar.metadata().unwrap();
    compile("bar");
    assert_eq!(old_dir.len(), classes.metadata().unwrap().len());
    assert_eq!(
        old_dir.modified().unwrap(),
        classes.metadata().unwrap().modified().unwrap()
    );
    assert_eq!(old_jar.len(), jar.metadata().unwrap().len());
    std::fs::File::options()
        .write(true)
        .open(&jar)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(old_jar.modified().unwrap()))
        .unwrap();
    for root in &roots {
        let output = home
            .vlie()
            .args(["check", "--all", "--no-sync", "--project"])
            .arg(root.path())
            .output()
            .unwrap();
        let cold = home
            .vlie()
            .args(["--no-daemon", "check", "--all", "--no-sync", "--project"])
            .arg(root.path())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(output.status, cold.status);
        assert_eq!(output.stdout, cold.stdout);
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("J06005"),
            "{output:?}"
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("Cold run"),
            "{output:?}"
        );
        let warm = home
            .vlie()
            .args(["check", "--all", "--no-sync", "--project"])
            .arg(root.path())
            .output()
            .unwrap();
        assert_eq!(warm.stdout, cold.stdout);
        assert!(
            String::from_utf8_lossy(&warm.stderr).contains("Warm run"),
            "{warm:?}"
        );
    }
    home.only_daemon();
}

#[test]
fn agent_hook_checks_edited_sources_and_new_dependent_errors() {
    hook_checks_source(
        "java",
        "java",
        "class Api { void work() {} }",
        "class Api { void changed() {} }",
        "class Caller { void f() { new Api().work(); missing(); } }",
        "class Other { void g() { missing(); } }",
    );
    hook_checks_source(
        "java",
        "java",
        "class Api { void close() {} }",
        "class Api { void changed() {} }",
        "class Caller { void f() { new Api().close(); missing(); } }",
        "class Other { void g() { missing(); } }",
    );
    hook_checks_source(
        "java",
        "java",
        "class Api { void iterator() {} }",
        "class Api { void changed() {} }",
        "class Caller { void f() { new Api().iterator(); missing(); } }",
        "class Other { void g() { missing(); } }",
    );
    hook_checks_source(
        "kt",
        "kotlin",
        "class Api { operator fun plus(other: Api): Api = this }",
        "class Api { fun changed() {} }",
        "class Caller { fun f() { Api() + Api(); missing() } }",
        "class Other { fun g() { missing() } }",
    );
    hook_checks_source(
        "kt",
        "kotlin",
        "class Api { fun one() {} }",
        "class Api { operator fun plus(other: Api): Api = this }",
        "class Caller { fun f() { Api().one(); missing() } }",
        "class Other { fun g() { missing() } }",
    );
    hook_checks_source(
        "kt",
        "kotlin",
        "class Api { fun work() {} }",
        "class Api { fun changed() {} }",
        "class Caller { fun f() { Api().work(); missing() } }",
        "class Other { fun g() { missing() } }",
    );
}

fn hook_checks_source(
    extension: &str,
    language: &str,
    before: &str,
    after: &str,
    caller: &str,
    other: &str,
) {
    use std::io::Write as _;

    let home = Home::new();
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let src = dir.join("src");
    std::fs::create_dir(&src).unwrap();
    std::fs::create_dir(dir.join(".vlie")).unwrap();
    let model = serde_json::json!({"version": 2,
        "model_features": vlie_project::MODEL_FEATURES,
        "build_files": {},
        "modules": [{
        "id": ":app", "path": ".", "source_roots": [{"path": src, "kind": "source", "language": language, "generated": false}], "dependencies": []
    }]});
    let api = src.join(format!("Api.{extension}"));
    std::fs::write(&api, after).unwrap();
    std::fs::write(src.join(format!("Caller.{extension}")), caller).unwrap();
    std::fs::write(src.join(format!("Other.{extension}")), other).unwrap();
    let event = serde_json::json!({"cwd": dir, "tool_input": {"file_path": api, "old_string": before, "new_string": after}});
    let path_event = serde_json::json!({"cwd": dir, "paths": [api]});
    let hook = |timeout: &str, event: &serde_json::Value| {
        let different_environment = event.get("old_string").is_some();
        let mut command = home.vlie();
        if different_environment {
            command.env("VLIE_HOOK_TEST_EXTRA", "1");
        }
        let mut child = command
            .args(["agent", "hook", "--timeout-ms", timeout])
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        if timeout != "0" {
            input.write_all(event.to_string().as_bytes()).unwrap();
        }
        drop(input);
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    std::fs::write(dir.join(".vlie/project.json"), model.to_string()).unwrap();
    assert!(hook("60000", &event).is_empty(), "untrusted workspace");
    let grant = home
        .vlie()
        .args(["trust", "--grant"])
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(grant.status.success(), "{grant:?}");
    std::fs::remove_file(dir.join(".vlie/project.json")).unwrap();
    assert!(hook("60000", &event).is_empty(), "never synced workspace");
    std::fs::write(dir.join(".vlie/project.json"), model.to_string()).unwrap();
    assert!(hook("0", &event).is_empty(), "expired deadline");
    let diagnostics = hook("60000", &event);
    let mut worker_event = event;
    worker_event["old_string"] = serde_json::json!(before);
    let worker_diagnostics = hook("60000", &worker_event);
    assert!(
        worker_diagnostics.contains(&format!("Caller.{extension}")),
        "{worker_diagnostics}"
    );
    assert!(
        diagnostics.contains(&format!("Caller.{extension}")),
        "{diagnostics}"
    );
    assert!(
        !diagnostics.contains(&format!("Other.{extension}")) && !diagnostics.contains("missing"),
        "{diagnostics}"
    );
    assert!(
        diagnostics.lines().all(|line| line.contains(": error: ")),
        "{diagnostics}"
    );
    std::fs::write(&api, before).unwrap();
    assert!(hook("60000", &path_event).is_empty(), "clean edit");
    std::fs::write(&api, after).unwrap();
    let diagnostics = hook("60000", &path_event);
    assert!(
        diagnostics.contains(&format!("Caller.{extension}")),
        "retained baseline: {diagnostics}"
    );
    assert!(
        hook("60000", &path_event).is_empty(),
        "already observed dependent error"
    );
    if extension == "java" {
        let mut broken = String::from("class Api { void work() { ");
        for number in 0..60 {
            use std::fmt::Write as _;
            write!(broken, "unknown{number}(); ").unwrap();
        }
        broken.push_str("} }");
        std::fs::write(&api, broken).unwrap();
        let limited = hook("60000", &path_event);
        assert_eq!(limited.lines().count(), 50, "{limited}");
        assert!(
            limited
                .lines()
                .all(|line| line.contains("Api.java") && line.contains(": error: "))
        );
    }
}

#[test]
fn agent_hook_deadline_includes_waiting_for_input() {
    let home = Home::new();
    let mut child = home
        .vlie()
        .args(["agent", "hook", "--timeout-ms", "20"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let open_input = child.stdin.take().unwrap();
    let start = Instant::now();
    let output = child.wait_with_output().unwrap();
    drop(open_input);
    assert!(output.status.success());
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
    assert!(start.elapsed() < PATIENCE);
}

#[test]
fn agent_hook_git_baseline_keeps_other_working_tree_edits() {
    use std::io::Write as _;
    let home = Home::new();
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let src = dir.join("src");
    std::fs::create_dir(&src).unwrap();
    std::fs::create_dir(dir.join(".vlie")).unwrap();
    let model = serde_json::json!({"version": 2,
        "model_features": vlie_project::MODEL_FEATURES,
        "build_files": {},
        "modules": [{
        "id": ":app", "path": ".", "source_roots": [{"path": src, "kind": "source", "language": "java", "generated": false}], "dependencies": []
    }]});
    std::fs::write(dir.join(".vlie/project.json"), model.to_string()).unwrap();
    std::fs::write(src.join("Api.java"), "class Api { void work() {} }").unwrap();
    std::fs::write(
        src.join("Caller.java"),
        "class Caller { void f() { new Api().work(); } }",
    )
    .unwrap();
    for args in [
        &["init", "-q"][..],
        &["add", "."],
        &["commit", "-qm", "fixture"],
    ] {
        let output = Command::new("git")
            .current_dir(dir)
            .args([
                "-c",
                "user.name=test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    let grant = home
        .vlie()
        .args(["trust", "--grant"])
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(grant.status.success(), "{grant:?}");
    std::fs::write(
        src.join("Caller.java"),
        "class Caller { void f() { new Api().work(); missing(); } }",
    )
    .unwrap();
    std::fs::write(src.join("Api.java"), "class Api { void changed() {} }").unwrap();
    let refreshed = home
        .vlie()
        .args(["check", "--all", "--no-sync"])
        .current_dir(dir)
        .output()
        .unwrap();
    assert_eq!(refreshed.status.code(), Some(1));
    let event = serde_json::json!({"cwd": dir, "tool_name": "apply_patch", "tool_input": {"command": "*** Begin Patch\n*** Update File: src/Api.java\n*** End Patch"}});
    let mut child = home
        .vlie()
        .args(["agent", "hook", "--agent", "codex", "--timeout-ms", "60000"])
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(event.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let context = response["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(
        context.contains("Caller.java") && !context.contains("missing"),
        "{context}"
    );
    let mut check = home.saturate(dir);
    let answered = home.answered();
    let mut queued = home
        .vlie()
        .args(["agent", "hook", "--timeout-ms", "1000"])
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    queued
        .stdin
        .take()
        .unwrap()
        .write_all(event.to_string().as_bytes())
        .unwrap();
    let timed_out = queued.wait_with_output().unwrap();
    std::fs::write(dir.join(".vlie-probe-release"), "").unwrap();
    assert!(check.wait().unwrap().code().is_some());
    assert!(home.answered() > answered, "hook never reached daemon");
    assert!(
        timed_out.status.success() && timed_out.stdout.is_empty() && timed_out.stderr.is_empty()
    );
}

/// REQ-1140: a sync runs with the environment of the client that asked for
/// it, not with that of the daemon another client started, and only the
/// allowed and the named variables reach the build tool.
#[cfg(unix)]
#[test]
fn a_sync_runs_with_its_clients_allowed_environment() {
    use std::os::unix::fs::PermissionsExt as _;

    let home = Home::new();
    let project = tempfile::tempdir().unwrap();
    let root = project.path().canonicalize().unwrap();
    std::fs::write(root.join("settings.gradle"), "").unwrap();
    std::fs::write(
        root.join(".vlie.toml"),
        "[sync]\nenvironment = ['REPO_TOKEN']\n",
    )
    .unwrap();
    let wrapper = root.join("gradlew");
    std::fs::write(
        &wrapper,
        "#!/bin/sh\ncase \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
         env > env.log\nmkdir -p .vlie\n\
         printf '{\"version\":2,\"build_system\":\"gradle\",\"modules\":[]}' \
         > .vlie/sync-output.json\n",
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    for client in ["terminal", "editor"] {
        let output = home
            .vlie()
            .env("HTTPS_PROXY", format!("http://{client}:3128"))
            .env("REPO_TOKEN", format!("token-of-{client}"))
            .env("UNLISTED", "left-out")
            .args(["sync", "--trust", "--project-dir"])
            .arg(&root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let seen = std::fs::read_to_string(root.join("env.log")).unwrap();
        assert!(
            seen.contains(&format!("HTTPS_PROXY=http://{client}:3128\n")),
            "{seen}"
        );
        assert!(
            seen.contains(&format!("REPO_TOKEN=token-of-{client}\n")),
            "{seen}"
        );
        assert!(!seen.contains("UNLISTED"), "{seen}");
    }
    // Both ran through one daemon.
    home.only_daemon();
}
