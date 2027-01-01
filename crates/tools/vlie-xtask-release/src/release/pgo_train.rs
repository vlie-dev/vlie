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
pub mod scenarios;
pub mod sources;

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use clap::{Args, Subcommand, ValueEnum};

use self::sources::{Source, sources};
use super::server::{log_tail, read_log_bytes};
use crate::release::{canonical_path, wait_until};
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

/// How long the BOLT runtime may write the profile of one run. It took over a
/// minute for `vavr` on ARM64.
const WRITER_LIMIT: Duration = Duration::from_secs(1800);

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

/// This process and those that started it, which name the binary as well.
fn callers() -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut process = std::process::id().to_string();
    while !matches!(process.as_str(), "" | "0" | "1") && found.insert(process.clone()) {
        let out = Command::new("ps")
            .args(["-o", "ppid=", "-p", &process])
            .output();
        process = match out {
            Ok(o) => String::from_utf8_lossy(&o.stdout).trim().to_owned(),
            Err(_) => break,
        };
    }
    found
}

/// Whether a process other than `callers` names `binary` in its command line.
/// `pgrep` exits with 1 when it finds none, and any other failure is an error:
/// a profile that is still being written must not count as complete.
pub fn runs(pgrep: &Path, binary: &Path, callers: &BTreeSet<String>) -> Result<bool> {
    let name = binary
        .to_str()
        .with_context(|| format!("the path {} is not UTF-8", binary.display()))?;
    let output = Command::new(pgrep)
        .args(["-f", &literal_pattern(name)])
        .output()
        .context("running pgrep")?;
    match output.status.code() {
        Some(0) => Ok(String::from_utf8_lossy(&output.stdout)
            .split_whitespace()
            .any(|pid| !callers.contains(pid))),
        Some(1) => Ok(false),
        _ => bail!(
            "pgrep failed: {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ),
    }
}

/// Waits until the writer of `profile` has ended, and returns how long that
/// took.
pub fn wait_for_writer(
    profile: &Path,
    limit: Duration,
    pause: Duration,
    mut runs: impl FnMut() -> Result<bool>,
) -> Result<Duration> {
    let start = Instant::now();
    while runs()? {
        let waited = start.elapsed();
        ensure!(
            waited < limit,
            "the BOLT profile writer still runs after {} s and has written {}",
            waited.as_secs(),
            profile_size(profile)
        );
        thread::sleep(pause);
    }
    Ok(start.elapsed())
}

fn profile_size(profile: &Path) -> String {
    fs::metadata(profile).map_or_else(
        |_| "no profile".to_owned(),
        |file| format!("a profile of {} bytes", file.len()),
    )
}

/// The POSIX extended regular expression that matches exactly `text`.
fn literal_pattern(text: &str) -> String {
    let mut pattern = String::with_capacity(text.len());
    for character in text.chars() {
        if r"\.[(*+?{|^$)".contains(character) {
            pattern.push('\\');
        }
        pattern.push(character);
    }
    pattern
}

fn resolve_optional_path(path: &Path) -> Result<PathBuf> {
    if path.exists() {
        canonical_path(path)
    } else if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

struct ConfigGuard {
    path: PathBuf,
    remove: bool,
}

impl Drop for ConfigGuard {
    fn drop(&mut self) {
        if self.remove {
            let _ = fs::remove_file(&self.path);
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
        if args.static_profile.is_some() && args.merge_fdata.is_none() {
            bail!("--static-profile requires --merge-fdata");
        }
        let binary = canonical_path(&args.binary)?;
        let profiles = args
            .profiles
            .as_deref()
            .map(resolve_optional_path)
            .transpose()?;
        let callers_set = if args.static_profile.is_some() {
            callers()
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
    pub fn env(
        &self,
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
        if let Some(profiles) = &self.profiles {
            let directory = profiles.join(scenario.as_str());
            fs::create_dir_all(&directory)?;
            let profile_file = directory.join("vlie-%m.profraw");
            env.push(("LLVM_PROFILE_FILE", profile_file.into_os_string()));
        }
        Ok(env)
    }

    /// Moves the profile a static binary left to a name of its own.
    ///
    /// The BOLT runtime forks a process from the instrumented binary, which
    /// writes the complete profile to one fixed path after the binary exits,
    /// then exits too. A profile taken earlier is cut off, and the next run
    /// would overwrite this one.
    pub fn collect(&self) -> std::result::Result<(), TrainError> {
        let Some(path) = &self.static_profile else {
            return Ok(());
        };
        let merge_fdata = self
            .merge_fdata
            .as_deref()
            .ok_or_else(|| anyhow!("--static-profile requires --merge-fdata"))?;

        let waited = wait_for_writer(path, WRITER_LIMIT, Duration::from_millis(100), || {
            runs(Path::new("pgrep"), &self.binary, &self.callers)
        })?;
        if waited >= Duration::from_secs(10) {
            let _ = writeln!(
                std::io::stdout(),
                "the BOLT profile writer ended after {} s and left {}",
                waited.as_secs(),
                profile_size(path)
            );
        }

        let usable = path.is_file()
            && fs::metadata(path).is_ok_and(|meta| meta.len() > 0)
            && Command::new(merge_fdata)
                .arg(path)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success());
        if !usable {
            let _ = fs::remove_file(path);
            return Err(TrainError::UnusableProfile);
        }
        let n = self.collected.fetch_add(1, Ordering::SeqCst) + 1;
        let mut renamed = OsString::from(path.as_os_str());
        renamed.push(format!(".{n}"));
        fs::rename(path, PathBuf::from(renamed))?;
        Ok(())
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
        let args: Vec<OsString> = args
            .into_iter()
            .map(|a| a.as_ref().to_os_string())
            .collect();
        let first = args
            .first()
            .map(|a| a.to_string_lossy().into_owned())
            .unwrap_or_default();

        // No pipes: the profile writer of a static binary holds them open until
        // the binary is reaped, and a read to their end comes before that.
        let mut log = tempfile::tempfile().context("creating temporary stderr file")?;
        let stderr_log = log.try_clone().context("cloning stderr file")?;
        let mut child = Command::new(&self.binary)
            .arg("--oneshot")
            .args(&args)
            .envs(env.iter().map(|(k, v)| (*k, v.as_os_str())))
            .stdout(Stdio::null())
            .stderr(Stdio::from(stderr_log))
            .spawn()
            .with_context(|| format!("spawning {}", self.binary.display()))?;

        let status = wait_until(&mut child, Instant::now() + TIMEOUT)?;
        let raw_errors = read_log_bytes(&mut log);

        // 1 means the command found something, as a check of a corpus project
        // does; anything else is a crash or a failed start.
        // 2 is also a wrong argument, which would train nothing.
        let ok_status = status.code().is_some_and(|code| statuses.contains(&code));
        let printed_usage = raw_errors.windows(11).any(|w| w == b"usage: vlie");
        if !ok_status || printed_usage {
            let errors = log_tail(&raw_errors);
            let code = status
                .code()
                .map_or_else(|| "signal".to_owned(), |c| c.to_string());
            return Err(TrainError::Failure(anyhow!(
                "{first} exited {code}\n{errors}"
            )));
        }
        self.collect()
    }

    fn project(&self, name: &str) -> Result<()> {
        let root = self.corpus.join(name);
        if !root.is_dir() {
            bail!(
                "training project {name} is missing from {}",
                self.corpus.display()
            );
        }
        let root = canonical_path(&root)?;
        let files = sources(&root)?;
        let config = root.join(".vlie.toml");
        let written = !config.exists();
        if written {
            fs::write(&config, CONFIG)?;
        }
        let _guard = ConfigGuard {
            path: config,
            remove: written,
        };
        for scenario in Scenario::ALL {
            self.scenario(&root, &files, scenario)?;
        }
        Ok(())
    }

    pub fn scenario(&self, root: &Path, files: &[Source], scenario: Scenario) -> Result<()> {
        for attempt in 1..=3 {
            match self.starts(root, files, scenario) {
                Ok(()) => return Ok(()),
                Err(TrainError::UnusableProfile) => {
                    if attempt == 3 {
                        let root_name = root.file_name().map_or_else(
                            || root.display().to_string(),
                            |n| n.to_string_lossy().into(),
                        );
                        bail!("{root_name}, {scenario}: BOLT wrote no usable profile");
                    }
                }
                Err(TrainError::Failure(error)) => return Err(error),
            }
        }
        Ok(())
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
        let root_name = root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into(),
        );
        for start in ["cold", "warm"] {
            let began = Instant::now();
            let result = match scenario {
                Scenario::Cli => self.cli(root, files, cache.path()),
                Scenario::Lsp => self.lsp(root, files, cache.path()),
                Scenario::Mcp => self.mcp(root, files, cache.path()),
            };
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

