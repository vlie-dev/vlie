// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The workload that trains the release build's PGO and BOLT profiles.
//!
//! `cargo xtask pgo-train list [--bolt] [--half] [--language LANG]`
//! `cargo xtask pgo-train run <vlied> [--bolt] [--half] [--project NAME] [--parallel]`
//! `    [--profiles DIR | --static-profile FILE --merge-fdata TOOL]`
//!
//! `run` uses each training project the way people do: from the command line,
//! through an editor session, and through an agent's Starlark scripts. Every
//! scenario runs twice, first with an empty cache (a cold start) and then with
//! the cache the first pass left (a warm one). Nothing writes to a project's
//! sources; a `.vlie.toml` with a longer script deadline is there for the run.
//! A crash, a scenario that gets no answer, or a missing project fails the run,
//! because a profile of less work would optimize for something else.

/// Request and workload execution for training sessions.
mod profile;
pub mod scenarios;
pub mod sources;

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use clap::{Args, Subcommand, ValueEnum};

pub use self::profile::{WriterClock, runs, runs_with, wait_for_writer, wait_for_writer_with};
use self::profile::{callers, profile_name};
use self::sources::{Source, tracked_sources};
use super::server::{log_tail, read_log_bytes};
use crate::release::{canonical_path_with, wait_until};
use vlie_xtask_core::filesystem::{OsFiles, effects::FileSystem};
use vlie_xtask_core::workspace::workspace_root;

/// Ten projects of each kind with different loads. BOLT's instrumented runs
/// repeat the workload on the Linux builds, so they take three of each.
const PROJECTS: &[(Language, &[&str])] = &[
    (
        Language::Java,
        &[
            "hikaricp",
            "jsoup",
            "dropwizard-metrics",
            "commons-lang",
            "vavr",
            "palatable-lambda",
            "guice",
            "jackson-databind",
            "roaringbitmap",
            "checkstyle",
        ],
    ),
    (
        Language::Kotlin,
        &[
            "springmockk",
            "hoplite",
            "ktfmt",
            "ktlint",
            "valiktor",
            "noir",
            "lets-plot-kotlin",
            "markdown",
            "kotlin-result",
            "turbine",
        ],
    ),
    (
        Language::Mixed,
        &[
            "jackson-module-kotlin",
            "retrofit",
            "resilience4j",
            "mapstruct",
            "moshi",
            "javalin",
            "spring-data-redis",
            "jooby",
            "pmd",
            "kotlinpoet",
        ],
    ),
];

const BOLT: &[&str] = &[
    "jsoup",
    "vavr",
    "jackson-databind",
    "hoplite",
    "ktlint",
    "kotlin-result",
    "jackson-module-kotlin",
    "moshi",
    "mapstruct",
];

/// Per-command and per-RPC timeout shared across all training scenarios.
pub const TIMEOUT: Duration = Duration::from_secs(1800);

/// An instrumented engine is several times slower, so a script that takes ten
/// seconds for a user can pass the default deadline of a minute here.
const CONFIG: &str = "[starlark]\nscript_deadline_seconds = 600\n";

/// CLI arguments for `cargo xtask pgo-train`.
#[derive(Args)]
pub struct PgoTrainArgs {
    #[command(subcommand)]
    command: PgoTrainCommand,
}

#[derive(Subcommand)]
enum PgoTrainCommand {
    /// List the training projects selected by the filter flags.
    List(FilterArgs),
    /// Run the training workload against a `vlied` binary.
    Run(RunArgs),
}

#[derive(Args, Clone, Default)]
pub struct FilterArgs {
    /// Select only the BOLT training subset.
    #[arg(long)]
    pub bolt: bool,
    /// Select every other project of each kind.
    #[arg(long)]
    pub half: bool,
    /// Restrict to one language category.
    #[arg(long, value_enum)]
    pub language: Option<Language>,
    /// Select a single training project by name.
    #[arg(long)]
    pub project: Option<String>,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Java,
    Kotlin,
    Mixed,
}

