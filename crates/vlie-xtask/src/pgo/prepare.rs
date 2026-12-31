// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask pgo prepare`: the training projects with their models.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use clap::Args;

use crate::actions;
use crate::release::pgo_train::{FilterArgs, selected};
use crate::release::{capture, run_command, tools};
use crate::workspace::workspace_root;

/// How often a project is tried. A repository can refuse a request when there
/// are many.
const ATTEMPTS: u32 = 3;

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
        println!("{jdk}: {home}");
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
                cargo.args(["run", "--locked", "--release", "-p", "vlie-corpus", "--"]);
                cargo
            },
            Command::new,
        );
        command.args(["check-corpus", "--project", name, "--prepare"]);
        command.current_dir(&root).stdin(Stdio::null());
        command.env("JAVA_HOME", home).env("MISE_JAVA_VERSION", jdk);
        run_command(&format!("the preparation of {name}"), &mut command)
    });
    ensure!(
        unprepared.is_empty(),
        "these training projects can't be prepared: {}",
        unprepared.join(" ")
    );
    Ok(())
}

/// Runs `prepare` for each name, `jobs` at once, and returns the names that
/// failed on every attempt.
fn each(
    names: &[&str],
    jobs: usize,
    pause: Duration,
    prepare: impl Fn(&str) -> Result<()> + Sync,
) -> Vec<String> {
    let next = AtomicUsize::new(0);
    let failed = Mutex::new(Vec::new());
    thread::scope(|scope| {
        for _ in 0..jobs.max(1) {
            scope.spawn(|| {
                while let Some(name) = names.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if !succeeds(name, pause, &prepare)
                        && let Ok(mut failed) = failed.lock()
                    {
                        failed.push((*name).to_owned());
                    }
                }
            });
        }
    });
    let mut failed = failed.into_inner().unwrap_or_else(|error| error.into_inner());
    failed.sort();
    failed
}

fn succeeds(name: &str, pause: Duration, prepare: impl Fn(&str) -> Result<()>) -> bool {
    for attempt in 1..=ATTEMPTS {
        match prepare(name) {
            Ok(()) => return true,
            Err(error) => println!("{error:#} (attempt {attempt} of {ATTEMPTS})"),
        }
        if attempt < ATTEMPTS {
            thread::sleep(pause * attempt);
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use anyhow::bail;

    use super::*;

    #[test]
    fn a_project_gets_three_attempts_and_every_failure_is_named() {
        let calls = Mutex::new(Vec::new());
        let failed = each(&["a", "b", "c", "d"], 2, Duration::ZERO, |name| {
            let mut calls = calls.lock().unwrap();
            calls.push(name.to_owned());
            let count = calls.iter().filter(|call| *call == name).count();
            match name {
                "a" => Ok(()),
                "b" if count == 3 => Ok(()),
                _ => bail!("refused"),
            }
        });
        assert_eq!(failed, ["c", "d"]);
        let mut calls = calls.into_inner().unwrap();
        calls.sort();
        assert_eq!(calls.concat(), "abbbcccddd");
    }
}
