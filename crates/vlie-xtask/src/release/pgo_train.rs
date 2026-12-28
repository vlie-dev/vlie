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

mod scenarios;
mod server;
mod sources;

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

use anyhow::{Context, Result, anyhow, bail};
use clap::{Args, Subcommand, ValueEnum};

use self::server::{log_tail, read_log_bytes};
use self::sources::{Source, sources};
use crate::release::{canonical_path, wait_until};
use crate::workspace::workspace_root;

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

pub(super) const TIMEOUT: Duration = Duration::from_secs(1800);

/// An instrumented engine is several times slower, so a script that takes ten
/// seconds for a user can pass the default deadline of a minute here.
const CONFIG: &str = "[starlark]\nscript_deadline_seconds = 600\n";

#[derive(Args)]
pub(crate) struct PgoTrainArgs {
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

#[derive(Args, Clone)]
struct FilterArgs {
    /// Select only the BOLT training subset.
    #[arg(long)]
    bolt: bool,
    /// Select every other project of each kind.
    #[arg(long)]
    half: bool,
    /// Restrict to one language category.
    #[arg(long, value_enum)]
    language: Option<Language>,
    /// Select a single training project by name.
    #[arg(long)]
    project: Option<String>,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum Language {
    Java,
    Kotlin,
    Mixed,
}

#[derive(Args)]
struct RunArgs {
    /// Path to the `vlied` executable to train.
    binary: PathBuf,
    /// Directory where per-scenario raw LLVM profiles are written.
    #[arg(long)]
    profiles: Option<PathBuf>,
    /// Use one thread per engine and train projects in parallel.
    #[arg(long)]
    parallel: bool,
    /// Fixed profile path written by a static BOLT-instrumented binary.
    #[arg(long)]
    static_profile: Option<PathBuf>,
    /// Path to `merge-fdata` used to validate static BOLT profiles.
    #[arg(long)]
    merge_fdata: Option<PathBuf>,
    #[command(flatten)]
    filter: FilterArgs,
}

#[derive(Clone, Copy)]
pub(super) enum Scenario {
    Cli,
    Lsp,
    Mcp,
}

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

pub(super) enum TrainError {
    Failure(anyhow::Error),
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
pub(crate) fn run(args: &PgoTrainArgs) -> Result<ExitCode> {
    match run_inner(args) {
        Ok(()) => Ok(ExitCode::SUCCESS),
        Err(error) => {
            eprintln!("::error::pgo: {error:#}");
            Ok(ExitCode::FAILURE)
        }
    }
}

fn run_inner(args: &PgoTrainArgs) -> Result<()> {
    match &args.command {
        PgoTrainCommand::List(filter) => {
            let names = selected(filter)?;
            println!("{}", names.join("\n"));
            Ok(())
        }
        PgoTrainCommand::Run(run_args) => {
            let names = selected(&run_args.filter)?;
            let repo_root = workspace_root()?;
            let corpus = match std::env::var_os("VLIE_PGO_CORPUS") {
                Some(val) if !val.is_empty() => PathBuf::from(val),
                _ => repo_root.join("tests/.cache/check-corpus"),
            };
            let trainer = Trainer::new(repo_root, corpus, run_args)?;
            trainer.run(&names)
        }
    }
}

fn selected(filter: &FilterArgs) -> Result<Vec<&'static str>> {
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

pub(super) struct Trainer {
    pub(super) repo_root: PathBuf,
    pub(super) binary: PathBuf,
    corpus: PathBuf,
    profiles: Option<PathBuf>,
    pub(super) bolt: bool,
    parallel: bool,
    static_profile: Option<PathBuf>,
    merge_fdata: Option<PathBuf>,
    collected: AtomicUsize,
    callers: BTreeSet<String>,
}

impl Trainer {
    fn new(repo_root: PathBuf, corpus: PathBuf, args: &RunArgs) -> Result<Self> {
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

    pub(super) fn env(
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
    pub(super) fn collect(&self) -> std::result::Result<(), TrainError> {
        let Some(path) = &self.static_profile else {
            return Ok(());
        };
        let merge_fdata = self
            .merge_fdata
            .as_deref()
            .ok_or_else(|| anyhow!("--static-profile requires --merge-fdata"))?;

        let binary_str = self.binary.to_string_lossy();
        let mut finished = false;
        for _ in 0..600 {
            let output = Command::new("pgrep")
                .args(["-f", binary_str.as_ref()])
                .output();
            let active = match output {
                Ok(out) => String::from_utf8_lossy(&out.stdout)
                    .split_whitespace()
                    .any(|pid| !self.callers.contains(pid)),
                Err(_) => false,
            };
            if !active {
                finished = true;
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        if !finished {
            return Err(TrainError::Failure(anyhow!(
                "the BOLT profile writer still runs after 60 s"
            )));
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

    pub(super) fn command<I, S>(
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

    fn scenario(&self, root: &Path, files: &[Source], scenario: Scenario) -> Result<()> {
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
            println!(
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

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_filter() -> FilterArgs {
        FilterArgs {
            bolt: false,
            half: false,
            language: None,
            project: None,
        }
    }

    #[test]
    fn selected_respects_filters_and_rejects_unknown_project() -> Result<()> {
        assert_eq!(selected(&empty_filter())?.len(), 30);

        let mut half_bolt = empty_filter();
        half_bolt.half = true;
        half_bolt.bolt = true;
        assert_eq!(
            selected(&half_bolt)?,
            vec!["vavr", "kotlin-result", "jackson-module-kotlin", "moshi"]
        );

        let mut bad = empty_filter();
        bad.project = Some("not-a-project".to_owned());
        let err = selected(&bad).unwrap_err();
        assert!(
            err.to_string()
                .contains("not-a-project isn't a training project")
        );
        Ok(())
    }

    #[test]
    fn trainer_env_returns_only_training_overrides() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let binary = dir.path().join("vlied");
        fs::write(&binary, b"")?;
        let profiles = dir.path().join("profiles");
        let cache = dir.path().join("cache");
        let args = RunArgs {
            binary,
            profiles: Some(profiles.clone()),
            parallel: true,
            static_profile: None,
            merge_fdata: None,
            filter: empty_filter(),
        };
        let trainer = Trainer::new(dir.path().to_path_buf(), dir.path().to_path_buf(), &args)?;
        let env = trainer.env(Scenario::Lsp, &cache)?;
        let keys: Vec<&str> = env.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            keys,
            vec![
                "XDG_CACHE_HOME",
                "LOCALAPPDATA",
                "VLIE_NO_DAEMON",
                "VLIE_JOBS",
                "LLVM_PROFILE_FILE",
            ]
        );
        assert!(profiles.join("lsp").is_dir());
        Ok(())
    }

    #[test]
    fn trainer_rejects_static_profile_without_merge_fdata() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let binary = dir.path().join("vlied");
        fs::write(&binary, b"")?;
        let args = RunArgs {
            binary,
            profiles: None,
            parallel: false,
            static_profile: Some(dir.path().join("profile.fdata")),
            merge_fdata: None,
            filter: empty_filter(),
        };
        let Err(err) = Trainer::new(dir.path().to_path_buf(), dir.path().to_path_buf(), &args)
        else {
            bail!("expected missing --merge-fdata to fail");
        };
        assert!(
            err.to_string()
                .contains("--static-profile requires --merge-fdata")
        );
        Ok(())
    }
}
