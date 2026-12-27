// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask editor-test`: the jobs that test the editor clients and
//! prepare their end-to-end projects.
//!
//! Each client's test has a subcommand that reports one line per case and
//! fails when a case fails. A case whose tool is missing skips, unless
//! `VLIE_TEST_REQUIRE` is set, as in CI.

mod emacs;
mod helix;
mod input_server;
mod neovim;
mod prepare;

use std::ffi::OsString;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::Subcommand;

use crate::workspace::workspace_root;

#[derive(clap::Args)]
pub(crate) struct EditorTestArgs {
    #[command(subcommand)]
    command: EditorTestCommand,
}

#[derive(Subcommand)]
enum EditorTestCommand {
    /// Run the Neovim specs and check the plugin against the repository.
    Neovim,
    /// Build the pinned grammars into `<out>/parser/vlie_<language>.so`.
    NeovimParsers {
        /// The directory that receives the `parser` directory.
        out: PathBuf,
    },
    /// Open the Maven and Gradle projects in the installed Neovim client.
    NeovimE2e,
    /// Check the Emacs client in Eglot and, when present, lsp-mode.
    Emacs,
    /// Check the Helix configuration.
    Helix,
    /// Populate the pinned Maven cache before running an editor offline.
    PrepareE2e {
        /// Warm only the sync goals for this mixed-language fixture.
        #[arg(long)]
        model_project: Option<PathBuf>,
    },
    /// Serve `vlie/inputRequest` over stdio in place of `vlie lsp`.
    InputServer {
        /// The file that receives what the client declared and answered.
        report: PathBuf,
    },
}

pub(crate) fn run(args: EditorTestArgs) -> Result<ExitCode> {
    match args.command {
        EditorTestCommand::Neovim => neovim::run_specs(&workspace_root()?),
        EditorTestCommand::NeovimParsers { out } => {
            neovim::build_parsers(&workspace_root()?, &out)?;
            Ok(ExitCode::SUCCESS)
        }
        EditorTestCommand::NeovimE2e => {
            neovim::run_e2e(&workspace_root()?)?;
            Ok(ExitCode::SUCCESS)
        }
        EditorTestCommand::Emacs => emacs::run_tests(&workspace_root()?),
        EditorTestCommand::Helix => helix::run_tests(&workspace_root()?),
        EditorTestCommand::PrepareE2e { model_project } => {
            prepare::run(&workspace_root()?, model_project.as_deref())?;
            Ok(ExitCode::SUCCESS)
        }
        EditorTestCommand::InputServer { report } => {
            input_server::run(&report)?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// What a case that ran to the end found.
#[derive(Debug)]
pub(crate) enum Outcome {
    Passed,
    Skipped(String),
}

/// A client's cases, run one after another so a failure doesn't hide the
/// rest.
pub(crate) struct Cases {
    required: bool,
    failed: usize,
}

impl Cases {
    pub(crate) fn new() -> Self {
        Self {
            required: std::env::var_os("VLIE_TEST_REQUIRE").is_some_and(|value| !value.is_empty()),
            failed: 0,
        }
    }

    /// Whether a missing tool fails its case instead of skipping it.
    pub(crate) fn required(&self) -> bool {
        self.required
    }

    pub(crate) fn case(&mut self, name: &str, body: impl FnOnce() -> Result<Outcome>) {
        match body() {
            Ok(Outcome::Passed) => println!("ok {name}"),
            Ok(Outcome::Skipped(reason)) => println!("skip {name}: {reason}"),
            Err(error) => {
                self.failed += 1;
                println!("FAIL {name}\n{error:#}");
            }
        }
    }

    pub(crate) fn finish(self) -> ExitCode {
        if self.failed == 0 {
            ExitCode::SUCCESS
        } else {
            eprintln!("error: {} case(s) failed", self.failed);
            ExitCode::FAILURE
        }
    }
}

/// The outcome of a case that needs `what`, which isn't there.
pub(crate) fn missing(required: bool, what: &str) -> Result<Outcome> {
    if required {
        bail!("{what} is required");
    }
    Ok(Outcome::Skipped(format!("{what} is required")))
}

/// The file `name` names in the directories of `PATH`, as a shell finds it.
pub(crate) fn find_on_path(name: &str) -> Option<PathBuf> {
    let extensions: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_owned())
            .split(';')
            .filter(|extension| !extension.is_empty())
            .map(str::to_owned)
            .collect()
    } else {
        Vec::new()
    };
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).find_map(|directory| {
        let bare = directory.join(name);
        if bare.is_file() {
            return Some(bare);
        }
        extensions
            .iter()
            .map(|extension| directory.join(format!("{name}{extension}")))
            .find(|candidate| candidate.is_file())
    })
}

