// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask pgo prepare`: the training projects with their models.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use clap::Args;

use super::family::{Family, Process, list};
use crate::release::pgo_train::{FilterArgs, selected};
use crate::release::{capture, tools};
use vlie_xtask_core::actions;
use vlie_xtask_core::workspace::workspace_root;

/// How often a project is tried. A repository can refuse a request when there
/// are many.
const ATTEMPTS: u32 = 3;

/// The time between two looks at the processes of a preparation. A list takes
/// about a second on Windows.
const LIST_INTERVAL: Duration = Duration::from_secs(if cfg!(windows) { 5 } else { 2 });

#[derive(Args)]
pub(crate) struct PrepareArgs {
    /// The folder of `tests/toolchains` whose `mise.toml` pins the installed
    /// JDKs of this platform. The first of them runs the builds.
    #[arg(long, env = "TOOLCHAIN")]
    toolchain: String,
    /// The `vlie-corpus` executable. By default Cargo builds and runs it.
    #[arg(long, env = "VLIE_CORPUS")]
    corpus: Option<PathBuf>,
    /// How many projects to prepare at once. Much of a build is waiting for
    /// downloads, and each needs memory for its build tool.
    #[arg(long, default_value_t = 2)]
    jobs: usize,
    #[command(flatten)]
    filter: FilterArgs,
}

/// Syncs each training project. A model names absolute paths of `.jar` files,
/// so the platform that trains prepares them itself. Sets `JAVA_HOME` for the
/// steps after this one.
pub(super) fn run(args: &PrepareArgs) -> Result<()> {
    let root = workspace_root()?;
    let names = selected(&args.filter)?;
    let toolchain = root.join("tests/toolchains").join(&args.toolchain);
    let jdks = tools::pinned_jdks(&toolchain)?;
    let mut homes = Vec::new();
    for jdk in &jdks {
        let mut find = Command::new("mise");
        find.arg("-C").arg(&toolchain).args(["where"]);
        let home = capture(find.arg(format!("java@{jdk}")))
            .with_context(|| format!("the JDK {jdk} is not installed"))?;
        let _ = writeln!(std::io::stdout(), "{jdk}: {home}");
        homes.push(home);
    }
    let (jdk, home) = (
        jdks.first().context("no JDK")?,
        homes.first().context("no JDK")?,
    );
    actions::environment("JAVA_HOME", home)?;

    let unprepared = each(&names, args.jobs, Duration::from_secs(10), |name| {
        let mut command = args.corpus.as_ref().map_or_else(
            || {
                let mut cargo = Command::new("cargo");
                cargo.args([
                    "run",
                    "--locked",
                    "--release",
                    "-p",
                    "vlie-source-conformance-corpus",
                    "--",
                ]);
                cargo
            },
            Command::new,
        );
        command.args(["check-corpus", "--project", name, "--prepare"]);
        command.current_dir(&root).stdin(Stdio::null());
        command.env("JAVA_HOME", home).env("MISE_JAVA_VERSION", jdk);
        attempt(name, &mut command, LIST_INTERVAL, list)
    })?;
    ensure!(
        unprepared.is_empty(),
        "these training projects can't be prepared: {}",
        unprepared.join(" ")
    );
    Ok(())
}