#[derive(Args, Default)]
pub struct RunArgs {
    /// Path to the `vlied` executable to train.
    pub binary: PathBuf,
    /// Directory where per-scenario raw LLVM profiles are written.
    #[arg(long)]
    pub profiles: Option<PathBuf>,
    /// Use one thread per engine and train projects in parallel.
    #[arg(long)]
    pub parallel: bool,
    /// Fixed profile path written by a static BOLT-instrumented binary.
    /// Each run overwrites it, so projects train one at a time.
    #[arg(long, conflicts_with_all = ["parallel", "profiles"])]
    pub static_profile: Option<PathBuf>,
    /// Path to `merge-fdata` used to validate static BOLT profiles.
    #[arg(long)]
    pub merge_fdata: Option<PathBuf>,
    #[command(flatten)]
    pub filter: FilterArgs,
}

/// One of the three workload scenarios executed per training project.
#[derive(Clone, Copy)]
pub enum Scenario {
    /// Command-line `check`, `fmt`, `outline`, `def`, `refs`, `hover`, and `symbols`.
    Cli,
    /// Language server session covering diagnostics, navigation, completion, and edits.
    Lsp,
    /// Model Context Protocol session running the `tools/pgo-scripts/*.star` scripts.
    Mcp,
}

/// The folder of each scenario's raw profiles.
pub const SCENARIOS: [&str; 3] = [
    Scenario::Cli.as_str(),
    Scenario::Lsp.as_str(),
    Scenario::Mcp.as_str(),
];

impl Scenario {
    const ALL: [Self; 3] = [Self::Cli, Self::Lsp, Self::Mcp];

    const fn as_str(self) -> &'static str {
        match self {
            Self::Cli => "cli",
            Self::Lsp => "lsp",
            Self::Mcp => "mcp",
        }
    }
}

impl fmt::Display for Scenario {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Errors raised while running a training scenario.
pub enum TrainError {
    /// Fatal failure that aborts the training run.
    Failure(anyhow::Error),
    /// Retryable static-BOLT profile validation failure.
    UnusableProfile,
}

impl From<anyhow::Error> for TrainError {
    fn from(error: anyhow::Error) -> Self {
        Self::Failure(error)
    }
}

impl From<io::Error> for TrainError {
    fn from(error: io::Error) -> Self {
        Self::Failure(error.into())
    }
}

/// Entry point for `cargo xtask pgo-train`.
pub fn run(args: &PgoTrainArgs) -> Result<ExitCode> {
    match run_inner(args) {
        Ok(()) => Ok(ExitCode::SUCCESS),
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "::error::pgo: {error:#}");
            Ok(ExitCode::FAILURE)
        }
    }
}

fn run_inner(args: &PgoTrainArgs) -> Result<()> {
    match &args.command {
        PgoTrainCommand::List(filter) => {
            let names = selected(filter)?;
            let _ = writeln!(std::io::stdout(), "{}", names.join("\n"));
            Ok(())
        }
        PgoTrainCommand::Run(run_args) => train(run_args),
    }
}

/// Runs the training workload.
pub fn train(args: &RunArgs) -> Result<()> {
    let names = selected(&args.filter)?;
    let repo_root = workspace_root()?;
    let corpus = match std::env::var_os("VLIE_PGO_CORPUS") {
        Some(val) if !val.is_empty() => PathBuf::from(val),
        _ => repo_root.join("tests/.cache/check-corpus"),
    };
    Trainer::new(repo_root, corpus, args)?.run(&names)
}

pub fn selected(filter: &FilterArgs) -> Result<Vec<&'static str>> {
    let step = if filter.half { 2 } else { 1 };
    let mut names: Vec<&'static str> = PROJECTS
        .iter()
        .filter(|(kind, _)| filter.language.is_none() || filter.language == Some(*kind))
        .flat_map(|(_, projects)| projects.iter().step_by(step).copied())
        .collect();
    if filter.bolt {
        names.retain(|name| BOLT.contains(name));
    }
    if let Some(project) = &filter.project {
        let Some(&found) = names.iter().find(|&&name| name == project) else {
            bail!("{project} isn't a training project");
        };
        names = vec![found];
    }
    Ok(names)
}

