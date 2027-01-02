// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask editor-test`: the jobs that test the editor clients and
//! prepare their end-to-end projects.
//!
//! Each client's test has a subcommand that reports one line per case and
//! fails when a case fails. A case whose tool is missing skips, unless
//! `VLIE_TEST_REQUIRE` is set, as in CI.

/// Emacs client configuration checks.
pub mod emacs;
/// Helix client configuration checks.
pub mod helix;
/// Scripted editor input-request protocol server.
pub mod input_server;
/// Neovim specs and client configuration checks.
pub mod neovim;

use std::ffi::OsString;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::Subcommand;

use vlie_xtask_core::workspace::workspace_root;

use vlie_xtask_core::filesystem::OsFiles;
use vlie_xtask_core::filesystem::effects::FileSystem;

/// Lifetime of a scratch directory allocated for one editor case.
pub trait ScratchDirectory {
    /// The absolute path the editor receives.
    fn path(&self) -> &Path;
}

struct InstalledScratch {
    path: PathBuf,
    _temporary: tempfile::TempDir,
}

impl ScratchDirectory for InstalledScratch {
    fn path(&self) -> &Path {
        &self.path
    }
}

/// The external environment used to launch isolated editor checks.
pub trait EditorHost {
    /// Files visible to the editor and its command runner.
    fn files(&mut self) -> &mut dyn FileSystem;
    /// Reads an environment variable supplied to the editor test command.
    fn env(&self, name: &str) -> Option<OsString>;
    /// Looks up a program on the configured executable path.
    fn find(&self, name: &str) -> Option<PathBuf>;
    /// Returns an absolute path for a supplied binary.
    ///
    /// # Errors
    /// Returns an error when the path cannot be made absolute.
    fn absolute(&self, path: &Path) -> Result<PathBuf>;
    /// Returns the executable that serves test input requests.
    ///
    /// # Errors
    /// Returns an error when the running executable cannot be identified.
    fn current_exe(&self) -> Result<PathBuf>;
    /// Allocates a fresh scratch directory, retained for the check.
    ///
    /// # Errors
    /// Returns an error on scratch allocation or path resolution failure.
    fn scratch(&mut self, prefix: &str) -> Result<Box<dyn ScratchDirectory>>;
    /// Runs a command with its existing production timeout and output capture.
    ///
    /// # Errors
    /// Reports startup, deadline, or output-capture errors.
    fn execute(&mut self, command: &mut Command, limit: Duration) -> Result<Finished>;
    /// Runs a grammar build command, which inherits the invoking output streams.
    ///
    /// # Errors
    /// Reports a process startup or wait failure.
    fn status(&mut self, command: &mut Command) -> Result<ExitStatus>;
}

struct Installed {
    files: OsFiles,
}

impl EditorHost for Installed {
    fn files(&mut self) -> &mut dyn FileSystem {
        &mut self.files
    }
    fn env(&self, name: &str) -> Option<OsString> {
        std::env::var_os(name)
    }
    fn find(&self, name: &str) -> Option<PathBuf> {
        find_on_path(name)
    }
    fn absolute(&self, path: &Path) -> Result<PathBuf> {
        Ok(std::path::absolute(path)?)
    }
    fn current_exe(&self) -> Result<PathBuf> {
        Ok(std::env::current_exe()?)
    }
    fn scratch(&mut self, prefix: &str) -> Result<Box<dyn ScratchDirectory>> {
        let scratch = tempfile::Builder::new().prefix(prefix).tempdir()?;
        let path = scratch.path().canonicalize()?;
        Ok(Box::new(InstalledScratch {
            path,
            _temporary: scratch,
        }))
    }
    fn execute(&mut self, command: &mut Command, limit: Duration) -> Result<Finished> {
        run_within(command, limit, true)
    }
    fn status(&mut self, command: &mut Command) -> Result<ExitStatus> {
        command
            .status()
            .with_context(|| format!("starting {:?}", command.get_program()))
    }
}

/// Policy for a missing editor-test prerequisite.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Prerequisites {
    /// A missing prerequisite skips its case.
    Optional,
    /// A missing prerequisite fails its case.
    Required,
}

