// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask pgo prepare`: the training projects with their models.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use clap::Args;

use super::family::{Family, Process, Processes, SystemProcesses, list};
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
pub fn attempt(
    name: &str,
    command: &mut Command,
    interval: Duration,
    list: impl Fn() -> Result<Vec<Process>>,
) -> Result<()> {
    let mut child = command
        .spawn()
        .with_context(|| format!("starting the preparation of {name}"))?;
    let mut family = Family::of(child.id());
    attempt_with(
        name,
        &mut family,
        &mut SystemProcesses::new(list),
        interval,
        || Ok(child.try_wait()?),
    )
}

/// Observes one preparation attempt and ends its recorded process family if the attempt fails.
///
/// # Errors
/// The attempt or its cleanup fails.
pub fn attempt_with(
    name: &str,
    family: &mut Family,
    system: &mut impl Processes,
    interval: Duration,
    mut poll: impl FnMut() -> Result<Option<ExitStatus>>,
) -> Result<()> {
    let mut listed: Option<Instant> = None;
    let status = loop {
        if listed.is_none_or(|time| system.now().duration_since(time) >= interval) {
            // A try can succeed without a list. After a failure, `end` needs one.
            if let Ok(all) = system.snapshot() {
                family.observe(&all);
            }
            listed = Some(system.now());
        }
        match poll() {
            Ok(Some(status)) => break status,
            Ok(None) => system.sleep(interval.min(Duration::from_millis(100))),
            Err(error) => {
                family
                    .end(system)
                    .with_context(|| format!("the preparation of {name} failed: {error:#}"))?;
                return Err(error.context(format!("waiting for the preparation of {name}")));
            }
        }
    };
    if status.success() {
        return Ok(());
    }
    let left = family
        .end(system)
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
pub fn each(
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
        let workers: Vec<_> = (0..jobs.max(1).min(names.len()))
            .map(|_| scope.spawn(work))
            .collect();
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