fn resolve_optional_path(
    files: &dyn FileSystem,
    working_dir: &Path,
    path: &Path,
) -> Result<PathBuf> {
    match files.entry_kind(path) {
        Ok(_) => canonical_path_with(files, path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(working_dir.join(path)),
        Err(error) => Err(error.into()),
    }
}

struct ConfigGuard<'a> {
    files: &'a mut dyn FileSystem,
    path: PathBuf,
    remove: bool,
}

impl ConfigGuard<'_> {
    fn finish(mut self) -> Result<()> {
        if self.remove {
            self.files
                .remove_file(&self.path)
                .with_context(|| format!("removing {}", self.path.display()))?;
            self.remove = false;
        }
        Ok(())
    }
}

impl Drop for ConfigGuard<'_> {
    fn drop(&mut self) {
        if self.remove {
            let _ = self.files.remove_file(&self.path);
        }
    }
}

/// Coordinator that executes the PGO and BOLT training scenarios across projects.
pub struct Trainer {
    pub repo_root: PathBuf,
    pub binary: PathBuf,
    corpus: PathBuf,
    profiles: Option<PathBuf>,
    pub bolt: bool,
    parallel: bool,
    static_profile: Option<PathBuf>,
    merge_fdata: Option<PathBuf>,
    collected: AtomicUsize,
    callers: BTreeSet<String>,
}

impl Trainer {
    pub fn new(repo_root: PathBuf, corpus: PathBuf, args: &RunArgs) -> Result<Self> {
        Self::with_files(
            repo_root,
            corpus,
            args,
            &OsFiles,
            &std::env::current_dir()?,
            callers,
        )
    }

    /// Constructs a trainer with filesystem resolution and caller discovery supplied by the host.
    ///
    /// # Errors
    /// Conflicting profile arguments or invalid executable/profile paths.
    pub fn with_files(
        repo_root: PathBuf,
        corpus: PathBuf,
        args: &RunArgs,
        files: &dyn FileSystem,
        working_dir: &Path,
        find_callers: impl FnOnce() -> BTreeSet<String>,
    ) -> Result<Self> {
        if args.static_profile.is_some() {
            ensure!(
                args.merge_fdata.is_some(),
                "--static-profile requires --merge-fdata"
            );
            ensure!(
                !args.parallel && args.profiles.is_none(),
                "--static-profile conflicts with --parallel and --profiles"
            );
        } else {
            ensure!(
                args.merge_fdata.is_none(),
                "--merge-fdata requires --static-profile"
            );
        }
        ensure!(
            files.executable(&args.binary),
            "{} is not an executable",
            args.binary.display()
        );
        let binary = canonical_path_with(files, &args.binary)?;
        let profiles = args
            .profiles
            .as_deref()
            .map(|path| resolve_optional_path(files, working_dir, path))
            .transpose()?;
        let callers_set = if args.static_profile.is_some() {
            find_callers()
        } else {
            BTreeSet::new()
        };
        Ok(Self {
            repo_root,
            binary,
            corpus,
            profiles,
            bolt: args.filter.bolt,
            parallel: args.parallel,
            static_profile: args.static_profile.clone(),
            merge_fdata: args.merge_fdata.clone(),
            collected: AtomicUsize::new(0),
            callers: callers_set,
        })
    }

    /// Directory receiving the raw scenario profiles, when profiling is enabled.
    pub fn profiles(&self) -> Option<&Path> {
        self.profiles.as_deref()
    }

    /// Environment overrides applied to child processes for `scenario` and `cache`.
    pub fn env(&self, scenario: Scenario, cache: &Path) -> Result<Vec<(&'static str, OsString)>> {
        self.env_with(&mut OsFiles, scenario, cache)
    }

    /// Creates profile directories and computes the engine's environment overrides.
    ///
    /// # Errors
    /// A profile directory cannot be created.
    pub fn env_with(
        &self,
        files: &mut dyn FileSystem,
        scenario: Scenario,
        cache: &Path,
    ) -> Result<Vec<(&'static str, OsString)>> {
        let mut env = vec![
            ("XDG_CACHE_HOME", cache.as_os_str().to_os_string()),
            ("LOCALAPPDATA", cache.as_os_str().to_os_string()),
            ("VLIE_NO_DAEMON", OsString::from("1")),
        ];
        if self.parallel {
            env.push(("VLIE_JOBS", OsString::from("1")));
        }
        if let Some(profiles) = self.profiles() {
            let directory = profiles.join(scenario.as_str());
            files.create_dir_all(&directory)?;
            let profile_file = directory.join("vlie-%m.profraw");
            env.push(("LLVM_PROFILE_FILE", profile_file.into_os_string()));
        }
        Ok(env)
    }