/// Runs one try. The build tools of one that failed can still run and hold a
/// lock in the project, on which the next try would fail too, so they are ended.
/// Processes that this try didn't start are left alone.
fn attempt(
    name: &str,
    command: &mut Command,
    interval: Duration,
    list: impl Fn() -> Result<Vec<Process>>,
) -> Result<()> {
    let mut child = command
        .spawn()
        .with_context(|| format!("starting the preparation of {name}"))?;
    let mut family = Family::of(child.id());
    let mut listed: Option<Instant> = None;
    let status = loop {
        if listed.is_none_or(|time| time.elapsed() >= interval) {
            // A try can succeed without a list. After a failure, `end` needs
            // one and says why there is none.
            if let Ok(all) = list() {
                family.observe(&all);
            }
            listed = Some(Instant::now());
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        thread::sleep(interval.min(Duration::from_millis(100)));
    };
    if status.success() {
        return Ok(());
    }
    let left = family
        .end(list)
        .with_context(|| format!("the preparation of {name} failed: {status}"))?;
    if left.is_empty() {
        bail!("the preparation of {name} failed: {status}");
    }
    bail!(
        "the preparation of {name} failed: {status}. It left the processes {left:?}, which are ended"
    )
}

/// Runs `prepare` for each name, `jobs` at once, and returns the names that
/// failed on every attempt.
fn each(
    names: &[&str],
    jobs: usize,
    pause: Duration,
    prepare: impl Fn(&str) -> Result<()> + Sync,
) -> Result<Vec<String>> {
    let next = AtomicUsize::new(0);
    let work = || {
        let mut failed = Vec::new();
        while let Some(name) = names.get(next.fetch_add(1, Ordering::Relaxed)) {
            if !succeeds(name, pause, &prepare) {
                failed.push((*name).to_owned());
            }
        }
        failed
    };
    let results: Vec<_> = thread::scope(|scope| {
        let workers: Vec<_> = (0..jobs.max(1)).map(|_| scope.spawn(work)).collect();
        workers.into_iter().map(|worker| worker.join()).collect()
    });
    let mut failed = Vec::new();
    for result in results {
        failed.extend(result.map_err(|_| anyhow!("a preparation thread panicked"))?);
    }
    failed.sort();
    Ok(failed)
}

fn succeeds(name: &str, pause: Duration, prepare: impl Fn(&str) -> Result<()>) -> bool {
    for attempt in 1..=ATTEMPTS {
        match prepare(name) {
            Ok(()) => return true,
            Err(error) => {
                let _ = writeln!(
                    std::io::stdout(),
                    "{error:#} (attempt {attempt} of {ATTEMPTS})"
                );
            }
        }
        if attempt < ATTEMPTS {
            thread::sleep(pause * attempt);
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU32;

    use super::*;

    #[test]
    fn a_project_gets_three_attempts_and_every_failure_is_named() {
        let names = ["a", "b", "c", "d"];
        for jobs in [0, 1, 2, 8] {
            let calls = [const { AtomicU32::new(0) }; 4];
            let failed = each(&names, jobs, Duration::ZERO, |name| {
                let index = names.iter().position(|known| *known == name).unwrap();
                let call = calls[index].fetch_add(1, Ordering::Relaxed) + 1;
                match name {
                    "a" => Ok(()),
                    "b" if call == 3 => Ok(()),
                    _ => bail!("refused"),
                }
            });
            assert_eq!(failed.unwrap(), ["c", "d"], "{jobs} jobs");
            assert_eq!(calls.map(AtomicU32::into_inner), [1, 3, 3, 3]);
        }
    }

    /// The release of 0.0.5 stopped at this: a Gradle process of the first try
    /// held the lock of the project in each later one.
    #[cfg(unix)]
    #[test]
    fn a_process_that_a_failed_try_left_does_not_hold_up_the_next_one() {
        use std::fs;

        let dir = tempfile::tempdir().unwrap();
        let [lock, seen] = ["lock", "seen"].map(|name| dir.path().join(name));
        // A user's process that names the project too.
        let mut other = Command::new("sleep").arg("300").spawn().unwrap();
        // The second try fails as long as the holder of the lock runs. The
        // first one ends once its holder was in a list.
        let script =
            "if [ -e lock ]; then kill -0 \"$(cat lock)\" 2>/dev/null && exit 1; exit 0; fi
            sleep 300 & echo $! > lock.new; mv lock.new lock
            while [ ! -e seen ]; do sleep 0.05; done; exit 1";
        let holder = || fs::read_to_string(&lock).ok()?.trim().parse::<u32>().ok();
        let failed = each(&["hoplite"], 1, Duration::ZERO, |name| {
            let mut command = Command::new("sh");
            command.args(["-c", script]).current_dir(dir.path());
            command.stdin(Stdio::null());
            attempt(name, &mut command, Duration::from_millis(20), || {
                let all = list()?;
                if all.iter().any(|process| Some(process.id) == holder()) {
                    fs::write(&seen, "")?;
                }
                Ok(all)
            })
        });
        let others_run = other.try_wait().unwrap().is_none();
        other.kill().unwrap();
        other.wait().unwrap();
        assert!(failed.unwrap().is_empty(), "the lock is still held");
        assert!(seen.exists());
        assert!(others_run, "a process of someone else was ended");
    }

    #[test]
    fn a_worker_that_panics_fails_the_preparation() {
        let result = each(&["a", "b"], 1, Duration::ZERO, |_| panic!("a defect"));
        assert!(result.is_err());
    }
}