/// `PATH` with `directory` in front.
pub(crate) fn path_with_first(directory: &Path) -> Result<OsString> {
    let rest = std::env::var_os("PATH").unwrap_or_default();
    let joined = std::env::join_paths(
        std::iter::once(directory.to_path_buf()).chain(std::env::split_paths(&rest)),
    )
    .with_context(|| format!("adding {} to PATH", directory.display()))?;
    Ok(joined)
}

/// What a finished process wrote and how it ended.
pub(crate) struct Finished {
    pub(crate) status: ExitStatus,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

/// Runs `command` for at most `limit`, killing it after. With `capture` the
/// output comes back in the result, otherwise it goes to this process's own.
pub(crate) fn run_within(
    command: &mut Command,
    limit: Duration,
    capture: bool,
) -> Result<Finished> {
    let mut stdout = capture.then(tempfile::tempfile).transpose()?;
    let mut stderr = capture.then(tempfile::tempfile).transpose()?;
    if let (Some(out), Some(err)) = (&stdout, &stderr) {
        command.stdout(Stdio::from(out.try_clone()?));
        command.stderr(Stdio::from(err.try_clone()?));
    }
    let mut child = command
        .spawn()
        .with_context(|| format!("starting {:?}", command.get_program()))?;
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() >= limit {
            child.kill().ok();
            child.wait().ok();
            bail!(
                "{:?} didn't finish in {} seconds",
                command.get_program(),
                limit.as_secs()
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    Ok(Finished {
        status,
        stdout: read_all(stdout.as_mut())?,
        stderr: read_all(stderr.as_mut())?,
    })
}

fn read_all(file: Option<&mut File>) -> Result<String> {
    let Some(file) = file else {
        return Ok(String::new());
    };
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Copies the directory `from` to `to`, which must not exist yet.
pub(crate) fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to).with_context(|| format!("creating {}", to.display()))?;
    for entry in std::fs::read_dir(from).with_context(|| format!("reading {}", from.display()))? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if std::fs::metadata(entry.path())?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)
                .with_context(|| format!("copying {}", entry.path().display()))?;
        }
    }
    Ok(())
}

/// The text of `path`, named in the error when it can't be read.
pub(crate) fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_tool_skips_unless_it_is_required() {
        assert!(matches!(
            missing(false, "Emacs").unwrap(),
            Outcome::Skipped(reason) if reason == "Emacs is required"
        ));
        assert_eq!(
            missing(true, "Emacs").unwrap_err().to_string(),
            "Emacs is required"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_process_that_outlives_its_limit_is_killed() {
        let mut sleeper = Command::new("sh");
        sleeper.args(["-c", "sleep 30"]);
        let error = run_within(&mut sleeper, Duration::from_millis(100), true)
            .err()
            .expect("a process past its limit fails");
        assert!(error.to_string().contains("didn't finish in 0 seconds"));
    }

    #[cfg(unix)]
    #[test]
    fn captured_output_comes_back() {
        let mut echo = Command::new("sh");
        echo.args(["-c", "echo out; echo err >&2; exit 3"]);
        let finished = run_within(&mut echo, Duration::from_secs(30), true).unwrap();
        assert_eq!(finished.status.code(), Some(3));
        assert_eq!(
            (finished.stdout.trim(), finished.stderr.trim()),
            ("out", "err")
        );
    }

    #[test]
    fn copies_nested_directories() {
        let from = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(from.path().join("a/b")).unwrap();
        std::fs::write(from.path().join("a/b/c.txt"), "text").unwrap();
        let to = tempfile::tempdir().unwrap();
        let target = to.path().join("copy");
        copy_tree(from.path(), &target).unwrap();
        assert_eq!(read(&target.join("a/b/c.txt")).unwrap(), "text");
    }
}