    /// Execute `vlied --oneshot <args>` and fail on unexpected exit status or usage output.
    pub fn command<I, S>(
        &self,
        env: &[(&'static str, OsString)],
        args: I,
        statuses: &[i32],
    ) -> std::result::Result<(), TrainError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.command_with(env, args, statuses, training_command)?;
        self.collect()
    }

    /// Executes the engine invocation and validates its exit status and complete diagnostic log.
    ///
    /// # Errors
    /// The invocation fails, exits unexpectedly, or prints command-line usage.
    pub fn command_with<I, S>(
        &self,
        env: &[(&'static str, OsString)],
        args: I,
        statuses: &[i32],
        execute: impl FnOnce(&mut Command) -> Result<(ExitStatus, Vec<u8>)>,
    ) -> std::result::Result<(), TrainError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut command = Command::new(&self.binary);
        command
            .arg("--oneshot")
            .args(args)
            .envs(env.iter().map(|(key, value)| (*key, value.as_os_str())));
        let first = command
            .get_args()
            .nth(1)
            .map(|arg| arg.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (status, raw_errors) = execute(&mut command)?;
        let ok_status = status.code().is_some_and(|code| statuses.contains(&code));
        let printed_usage = raw_errors.windows(11).any(|w| w == b"usage: vlie");
        if !ok_status || printed_usage {
            let errors = log_tail(&raw_errors);
            let code = status
                .code()
                .map_or_else(|| "signal".to_owned(), |code| code.to_string());
            return Err(TrainError::Failure(anyhow!(
                "{first} exited {code}\n{errors}"
            )));
        }
        Ok(())
    }

    fn project(&self, name: &str) -> Result<()> {
        self.project_with(
            &mut OsFiles,
            name,
            tracked_sources,
            |root, files, scenario| self.scenario(root, files, scenario),
        )
    }

    /// Selects one prepared project and runs its scenarios with a temporary training configuration.
    ///
    /// # Errors
    /// The project, sources, configuration or a scenario cannot be used.
    pub fn project_with(
        &self,
        files: &mut dyn FileSystem,
        name: &str,
        discover: impl FnOnce(&Path) -> Result<Vec<Source>>,
        mut run: impl FnMut(&Path, &[Source], Scenario) -> Result<()>,
    ) -> Result<()> {
        let root = self.corpus.join(name);
        ensure!(
            files.is_dir(&root),
            "training project {name} is missing from {}",
            self.corpus.display()
        );
        let root = canonical_path_with(files, &root)?;
        let sources = discover(&root)?;
        let config = root.join(".vlie.toml");
        let written = match files.entry_kind(&config) {
            Ok(_) => {
                ensure!(
                    files.file_len(&config).is_some(),
                    "{} is not a regular configuration",
                    config.display()
                );
                false
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                files.write(&config, CONFIG.as_bytes())?;
                true
            }
            Err(error) => return Err(error.into()),
        };
        let guard = ConfigGuard {
            files,
            path: config,
            remove: written,
        };
        let result = Scenario::ALL
            .into_iter()
            .try_for_each(|scenario| run(&root, &sources, scenario));
        let cleanup = guard.finish();
        result.and(cleanup)
    }

    pub fn scenario(&self, root: &Path, files: &[Source], scenario: Scenario) -> Result<()> {
        self.scenario_with(&mut OsFiles, root, scenario, |_| {
            self.starts(root, files, scenario)
        })
    }

    /// Executes a cold/warm scenario up to three times, discarding partial static profiles between attempts.
    ///
    /// # Errors
    /// A fatal failure occurs or the scenario never writes a usable profile.
    pub fn scenario_with(
        &self,
        files: &mut dyn FileSystem,
        root: &Path,
        scenario: Scenario,
        mut starts: impl FnMut(&mut dyn FileSystem) -> std::result::Result<(), TrainError>,
    ) -> Result<()> {
        for _ in 0..3 {
            let before = self.collected.load(Ordering::SeqCst);
            match starts(files) {
                Ok(()) => return Ok(()),
                Err(error) => {
                    if let Some(path) = &self.static_profile {
                        let end = self.collected.load(Ordering::SeqCst);
                        for n in before..end {
                            files.remove_file(&profile_name(path, n + 1))?;
                        }
                        self.collected.store(before, Ordering::SeqCst);
                    }
                    if let TrainError::Failure(error) = error {
                        return Err(error);
                    }
                }
            }
        }
        let root_name = root.file_name().map_or_else(
            || root.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        bail!("{root_name}, {scenario}: BOLT wrote no usable profile")
    }

    /// One scenario from an empty cache, then from the one it left.
    fn starts(
        &self,
        root: &Path,
        files: &[Source],
        scenario: Scenario,
    ) -> std::result::Result<(), TrainError> {
        let cache = tempfile::Builder::new()
            .prefix("vlie-train-")
            .tempdir()
            .context("creating training cache directory")?;
        self.starts_with(root, scenario, cache.path(), |cache| match scenario {
            Scenario::Cli => self.cli(root, files, cache),
            Scenario::Lsp => self.lsp(root, files, cache),
            Scenario::Mcp => self.mcp(root, files, cache),
        })
    }

    /// Runs the cold and warm starts on the same cache, adding context to a failed start.
    ///
    /// # Errors
    /// Either invocation fails or produces an unusable profile.
    pub fn starts_with(
        &self,
        root: &Path,
        scenario: Scenario,
        cache: &Path,
        mut run: impl FnMut(&Path) -> std::result::Result<(), TrainError>,
    ) -> std::result::Result<(), TrainError> {
        let root_name = root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into(),
        );
        for start in ["cold", "warm"] {
            let began = Instant::now();
            let result = run(cache);
            if let Err(error) = result {
                return match error {
                    TrainError::UnusableProfile => Err(TrainError::UnusableProfile),
                    TrainError::Failure(err) => Err(TrainError::Failure(anyhow!(
                        "{root_name}, {start} {scenario}: {err:#}"
                    ))),
                };
            }
            let _ = writeln!(
                std::io::stdout(),
                "trained {root_name} {scenario} {start} {:.1}s",
                began.elapsed().as_secs_f64()
            );
            let _ = io::stdout().flush();
        }
        Ok(())
    }

    /// Trains on every project; the first failure ends the run.
    fn run(&self, names: &[&str]) -> Result<()> {
        if !self.parallel || names.len() <= 1 {
            for &name in names {
                self.project(name)?;
            }
            return Ok(());
        }

        let workers = thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(1)
            .min(names.len());
        let next_index = AtomicUsize::new(0);
        let failed = AtomicBool::new(false);

        let results: Vec<Result<()>> = thread::scope(|scope| {
            let handles: Vec<_> = (0..workers)
                .map(|_| {
                    scope.spawn(|| -> Result<()> {
                        loop {
                            if failed.load(Ordering::Acquire) {
                                return Ok(());
                            }
                            let idx = next_index.fetch_add(1, Ordering::Relaxed);
                            let Some(&name) = names.get(idx) else {
                                return Ok(());
                            };
                            if let Err(error) = self.project(name) {
                                failed.store(true, Ordering::Release);
                                return Err(error);
                            }
                        }
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| {
                    handle
                        .join()
                        .map_err(|_| anyhow!("training worker thread panicked"))?
                })
                .collect()
        });

        for result in results {
            result?;
        }
        Ok(())
    }
}

fn training_command(command: &mut Command) -> Result<(ExitStatus, Vec<u8>)> {
    // No pipes: the profile writer of a static binary holds them open until
    // the binary is reaped, and a read to their end comes before that.
    let mut log = tempfile::tempfile().context("creating temporary stderr file")?;
    let stderr_log = log.try_clone().context("cloning stderr file")?;
    let program = command.get_program().to_string_lossy().into_owned();
    let mut child = command
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr_log))
        .spawn()
        .with_context(|| format!("spawning {program}"))?;
    let status = wait_until(&mut child, Instant::now() + TIMEOUT)?;
    Ok((status, read_log_bytes(&mut log)))
}
