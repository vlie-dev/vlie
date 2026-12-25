// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The background daemon as its clients see it (`SPC-0755`): one per user and
//! build, started by the first command that needs it (`REQ-0761`), avoided on
//! request (`REQ-0762`), gone once idle (`REQ-0763`), and otherwise not to be
//! told from a run without it (`REQ-0768`).

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use self::process::{is_running, kill};

mod ends;
mod parity;
pub(crate) mod process;

/// How long anything a test waits for may take on a loaded machine.
const PATIENCE: Duration = Duration::from_secs(60);

/// What a session logs unless told otherwise, and the calls the daemon runs.
pub(crate) const LOG_FILTER: &str = "warn,vlied::daemon=debug";

/// A run directory of a test's own, with its own configuration and cache, so
/// its clients share a daemon with no other test and none of the user's.
pub(crate) struct Home {
    dir: tempfile::TempDir,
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
            dir: short_directory(),
            idle_secs,
        }
    }

    /// `vlie`, using this home's daemon.
    pub(crate) fn vlie(&self) -> Command {
        self.configured(crate::vlie_bin())
    }

    /// `program`, in this home's environment. The daemon it starts logs each
    /// call it runs, for [`answered`](Self::answered).
    pub(crate) fn configured(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut program = Command::new(program);
        program
            .env("VLIE_DAEMON_DIR", self.dir.path())
            .env("XDG_CONFIG_HOME", self.dir.path().join("config"))
            .env("XDG_CACHE_HOME", self.dir.path().join("cache"))
            .env("VLIE_LOG", LOG_FILTER)
            .env_remove("VLIE_NO_DAEMON")
            .env_remove("VLIE_DAEMON_ADDR")
            .env_remove("VLIE_DAEMON_IDLE_SECS");
        if let Some(secs) = self.idle_secs {
            program.env("VLIE_DAEMON_IDLE_SECS", secs);
        }
        program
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
        let log = self.file("log").map(std::fs::read_to_string);
        log.transpose().unwrap().unwrap_or_default()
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

/// A directory of the test's own that only the user can write to, short and
/// free of links, because a socket's path has little room.
fn short_directory() -> tempfile::TempDir {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        let tmp = Path::new("/tmp").canonicalize().unwrap();
        tempfile::Builder::new()
            .prefix("vlie")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(tmp)
            .unwrap()
    }
    #[cfg(windows)]
    tempfile::tempdir().unwrap()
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
    vlie.args(["check", "--quiet"])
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
/// a command that has no use for one. An address says that the daemon is
/// elsewhere, whatever it holds.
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
    for vlie in [
        flag,
        with("VLIE_NO_DAEMON", "1"),
        with("VLIE_DAEMON_ADDR", "elsewhere:1"),
        with("VLIE_DAEMON_ADDR", ""),
    ] {
        assert_checked(&check(vlie, project.path()));
    }
    let version = home.vlie().arg("version").output().unwrap();
    assert!(version.status.success(), "{version:?}");
    assert!(!home.run_dir().exists());
}

/// REQ-0763: the idle time runs from the end of the last connection, and an
/// open one holds it off however long it is silent.
#[test]
fn an_idle_daemon_leaves_and_a_connected_client_keeps_it() {
    let home = Home::idle_after(None);
    let config = home.dir.path().join("config/vlie");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("config.toml"),
        "[daemon]\nidle_timeout_secs = 1\n",
    )
    .unwrap();

    let mut held = hold(home.vlie());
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
fn hold(vlie: Command) -> Child {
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
    let input = held.stdin.as_mut().unwrap();
    input.write_all(b"class A {}\n").unwrap();
    input.write_all(&vec![b'\n'; 4 * 1024 * 1024]).unwrap();
    held
}
