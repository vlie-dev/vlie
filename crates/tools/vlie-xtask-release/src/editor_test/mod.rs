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
use std::io::Write as _;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::Subcommand;

use vlie_xtask_core::workspace::workspace_root;

/// Arguments for `cargo xtask editor-test`.
#[derive(clap::Args)]
pub struct EditorTestArgs {
    #[command(subcommand)]
    command: EditorTestCommand,
}

/// The arguments of a client's test, those of the unittest runner it
/// replaces.
#[derive(clap::Args)]
pub(crate) struct ClientTestArgs {
    /// Print only failures, skips and the summary.
    #[arg(short, long)]
    quiet: bool,
    /// Print every case (the default).
    #[arg(short, long)]
    verbose: bool,
    /// Stop at the first failure.
    #[arg(short = 'f', long)]
    failfast: bool,
    /// The cases to run, as `Class.test_name`, `Class` or `test_name`; all
    /// when none is named.
    tests: Vec<String>,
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
pub fn run(args: EditorTestArgs) -> Result<ExitCode> {
    match args.command {
        EditorTestCommand::Neovim(args) => neovim::run_specs(&workspace_root()?, &args),
        EditorTestCommand::NeovimParsers { out } => {
            neovim::build_parsers(&workspace_root()?, &out)?;
            Ok(ExitCode::SUCCESS)
        }
        EditorTestCommand::NeovimE2e => {
            neovim::run_e2e(&workspace_root()?)?;
            Ok(ExitCode::SUCCESS)
        }
        EditorTestCommand::Emacs(args) => emacs::run_tests(&workspace_root()?, &args),
        EditorTestCommand::Helix(args) => helix::run_tests(&workspace_root()?, &args),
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
    quiet: bool,
    failfast: bool,
    selectors: Vec<String>,
    matched: Vec<bool>,
    failed: usize,
}

impl Cases {
    pub(crate) fn new(args: &ClientTestArgs) -> Self {
        Self {
            required: std::env::var_os("VLIE_TEST_REQUIRE").is_some_and(|value| !value.is_empty()),
            quiet: args.quiet && !args.verbose,
            failfast: args.failfast,
            selectors: args.tests.clone(),
            matched: vec![false; args.tests.len()],
            failed: 0,
        }
    }

    /// Whether a missing tool fails its case instead of skipping it.
    pub(crate) fn required(&self) -> bool {
        self.required
    }

    /// Whether a selector names the case `Class.test_name`.
    fn selects(selector: &str, name: &str) -> bool {
        let (class, test) = name.split_once('.').unwrap_or(("", name));
        selector == name || selector == class || selector == test
    }

    pub(crate) fn case(&mut self, name: &str, body: impl FnOnce() -> Result<Outcome>) {
        if !self.selectors.is_empty() {
            let mut selected = false;
            for (selector, matched) in self.selectors.iter().zip(&mut self.matched) {
                if Self::selects(selector, name) {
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
                let _ = writeln!(std::io::stdout(), "ok {name}");
            }
            Ok(Outcome::Passed) => {}
            Ok(Outcome::Skipped(reason)) => {
                let _ = writeln!(std::io::stdout(), "skip {name}: {reason}");
            }
            Err(error) => {
                self.failed += 1;
                let _ = writeln!(std::io::stdout(), "FAIL {name}\n{error:#}");
            }
        }
    }

    /// The selectors that named no case.
    fn unknown(&self) -> Vec<&String> {
        self.selectors
            .iter()
            .zip(&self.matched)
            .filter(|(_, matched)| !**matched)
            .map(|(selector, _)| selector)
            .collect()
    }

    pub(crate) fn finish(self) -> ExitCode {
        let unknown = self.unknown();
        if !unknown.is_empty() {
            let _ = writeln!(std::io::stderr(), "error: no such case: {unknown:?}");
            return ExitCode::FAILURE;
        }
        if self.failed == 0 {
            ExitCode::SUCCESS
        } else {
            let _ = writeln!(std::io::stderr(), "error: {} case(s) failed", self.failed);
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

/// The executable file `name` names in the directories of `PATH`, as a shell
/// finds it: a file that isn't executable is passed over.
pub(crate) fn find_on_path(name: &str) -> Option<PathBuf> {
    let extensions = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_owned());
    find_in(name, &std::env::var_os("PATH")?, &extensions)
}

fn find_in(name: &str, path: &std::ffi::OsStr, pathext: &str) -> Option<PathBuf> {
    // Windows runs only the files whose extension `PATHEXT` lists.
    let extensions: Vec<&str> = if cfg!(windows) {
        pathext
            .split(';')
            .filter(|extension| !extension.is_empty())
            .collect()
    } else {
        Vec::new()
    };
    let has_extension = extensions
        .iter()
        .any(|extension| name.to_lowercase().ends_with(&extension.to_lowercase()));
    std::env::split_paths(path).find_map(|directory| {
        let bare = directory.join(name);
        if (!cfg!(windows) || has_extension) && is_executable(&bare) {
            return Some(bare);
        }
        extensions
            .iter()
            .map(|extension| directory.join(format!("{name}{extension}")))
            .find(|candidate| is_executable(candidate))
    })
}

pub(crate) fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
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
    fn a_process_that_outlives_its_limit_is_killed_and_reaped() {
        let mut sleeper = Command::new("sleep");
        sleeper.arg("30");
        let started = Instant::now();
        let error = run_within(&mut sleeper, Duration::from_millis(100), true)
            .err()
            .expect("a process past its limit fails");
        assert!(error.to_string().contains("didn't finish in 0 seconds"));
        // Killed, not waited out.
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[cfg(unix)]
    #[test]
    fn lookup_passes_over_a_file_that_is_not_executable() {
        use std::os::unix::fs::PermissionsExt as _;
        let (plain, runnable) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for (directory, mode) in [(&plain, 0o644), (&runnable, 0o755)] {
            let file = directory.path().join("tool");
            std::fs::write(&file, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
        }
        let both = std::env::join_paths([plain.path(), runnable.path()]).unwrap();
        assert_eq!(
            find_in("tool", &both, ""),
            Some(runnable.path().join("tool"))
        );
        assert_eq!(find_in("tool", plain.path().as_os_str(), ""), None);
        assert_eq!(find_in("absent", &both, ""), None);
    }

    fn selection(tests: &[&str]) -> ClientTestArgs {
        ClientTestArgs {
            quiet: true,
            verbose: false,
            failfast: false,
            tests: tests.iter().map(|test| (*test).to_owned()).collect(),
        }
    }

    #[test]
    fn selectors_name_a_case_its_class_or_its_test() {
        for selector in ["Specs.test_client", "Specs", "test_client"] {
            assert!(Cases::selects(selector, "Specs.test_client"), "{selector}");
        }
        assert!(!Cases::selects("test_trust", "Specs.test_client"));
    }

    #[test]
    fn only_the_selected_cases_run_and_an_unknown_selector_fails() {
        let mut ran = Vec::new();
        let mut cases = Cases::new(&selection(&["test_b"]));
        for name in ["A.test_a", "A.test_b"] {
            cases.case(name, || {
                ran.push(name);
                Ok(Outcome::Passed)
            });
        }
        assert_eq!(ran, ["A.test_b"]);
        assert_eq!(cases.finish(), ExitCode::SUCCESS);
        let mut unknown = Cases::new(&selection(&["test_c"]));
        unknown.case("A.test_a", || Ok(Outcome::Passed));
        assert_eq!(unknown.finish(), ExitCode::FAILURE);
    }

    #[test]
    fn failfast_stops_after_the_first_failure() {
        let mut args = selection(&[]);
        args.failfast = true;
        let mut cases = Cases::new(&args);
        let mut ran = 0;
        for _ in 0..3 {
            cases.case("A.test_a", || {
                ran += 1;
                bail!("broken")
            });
        }
        assert_eq!(ran, 1);
        assert_eq!(cases.finish(), ExitCode::FAILURE);
    }

    #[test]
    fn a_selected_case_behind_a_failure_is_not_reported_as_unknown() {
        let mut args = selection(&["test_a", "test_b", "test_c"]);
        args.failfast = true;
        let mut cases = Cases::new(&args);
        cases.case("A.test_a", || bail!("broken"));
        cases.case("A.test_b", || Ok(Outcome::Passed));
        assert_eq!(cases.unknown(), ["test_c"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_killed_process_shows_what_it_had_written() {
        let mut stuck = Command::new("sh");
        stuck.args(["-c", "echo reached the sync; exec sleep 30"]);
        let error = run_within(&mut stuck, Duration::from_secs(1), true)
            .err()
            .expect("a process past its limit fails");
        assert!(error.to_string().contains("reached the sync"), "{error}");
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