fn required(host: &dyn EditorHost) -> Prerequisites {
    if host
        .env("VLIE_TEST_REQUIRE")
        .is_some_and(|value| !value.is_empty())
    {
        Prerequisites::Required
    } else {
        Prerequisites::Optional
    }
}

/// Arguments for `cargo xtask editor-test`.
#[derive(clap::Args)]
pub struct EditorTestArgs {
    #[command(subcommand)]
    command: EditorTestCommand,
}

/// The arguments of a client's test, those of the unittest runner it
/// replaces.
#[derive(clap::Args)]
pub struct ClientTestArgs {
    /// Print only failures, skips and the summary.
    #[arg(short, long)]
    pub quiet: bool,
    /// Print every case (the default).
    #[arg(short, long)]
    pub verbose: bool,
    /// Stop at the first failure.
    #[arg(short = 'f', long)]
    pub failfast: bool,
    /// The cases to run, as `Class.test_name`, `Class` or `test_name`; all
    /// when none is named.
    pub tests: Vec<String>,
}

#[derive(Subcommand)]
enum EditorTestCommand {
    /// Run the Neovim specs and check the plugin against the repository.
    Neovim(ClientTestArgs),
    /// Build the pinned grammars into `<out>/parser/vlie_<language>.so`.
    NeovimParsers {
        /// The directory that receives the `parser` directory.
        out: PathBuf,
    },
    /// Open the Maven and Gradle projects in the installed Neovim client.
    NeovimE2e,
    /// Check the Emacs client in Eglot and, when present, lsp-mode.
    Emacs(ClientTestArgs),
    /// Check the Helix configuration.
    Helix(ClientTestArgs),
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

/// Runs the requested editor client tests or prepares their fixtures.
///
/// # Errors
/// Reports initialization, tooling, fixture or protocol failures.
pub fn run(args: EditorTestArgs) -> Result<ExitCode> {
    let mut host = Installed { files: OsFiles };
    match args.command {
        EditorTestCommand::Neovim(args) => neovim::run_specs(&mut host, &workspace_root()?, &args),
        EditorTestCommand::NeovimParsers { out } => {
            neovim::build_parsers(&mut host, &workspace_root()?, &out)?;
            Ok(ExitCode::SUCCESS)
        }
        EditorTestCommand::NeovimE2e => {
            neovim::run_e2e(&mut host, &workspace_root()?)?;
            Ok(ExitCode::SUCCESS)
        }
        EditorTestCommand::Emacs(args) => emacs::run_tests(&mut host, &workspace_root()?, &args),
        EditorTestCommand::Helix(args) => helix::run_tests(&mut host, &workspace_root()?, &args),
        EditorTestCommand::PrepareE2e { model_project } => {
            vlie_xtask_test_stores::prepare_e2e::run(&workspace_root()?, model_project.as_deref())?;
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
pub enum Outcome {
    /// The selected case passed.
    Passed,
    /// A prerequisite was unavailable.
    Skipped(String),
}

/// A client's cases, run one after another so a failure doesn't hide the
/// rest. Status lines and final diagnostics go to separate output streams.
pub struct Cases<'a> {
    output: &'a mut dyn Write,
    error: &'a mut dyn Write,
    prerequisites: Prerequisites,
    quiet: bool,
    failfast: bool,
    selectors: Vec<String>,
    matched: Vec<bool>,
    failed: usize,
}

impl<'a> Cases<'a> {
    /// Creates a runner that reports to the supplied command output streams.
    pub fn new(
        args: &ClientTestArgs,
        prerequisites: Prerequisites,
        output: &'a mut dyn Write,
        error: &'a mut dyn Write,
    ) -> Self {
        Self {
            output,
            error,
            prerequisites,
            quiet: args.quiet && !args.verbose,
            failfast: args.failfast,
            selectors: args.tests.clone(),
            matched: vec![false; args.tests.len()],
            failed: 0,
        }
    }

    /// Whether a selector names the case `Class.test_name`.
    pub fn selects(selector: &str, name: &str) -> bool {
        name.split_once('.')
            .is_some_and(|(class, test)| selector == class || selector == test)
            || selector == name
    }

    /// The policy for missing tools.
    pub fn prerequisites(&self) -> Prerequisites {
        self.prerequisites
    }

    /// Runs a selected case and records its outcome.
    pub fn case(&mut self, name: &str, body: impl FnOnce() -> Result<Outcome>) {
        if !self.selectors.is_empty() {
            let mut selected = false;
            for (selector, matched) in self.selectors.iter().zip(&mut self.matched) {
                if Cases::selects(selector, name) {
                    *matched = true;
                    selected = true;
                }
            }
            if !selected {
                return;
            }
        }
        if self.failfast && self.failed > 0 {
            return;
        }
        match body() {
            Ok(Outcome::Passed) if !self.quiet => {
                let _ = writeln!(self.output, "ok {name}");
            }
            Ok(Outcome::Passed) => {}
            Ok(Outcome::Skipped(reason)) => {
                let _ = writeln!(self.output, "skip {name}: {reason}");
            }
            Err(error) => {
                self.failed += 1;
                let _ = writeln!(self.output, "FAIL {name}\n{error:#}");
            }
        }
    }

    /// The selectors that named no case.
    pub fn unknown(&self) -> Vec<&String> {
        self.selectors
            .iter()
            .zip(&self.matched)
            .filter(|(_, matched)| !**matched)
            .map(|(selector, _)| selector)
            .collect()
    }

    /// Reports failures and unknown selectors and returns the command status.
    pub fn finish(self) -> ExitCode {
        let unknown = self.unknown();
        if !unknown.is_empty() {
            let line = format!("error: no such case: {unknown:?}");
            let _ = writeln!(self.error, "{line}");
            return ExitCode::FAILURE;
        }
        if self.failed == 0 {
            ExitCode::SUCCESS
        } else {
            let _ = writeln!(self.error, "error: {} case(s) failed", self.failed);
            ExitCode::FAILURE
        }
    }
}

/// The outcome of a case that needs `what`, which isn't there.
///
/// # Errors
/// Returns an error when the prerequisite policy requires the missing tool.
pub fn missing(required: Prerequisites, what: &str) -> Result<Outcome> {
    if required == Prerequisites::Required {
        bail!("{what} is required");
    }
    Ok(Outcome::Skipped(format!("{what} is required")))
}

use vlie_xtask_core::process::find_on_path;

/// `PATH` with `directory` in front.
pub(crate) fn path_with_first(host: &dyn EditorHost, directory: &Path) -> Result<OsString> {
    let rest = host.env("PATH").unwrap_or_default();
    let joined = std::env::join_paths(
        std::iter::once(directory.to_path_buf()).chain(std::env::split_paths(&rest)),
    )
    .with_context(|| format!("adding {} to PATH", directory.display()))?;
    Ok(joined)
}

/// What a finished process wrote and how it ended.
pub struct Finished {
    /// Process exit status.
    pub status: ExitStatus,
    /// Captured standard output.
    pub stdout: String,
    /// Captured standard error.
    pub stderr: String,
}

/// Runs `command` for at most `limit`, killing it after. With `capture` the
/// output comes back in the result, otherwise it goes to this process's own.
///
/// # Errors
/// Reports a process startup, failed wait, deadline, or output-capture error.
pub fn run_within(command: &mut Command, limit: Duration, capture: bool) -> Result<Finished> {
    run_within_clock(command, limit, capture, Instant::now)
}

/// Run a process against a supplied monotonic clock. The clock starts when
/// spawning succeeds, and the same deadline governs each status poll.
///
/// # Errors
/// Reports a process startup, failed wait, deadline, or output-capture error.
pub fn run_within_clock(
    command: &mut Command,
    limit: Duration,
    capture: bool,
    mut now: impl FnMut() -> Instant,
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
    let started = now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if now().saturating_duration_since(started) >= limit {
            child.kill().ok();
            child.wait().ok();
            let written = format!(
                "{}{}",
                read_all(stdout.as_mut())?,
                read_all(stderr.as_mut())?
            );
            bail!(
                "{:?} didn't finish in {} seconds\n{}",
                command.get_program(),
                limit.as_secs(),
                written.trim_end()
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

/// The text of `path`, named in the error when it can't be read.
pub(crate) fn read(host: &mut dyn EditorHost, path: &Path) -> Result<String> {
    host.files()
        .read_text(path)
        .with_context(|| format!("reading {}", path.display()))
}
