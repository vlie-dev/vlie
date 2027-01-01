// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask check-corpus` — runs the real `vlie` CLI binary's `check`
//! subcommand against a small, fixed set of downloaded real-world Java/Kotlin
//! projects and compares the result to a committed baseline.
//!
//! Unlike `crates/tools/vlie-source-conformance-corpus/src/corpus/` (the lexer/parser conformance
//! corpus, which calls stage APIs in-process over individual files), this is
//! a true end-to-end integration check: it builds the `vlie` binary and
//! shells out to `vlie check --all --no-sync --format json --limit 0 --project <dir>`, as a user who
//! wants every diagnostic would, against whole downloaded project trees.
//!
//! See `project/specs/SPC-0820-check-corpus-harness.md` for
//! the full design and the baseline schema.

mod artifact;
mod baseline;
mod cache;
mod check;
mod download;
mod environment;
mod openjdk;
mod report;
mod stats;
mod sync;

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::projects;
use anyhow::{Context, Result, bail};
use clap::Args;
use serde::{Deserialize, Serialize};

pub use report::{ReportArgs, run as run_report};

use check::{build_vlie_binary, check_project, unmeasured_report};

/// Arguments for `cargo xtask check-corpus`.
#[derive(Args)]
pub struct CheckCorpusArgs {
    /// Write this run's errors as the new baseline instead of comparing
    /// against the existing one. Keeps the existing baseline's
    /// `excluded_paths`, which are hand-curated.
    #[arg(long)]
    pub update_baseline: bool,
    /// Only run one project, by name (e.g. `guava`).
    #[arg(long)]
    pub project: Option<String>,
    /// Only run projects of this language.
    #[arg(long, value_enum)]
    pub(crate) language: Option<projects::Language>,
    /// Run each project twice and diff, instead of comparing to baselines.
    ///
    /// Under concurrency this stops being paranoia: it is the check that
    /// catches an ordering bug before it reaches a baseline.
    #[arg(long, conflicts_with = "update_baseline")]
    pub verify_determinism: bool,
    /// Ignore the result cache and re-check everything.
    #[arg(long)]
    pub no_cache: bool,
    /// Capture source-attributed types on the nightly corpus check.
    #[arg(long)]
    pub record_types: bool,
    /// Re-run the build system even when `.vlie/project.json` already exists.
    ///
    /// A sync that half-succeeded is cached forever, because its only test is
    /// whether the file is present. Use this after changing sync itself, or when
    /// a project's unresolved-reference rate says its classpath is incomplete.
    #[arg(long)]
    pub resync: bool,
    /// Run detached and return immediately; the report and status land in a log file.
    ///
    /// Even a two-minute synchronous gate is two minutes of not working.
    #[arg(long)]
    pub detach: bool,
    #[arg(long, hide = true, conflicts_with = "detach")]
    pub detached_child: bool,
    /// Cargo profile to build and measure. `release` builds fast and is the
    /// gate's default; `dist` is fat-LTO and is what published measurements
    /// should use.
    #[arg(long, default_value = "release")]
    pub profile: String,
    /// Check with this `vlie` binary instead of building one, so CI builds it
    /// once and every project's job checks with the same binary. It overrides
    /// `--profile`.
    #[arg(long, value_name = "PATH")]
    pub vlie: Option<PathBuf>,
    /// Projects to check concurrently; 0 auto-detects.
    ///
    /// Each project is an independent subprocess against its own directory and
    /// baseline, so this scales close to linearly — unlike the engine's own
    /// `--jobs`, which gets only the cores left over (see `engine_jobs`).
    #[arg(long, short = 'j')]
    pub jobs: Option<usize>,
    /// Download each selected project at its pinned commit and sync it, one
    /// at a time, then stop without building or checking anything.
    ///
    /// A sync runs the project's own build as far as the model needs, so this
    /// is the slow, network-bound half of a first run, done once.
    #[arg(long, conflicts_with_all = ["update_baseline", "verify_determinism", "list"])]
    pub prepare: bool,
    /// Print each selected project's snapshot directory, smallest project
    /// first, and stop. Other tools iterate the corpus through it.
    #[arg(long)]
    pub list: bool,
}

/// Worker threads granted to each `vlie check` subprocess: the machine's
/// cores split evenly over the projects checked at once (REQ-7022).
///
/// A core spent on *another project* returns close to 1.0 — the projects are
/// independent subprocesses sharing nothing but the stub cache — while the
/// same core spent on another *thread inside* a project returns about 0.2
/// (vavr 3.3x and jackson 3.3x at sixteen workers). So a full run, with more
/// projects than cores, gives each project one worker. A run with fewer
/// projects than cores would leave the rest idle, and a project checked
/// alone gets every core: elasticsearch's 33,797 files on one worker didn't
/// finish in 38 minutes.
fn engine_jobs(cores: usize, concurrent_projects: usize) -> usize {
    (cores / concurrent_projects.max(1)).max(1)
}

/// Why no project matches the arguments.
fn nothing_selected(args: &CheckCorpusArgs) -> String {
    let named = args
        .project
        .as_deref()
        .and_then(|name| projects::all().find(|p| p.name == name));
    match (&args.project, named) {
        (_, Some(project)) => format!(
            "{} is a {} project, so --language leaves it out",
            project.name,
            language_name(project.language)
        ),
        (Some(name), None) => format!(
            "no corpus project named {name:?} (known: {})",
            projects::all()
                .map(|p| p.name)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        (None, None) => "no corpus project has that language".to_owned(),
    }
}

/// `language` as `--language` spells it.
fn language_name(language: projects::Language) -> &'static str {
    match language {
        projects::Language::Java => "java",
        projects::Language::Kotlin => "kotlin",
        projects::Language::Mixed => "mixed",
    }
}

/// What the serial preparation left of the selected projects.
struct Prepared {
    /// The projects checked out at their pins, with their directories.
    projects: Vec<(&'static projects::Project, PathBuf)>,
    /// The projects whose download failed, with the reason.
    undownloaded: Vec<(&'static projects::Project, anyhow::Error)>,
    /// Every project left without a model, those two kinds together, in the
    /// order given.
    unmodeled: Vec<&'static str>,
    /// Why a project's sync failed, whether or not an earlier model stays.
    sync_errors: BTreeMap<&'static str, String>,
    /// How long each project took to prepare.
    times: BTreeMap<&'static str, PreparationTime>,
}

/// The wall time of one project's preparation, in seconds.
#[derive(Copy, Clone, Default)]
struct PreparationTime {
    download: f64,
    sync: f64,
}

/// Records in each project's artifact how long its preparation took.
fn record_preparation(
    projects: &mut [artifact::ProjectArtifact],
    times: &BTreeMap<&'static str, PreparationTime>,
) {
    for project in projects {
        if let Some(time) = times.get(project.name.as_str()) {
            project.download_secs = time.download;
            project.sync_secs = time.sync;
        }
    }
}

/// Downloads each of `selected` with `download` and models it.
///
/// Downloading and syncing mutate shared state (the cache directory, and
/// Maven's/Gradle's own caches) and are not safe to run concurrently. They
/// are also cheap once a project is present, so they stay sequential and only
/// the checks fan out. A failure is that project's own: the others are still
/// prepared, and a run of hours doesn't end on one unreachable repository.
fn prepare(
    selected: &[&'static projects::Project],
    resync: bool,
    download: impl Fn(&projects::Project) -> Result<PathBuf>,
) -> Prepared {
    let mut prepared = Prepared {
        projects: Vec::with_capacity(selected.len()),
        undownloaded: Vec::new(),
        unmodeled: Vec::new(),
        sync_errors: BTreeMap::new(),
        times: BTreeMap::new(),
    };
    for &project in selected {
        let started = std::time::Instant::now();
        let downloaded = download(project);
        let time = prepared.times.entry(project.name).or_default();
        time.download = started.elapsed().as_secs_f64();
        let dir = match downloaded {
            Ok(dir) => dir,
            Err(error) => {
                let _ = writeln!(
                    std::io::stderr(),
                    "Warning: {} wasn't downloaded: {error:#}",
                    project.name
                );
                prepared.unmodeled.push(project.name);
                prepared
                    .undownloaded
                    .push((project, error.context("the project wasn't downloaded")));
                continue;
            }
        };
        let started = std::time::Instant::now();
        let modeled = match project.model {
            projects::Model::Sync | projects::Model::SyncExcluding(_) => {
                sync::ensure_synced(project, &dir, resync).map_err(|e| e.to_string())
            }
            projects::Model::OpenJdk { feature } => openjdk::ensure_model(&dir, feature)
                .map(|()| None)
                .map_err(|e| format!("{e:#}")),
        };
        time.sync = started.elapsed().as_secs_f64();
        match modeled {
            Ok(None) => {}
            // The last model stays in use, so the project isn't model-less.
            Ok(Some(stale)) => {
                prepared.sync_errors.insert(project.name, stale);
            }
            Err(error) => {
                prepared.unmodeled.push(project.name);
                prepared.sync_errors.insert(project.name, error);
            }
        }
        prepared.projects.push((project, dir));
    }
    prepared
}

/// One error from `vlie check --format json`. Locations are 1-based; the
/// message and column are retained for diagnosis when the CLI supplies them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct DiagnosticRecord {
    file: String,
    line: u32,
    code: String,
    severity: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    column: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

/// One project's report, buffered so concurrent projects do not interleave.
///
/// Emitted in **project order, never completion order**: two runs of the same
/// commit then produce byte-identical logs, and a diff between runs means
/// something. Completion order would reorder on every run purely from
/// scheduling.
struct ProjectReport {
    stdout: String,
    stderr: String,
    crashed: bool,
    regressed: bool,
    artifact: artifact::ProjectArtifact,
}

fn select(
    project: Option<&str>,
    language: Option<projects::Language>,
) -> Vec<&'static projects::Project> {
    projects::all()
        .filter(|p| project.is_none_or(|name| name == p.name))
        .filter(|p| language.is_none_or(|lang| lang == p.language))
        .collect()
}

fn order_projects(
    prepared: &mut [(&projects::Project, PathBuf)],
    previous: Option<&artifact::RunArtifact>,
) {
    if let Some(prev) = previous {
        let known = prev.by_name();
        prepared.sort_by(|(a, _), (b, _)| {
            let cost = |name: &str| known.get(name).map_or(f64::INFINITY, |p| p.duration_secs);
            cost(b.name)
                .total_cmp(&cost(a.name))
                .then_with(|| a.name.cmp(b.name))
        });
    }
}

fn job_count(
    requested: Option<usize>,
    cores: usize,
    memory: Option<u64>,
    previous: Option<&artifact::RunArtifact>,
) -> usize {
    match requested {
        None | Some(0) => memory_bounded_jobs(previous, cores, memory),
        Some(n) => n.min(cores),
    }
}

struct InFlight<'a>(&'a AtomicUsize);
impl<'a> InFlight<'a> {
    fn start(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::Relaxed);
        Self(count)
    }
}
impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn progress_line(done: usize, total: usize, name: &str, in_flight: usize, elapsed: f64) -> String {
    format!("  [{done}/{total}] {name} ({in_flight} in flight, {elapsed:.0}s elapsed)")
}

/// Run the selected project corpus command and return its CLI exit status.
///
/// # Errors
/// Returns an error when the command cannot complete its preparation or reporting.
pub fn run(args: &CheckCorpusArgs) -> Result<u8> {
    let selected = select(args.project.as_deref(), args.language);
    if selected.is_empty() {
        bail!("{}", nothing_selected(args));
    }

    let root = workspace_root();
    if args.list {
        for project in &selected {
            let _ = writeln!(
                std::io::stdout(),
                "{}",
                download::cache_dir(&root, project).display()
            );
        }
        return Ok(0);
    }

    if args.detach {
        detach()?;
        return Ok(0);
    }

    let Prepared {
        projects: mut prepared,
        undownloaded,
        unmodeled,
        sync_errors,
        times,
    } = prepare(&selected, args.resync, |project| {
        download::ensure_downloaded(&root, project)
    });
    if args.prepare {
        if !unmodeled.is_empty() {
            bail!(
                "{} project(s) have no model and would be checked without a classpath: {}; \
                 rerun after fixing what each one's warning above names, with --resync if that \
                 is its build",
                unmodeled.len(),
                unmodeled.join(", ")
            );
        }
        let _ = writeln!(
            std::io::stdout(),
            "Prepared {} project(s) with a model at each pinned commit.",
            prepared.len()
        );
        return Ok(0);
    }

    let binary = match &args.vlie {
        Some(path) if path.is_file() => path.clone(),
        Some(path) => bail!("--vlie names {}, which isn't a file", path.display()),
        None => build_vlie_binary(&root, &args.profile)?,
    };

    let previous = artifact::RunArtifact::previous(&root);
    // Durations, memory and counts from another environment are not estimates
    // or baselines for this one (`REQ-3761`); the merge below keeps them.
    let environment = environment::Environment::detect(&root);
    let environment = environment.as_ref();
    let comparable = previous.as_ref().map(|p| p.comparable_with(environment));

    // Longest-processing-time-first. With one project dominating the tail, LPT
    // is the difference between a makespan of `max(project)` and one of
    // `max(project)` plus a chunk of everything else — the heavy projects have
    // to start first or the machine waits on them at the end. Durations come
    // from the previous run's artifact; without one, declaration order stands.
    order_projects(&mut prepared, comparable.as_ref());
    let cores = available_cores();
    let jobs = job_count(args.jobs, cores, total_memory_bytes(), previous.as_ref());
    if let Some(requested) = args.jobs.filter(|&n| n > cores) {
        let _ = writeln!(
            std::io::stderr(),
            "Clamping --jobs {requested} to {cores} available cores"
        );
    }
    // Every project reads the same two binaries, so they are hashed once.
    let binaries = (!args.no_cache && !args.verify_determinism && !args.record_types)
        .then(|| cache::binaries_digest(&binary))
        .flatten();
    let total = prepared.len();
    let concurrent = jobs.min(total).max(1);
    let workers = engine_jobs(cores, concurrent);
    let _ = writeln!(
        std::io::stderr(),
        "Checking {total} project(s), {concurrent} at a time, {workers} worker(s) each..."
    );

    let done = AtomicUsize::new(0);
    let in_flight = AtomicUsize::new(0);
    let started = std::time::Instant::now();
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(concurrent)
        .thread_name(|i| format!("check-corpus-{i}"))
        .build()
        .context("building the harness thread pool")?;

    let reports: Vec<ProjectReport> = pool.install(|| {
        use rayon::prelude::*;
        prepared
            .par_iter()
            .map(|(project, dir)| {
                let sync_error = sync_errors.get(project.name).map(String::as_str);
                let baseline = baseline::baseline_path(&root, project.name);
                let prepared = check::Preparation {
                    sync_error,
                    environment,
                    baseline: &baseline,
                    binaries: binaries.as_deref(),
                };
                let active = InFlight::start(&in_flight);
                let report = check_project(&binary, project, dir, &root, args, workers, &prepared);
                drop(active);
                // Progress on stderr, so a long run still says what it is doing
                // even though the reports themselves are held back for ordering.
                let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                let _ = writeln!(
                    std::io::stderr(),
                    "{}",
                    progress_line(
                        n,
                        total,
                        project.name,
                        in_flight.load(Ordering::Relaxed),
                        started.elapsed().as_secs_f64()
                    )
                );
                report
            })
            .collect()
    });

    // Reports are emitted in *declaration* order, not the order LPT ran them
    // in: scheduling decides what is computed first, never what is reported
    // first, so two runs of one commit produce identical logs.
    let mut by_project: Vec<(&projects::Project, ProjectReport)> = prepared
        .iter()
        .map(|(project, _)| *project)
        .zip(reports)
        .collect();
    by_project.extend(undownloaded.iter().map(|(project, error)| {
        let dir = download::cache_dir(&root, project);
        let report = unmeasured_report(project, &dir, None, environment, error);
        (*project, report)
    }));
    let commit = artifact::current_commit(&root);
    let RenderedRun {
        stdout,
        stderr,
        status,
        mut artifacts,
    } = render_reports(
        by_project,
        &ReportContext {
            previous: previous.as_ref(),
            environment,
            commit: &commit,
            detail: if args.verify_determinism
                || args.update_baseline
                || std::env::var_os("VLIE_PHASES").is_some()
            {
                Detail::All
            } else {
                Detail::Changes
            },
        },
    );
    let _ = write!(std::io::stdout(), "{stdout}");
    let _ = write!(std::io::stderr(), "{stderr}");
    record_preparation(&mut artifacts, &times);
    let run = artifact::RunArtifact {
        commit,
        started_unix: artifact::now_unix(),
        harness_jobs: concurrent,
        duration_secs: started.elapsed().as_secs_f64(),
        observed_codes: artifact::observed_codes(&artifacts),
        projects: artifacts,
    };
    match run.write(&root, previous.as_ref()) {
        Ok(path) => {
            let _ = writeln!(std::io::stdout(), "\nRun artifact: {}", path.display());
        }
        // A failed artifact write must not fail the gate: it is measurement,
        // not the verdict.
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "could not write the run artifact: {e}");
        }
    }

    Ok(status)
}

fn exit_status(reports: &[artifact::ProjectArtifact]) -> u8 {
    if reports.iter().any(|p| p.crashed) {
        2
    } else if reports.iter().any(|p| p.regressed) {
        1
    } else {
        0
    }
}

#[derive(Clone, Copy)]
enum Detail {
    All,
    Changes,
}

struct ReportContext<'a> {
    previous: Option<&'a artifact::RunArtifact>,
    environment: Option<&'a environment::Environment>,
    commit: &'a str,
    detail: Detail,
}

struct RenderedRun {
    stdout: String,
    stderr: String,
    status: u8,
    artifacts: Vec<artifact::ProjectArtifact>,
}

fn render_reports(
    mut reports: Vec<(&projects::Project, ProjectReport)>,
    context: &ReportContext<'_>,
) -> RenderedRun {
    let position: BTreeMap<&str, usize> = projects::all()
        .enumerate()
        .map(|(i, p)| (p.name, i))
        .collect();
    reports.sort_by_key(|(project, _)| position.get(project.name).copied());
    let mut artifacts = Vec::with_capacity(reports.len());
    for (_, report) in &mut reports {
        report.artifact.commit = context.commit.to_owned();
        report.artifact.crashed = report.crashed;
        report.artifact.regressed = report.regressed;
        artifacts.push(report.artifact.clone());
    }
    let history = context
        .previous
        .map(artifact::RunArtifact::by_name)
        .unwrap_or_default();
    let mut summary: Vec<_> = artifacts.iter().collect();
    summary.sort_by_key(|p| (!p.regressed, !p.crashed));
    let mut out = String::from("Since each project's previous run:\n");
    let mut err = String::new();
    let mut unchanged = BTreeSet::new();
    for project in summary {
        let before = history.get(project.name.as_str()).copied();
        if render_delta(&mut out, &mut err, project, before, context.environment) {
            unchanged.insert(project.name.as_str());
        }
    }
    for (project, report) in reports {
        if matches!(context.detail, Detail::All) || !unchanged.contains(project.name) {
            let _ = writeln!(
                out,
                "\n=== {} ({} {} at {}) ===",
                project.name,
                project.repo,
                project.branch,
                &project.commit[..12]
            );
            out.push_str(&report.stdout);
        }
        if !report.stderr.is_empty() {
            let _ = writeln!(err, "\n=== {} ===", project.name);
            err.push_str(&report.stderr);
        }
    }
    out.push_str(&report_coverage(&artifacts));
    RenderedRun {
        stdout: out,
        stderr: err,
        status: exit_status(&artifacts),
        artifacts,
    }
}

/// Re-run this command in the background, writing its output to a log.
///
/// Returns as soon as the child is spawned. The exit code, the report and the
/// delta against the previous run all land in the log — which is the whole
/// point: a gate that blocks is a gate that gets skipped.
fn detach() -> Result<()> {
    let root = workspace_root();
    let dir = root.join(artifact::ARTIFACT_DIR);
    std::fs::create_dir_all(&dir)?;
    let log = dir.join("check-corpus.log");
    let handle =
        std::fs::File::create(&log).with_context(|| format!("creating {}", log.display()))?;
    let errors = handle.try_clone()?;

    let child = Command::new(std::env::current_exe()?)
        .args(detached_args(std::env::args_os().skip(1)))
        .stdout(handle)
        .stderr(errors)
        .spawn()
        .context("spawning the detached run")?;

    let _ = writeln!(
        std::io::stdout(),
        "check-corpus running detached as pid {}.",
        child.id()
    );
    let _ = writeln!(std::io::stdout(), "  log:  {}", log.display());
    let _ = writeln!(std::io::stdout(), "  wait: tail -f {}", log.display());
    Ok(())
}

fn detached_args(args: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
    args.into_iter()
        .filter(|arg| arg != "--detach")
        .chain(std::iter::once("--detached-child".into()))
        .collect()
}

/// The workspace root, so cache and artifact paths do not depend on the cwd.
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// How many projects to check at once, bounded by memory rather than by cores.
///
/// Core count is the wrong limit here, and the corpus proves it: peak RSS spans
/// 97 MB (disruptor) to 14,095 MB (elasticsearch), so sixteen concurrent checks
/// are bounded by their *bases*, not by the 2-5 MB each extra worker thread
/// costs. Running the whole corpus sixteen-wide would want well over 100 GB.
///
/// Without a previous run's measurements there is nothing to derive from, so
/// this falls back to the core count and the first run teaches the second.
/// Peak memory is a safety bound, not a comparison, so measurements from any
/// environment count.
fn memory_bounded_jobs(
    previous: Option<&artifact::RunArtifact>,
    cores: usize,
    memory: Option<u64>,
) -> usize {
    let Some(prev) = previous else { return cores };
    let peak = prev
        .projects
        .iter()
        .map(|p| p.peak_rss_bytes)
        .max()
        .unwrap_or(0);
    if peak == 0 {
        return cores;
    }
    // Budget half of physical memory: the rest belongs to the machine's owner,
    // and a harness that OOM-kills the desktop it runs on is not faster.
    let budget = memory.map(|m| m / 2).unwrap_or(0);
    if budget == 0 {
        return cores;
    }
    cores.min((budget / peak).max(1) as usize)
}

fn available_cores() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
}

#[cfg(target_os = "macos")]
fn total_memory_bytes() -> Option<u64> {
    let out = Command::new("sysctl")
        .args(["-n", "hw.memsize"])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

#[cfg(not(target_os = "macos"))]
fn total_memory_bytes() -> Option<u64> {
    // `MemTotal:   16311456 kB`
    let meminfo = std::fs::read_to_string("/proc/meminfo").ok()?;
    meminfo
        .lines()
        .find_map(|l| l.strip_prefix("MemTotal:"))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|n| n.parse::<u64>().ok())
        .map(|kb| kb * 1024)
}

/// Which implemented diagnostic codes the corpus never exercises.
///
/// A code that never fires on twenty real projects is a code the corpus does not
/// protect — it rests entirely on gold fixtures. The list is actionable twice
/// over: it names those codes, and it says what kind of project the corpus is
/// missing. It is also the honest denominator for any claim about corpus
/// strength.
fn report_coverage(projects: &[artifact::ProjectArtifact]) -> String {
    let observed = artifact::observed_codes(projects);
    let implemented: BTreeSet<_> = vlie_diagnostics::DiagnosticKind::ALL
        .iter()
        .map(|kind| kind.code())
        .collect();
    let never: Vec<_> = implemented
        .iter()
        .copied()
        .filter(|code| !observed.contains(*code))
        .collect();
    format!(
        "\nCoverage: {} of {} implemented code(s) observed on the corpus ({} unexercised).\n  Implemented: {}\n  Observed: {}\n  Never observed: {}\n",
        implemented.len() - never.len(),
        implemented.len(),
        never.len(),
        implemented.into_iter().collect::<Vec<_>>().join(", "),
        observed.into_iter().collect::<Vec<_>>().join(", "),
        never.join(", ")
    )
}

fn render_delta(
    out: &mut String,
    err: &mut String,
    project: &artifact::ProjectArtifact,
    before: Option<&artifact::ProjectArtifact>,
    environment: Option<&environment::Environment>,
) -> bool {
    let comparable = before.filter(|p| {
        environment::Environment::compare(p.environment.as_ref(), environment).is_comparable()
    });
    let unchanged = comparable.is_some_and(|p| {
        project.measured()
            && !project.regressed
            && p.measured()
            && p.exclusions == project.exclusions
            && p.model_incomplete == project.model_incomplete
            && p.counted == project.counted
            && p.by_code == project.by_code
            && p.added_entries == project.added_entries
            && p.fixed_entries == project.fixed_entries
            && p.added == project.added
            && p.fixed == project.fixed
            && p.crashed == project.crashed
            && p.regressed == project.regressed
            && p.sync == project.sync
            && p.sync_error == project.sync_error
            && p.failed_builds == project.failed_builds
            && p.unresolved_builds == project.unresolved_builds
            && p.parse_failure_files == project.parse_failure_files
            && p.unresolved_per_kloc == project.unresolved_per_kloc
            && p.top_files == project.top_files
            && p.distinct_file_code == project.distinct_file_code
            && p.distinct_codes == project.distinct_codes
            && p.baseline == project.baseline
            && p.has_baseline == project.has_baseline
            && p.baseline_stale == project.baseline_stale
    });
    if let Some(p) = comparable {
        let _ = writeln!(
            err,
            "  {}: {:.2}s -> {:.2}s, peak RSS {} -> {} bytes",
            project.name,
            p.duration_secs,
            project.duration_secs,
            p.peak_rss_bytes,
            project.peak_rss_bytes
        );
    } else {
        let _ = writeln!(
            err,
            "  {}: {:.2}s, peak RSS {} bytes",
            project.name, project.duration_secs, project.peak_rss_bytes
        );
    }
    if project.crashed {
        let _ = writeln!(
            out,
            "  {} CRASH: {}; {}",
            project.name,
            project.ending(),
            project.sync_label()
        );
        return false;
    }
    if project.determinism {
        let outcome = if project.regressed {
            "NONDETERMINISTIC"
        } else {
            "deterministic across two runs"
        };
        let _ = writeln!(
            out,
            "  {}: {outcome}; {}",
            project.name,
            project.sync_label()
        );
        return false;
    }
    if unchanged {
        let _ = write!(
            out,
            "  {} unchanged ({} counted)",
            project.name, project.counted
        );
        render_health(out, project);
        render_conditions(out, project);
        for (file, count) in &project.top_files {
            let _ = write!(out, "; {file} ({count})");
        }
        for exclusion in &project.exclusions {
            let _ = write!(
                out,
                "; {}",
                exclusion.to_string().replace(['\r', '\n'], " ")
            );
        }
        out.push('\n');
        return true;
    }
    let comparable = comparable.filter(|p| p.measured());
    let status = if project.regressed { " REGRESSION" } else { "" };
    let _ = write!(out, "  {}{status}: ", project.name);
    match (before, comparable) {
        (_, Some(p)) => {
            let _ = writeln!(
                out,
                "{} -> {} counted since {}",
                p.counted, project.counted, p.commit
            );
        }
        (None, _) => {
            let _ = writeln!(out, "first run ({} counted)", project.counted);
        }
        (Some(p), _) if !p.measured() => {
            let _ = writeln!(
                out,
                "previous run (since {}) did not measure counted diagnostics; {} counted",
                p.commit, project.counted
            );
        }
        (Some(p), _) => {
            let _ = writeln!(
                out,
                "previous run (since {}) was in another or an unknown environment",
                p.commit
            );
        }
    }
    let _ = writeln!(out, "    {} added entries", project.added);
    render_entries(out, &project.added_entries);
    if let Some(p) = comparable {
        for (code, was, now) in stats::code_deltas(&project.by_code, &p.by_code) {
            let _ = writeln!(out, "    {code}: {was} -> {now}");
        }
    }
    if project.baseline_stale.is_none() && project.has_baseline {
        let _ = writeln!(out, "    {} fixed entries", project.fixed);
        render_entries(out, &project.fixed_entries);
    }
    out.push_str("    health");
    render_health(out, project);
    render_conditions(out, project);
    out.push('\n');
    false
}

fn render_health(out: &mut String, project: &artifact::ProjectArtifact) {
    let _ = write!(
        out,
        "; {}; {} failed builds, {} builds with unresolved dependencies; {} distinct (file, code), {} distinct code(s), {} file(s) with syntax errors, {:.2} unresolved/kloc",
        project.sync_label(),
        project.failed_builds.len(),
        project.unresolved_builds.len(),
        project.distinct_file_code,
        project.distinct_codes,
        project.parse_failure_files,
        project.unresolved_per_kloc
    );
}

fn render_conditions(out: &mut String, project: &artifact::ProjectArtifact) {
    if let Some(error) = &project.sync_error {
        let _ = write!(
            out,
            "; sync or model load failed: {}",
            error.replace(['\r', '\n'], " ")
        );
    }
    if let Some(stale) = &project.baseline_stale {
        let _ = write!(
            out,
            "; baseline is stale: {}; fixed errors are not compared",
            stale.replace(['\r', '\n'], " ")
        );
    } else if !project.has_baseline {
        out.push_str("; no baseline; fixed errors are not compared");
    }
}

fn render_entries(out: &mut String, entries: &[baseline::BaselineEntry]) {
    for entry in entries.iter().take(artifact::LISTED_ENTRIES) {
        let _ = writeln!(out, "      {} {}:{}", entry.code, entry.file, entry.line);
    }
    if entries.len() > artifact::LISTED_ENTRIES {
        let _ = writeln!(
            out,
            "      ... and {} more",
            entries.len() - artifact::LISTED_ENTRIES
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// REQ-7022: concurrent projects times workers never exceeds the cores.
    #[test]
    fn workers_split_the_cores_over_the_projects_checked_at_once() {
        assert_eq!(engine_jobs(16, 16), 1);
        assert_eq!(engine_jobs(16, 20), 1, "more projects than cores");
        assert_eq!(engine_jobs(16, 1), 16, "a project alone gets every core");
        assert_eq!(engine_jobs(16, 3), 5);
        for concurrent in 1..=16 {
            assert!(engine_jobs(16, concurrent) * concurrent <= 16);
        }
        assert_eq!(engine_jobs(16, 0), 16);
    }

    #[test]
    fn selection_and_scheduling() {
        let all = select(None, None);
        for language in [
            projects::Language::Java,
            projects::Language::Kotlin,
            projects::Language::Mixed,
        ] {
            let chosen = select(None, Some(language));
            assert!(!chosen.is_empty());
            assert!(chosen.iter().all(|p| p.language == language));
            assert_eq!(select(Some(chosen[0].name), Some(language)).len(), 1);
        }
        assert!(select(Some("missing"), None).is_empty());
        assert_eq!(select(Some(all[0].name), None).len(), 1);
        assert!(select(Some(all[0].name), Some(projects::Language::Kotlin)).is_empty());
        let mut prepared: Vec<_> = all.iter().take(3).map(|p| (*p, PathBuf::new())).collect();
        let names: Vec<_> = prepared.iter().map(|(p, _)| p.name).collect();
        order_projects(&mut prepared, None);
        assert_eq!(
            prepared.iter().map(|(p, _)| p.name).collect::<Vec<_>>(),
            names
        );
        let mut history = artifact::tests::run("old", &[(names[0], 0), (names[1], 0)]);
        history.projects[1].duration_secs = 2.0;
        order_projects(&mut prepared, Some(&history));
        assert_eq!(
            prepared.iter().map(|(p, _)| p.name).collect::<Vec<_>>(),
            [names[2], names[1], names[0]]
        );
    }

    #[test]
    fn jobs_and_progress() {
        let mut history = artifact::tests::run("old", &[("guava", 0)]);
        history.projects[0].peak_rss_bytes = 100;
        assert_eq!(job_count(None, 8, Some(600), Some(&history)), 3);
        assert_eq!(job_count(Some(0), 8, Some(100), Some(&history)), 1);
        assert_eq!(job_count(None, 8, None, Some(&history)), 8);
        assert_eq!(job_count(None, 8, Some(10000), Some(&history)), 8);
        assert_eq!(job_count(None, 8, Some(10000), None), 8);
        assert_eq!(job_count(Some(2), 8, Some(100), Some(&history)), 2);
        assert_eq!(job_count(Some(20), 8, Some(600), Some(&history)), 8);
        let count = AtomicUsize::new(0);
        let result = (|| -> Result<()> {
            let _active = InFlight::start(&count);
            assert_eq!(count.load(Ordering::Relaxed), 1);
            bail!("check failed")
        })();
        assert!(result.is_err());
        assert_eq!(count.load(Ordering::Relaxed), 0);
        assert_eq!(
            progress_line(1, 3, "guava", 2, 4.0),
            "  [1/3] guava (2 in flight, 4s elapsed)"
        );
    }

    #[test]
    fn delta_uses_each_projects_comparable_history() {
        let full = artifact::tests::run("aaa", &[("guava", 10), ("vavr", 3)]);
        let only_vavr = artifact::tests::run("bbb", &[("vavr", 4)]);
        let latest = only_vavr.merged_over(&full);
        let mut current = artifact::tests::run("ccc", &[("guava", 10), ("vavr", 4)]);
        let env = environment::tests::env("test", "jdk");
        let history = latest.by_name();
        let mut out = String::new();
        let mut err = String::new();
        assert!(render_delta(
            &mut out,
            &mut err,
            &current.projects[0],
            history.get("guava").copied(),
            Some(&env)
        ));
        current.projects[1].by_code.insert("J06004".into(), 4);
        assert!(!render_delta(
            &mut out,
            &mut err,
            &current.projects[1],
            history.get("vavr").copied(),
            Some(&env)
        ));
        assert!(out.contains("4 -> 4 counted since bbb"));
        assert!(out.contains("J06004: 0 -> 4"));
        let other = environment::tests::env("ci", "jdk");
        assert!(!render_delta(
            &mut out,
            &mut err,
            &current.projects[0],
            history.get("guava").copied(),
            Some(&other)
        ));
        assert!(out.contains("another or an unknown environment"));
        let coverage = report_coverage(&current.projects);
        assert!(coverage.contains("Observed: J06004\n"));
        let implemented = vlie_diagnostics::DiagnosticKind::ALL[0].code();
        let mut current = artifact::tests::run("ccc", &[("guava", 1)]);
        current.projects[0].by_code.insert(implemented.into(), 1);
        let coverage = report_coverage(&current.projects);
        let never = coverage
            .lines()
            .find(|line| line.starts_with("  Never observed: "))
            .unwrap();
        assert!(
            !never
                .trim_start_matches("  Never observed: ")
                .split(", ")
                .any(|code| code == implemented)
        );
        assert!(coverage.contains(&format!("  Observed: {implemented}\n")));
    }

    #[test]
    fn collapsed_report_preserves_health_and_exclusions() {
        let project = projects::all().next().unwrap();
        let mut previous = artifact::tests::run("old", &[(project.name, 3)]);
        let a = &mut previous.projects[0];
        a.baseline_stale = Some("recorded elsewhere".into());
        a.sync_error = Some("previous model retained".into());
        a.unresolved_builds.push("app: dependency".into());
        a.distinct_file_code = 2;
        a.distinct_codes = 1;
        a.parse_failure_files = 1;
        a.unresolved_per_kloc = 2.5;
        a.exclusions.push(artifact::ExclusionReport {
            prefix: "gen".into(),
            reason: "generated".into(),
            count: 4,
        });
        let env = environment::tests::env("test", "jdk");
        let reports = || {
            vec![(
                project,
                ProjectReport {
                    stdout: "full block\n".into(),
                    stderr: "warning\n".into(),
                    crashed: false,
                    regressed: false,
                    artifact: previous.projects[0].clone(),
                },
            )]
        };
        let mut context = ReportContext {
            previous: Some(&previous),
            environment: Some(&env),
            commit: "new",
            detail: Detail::Changes,
        };
        let rendered = render_reports(reports(), &context);
        let line = rendered
            .stdout
            .lines()
            .find(|line| line.contains("unchanged"))
            .unwrap();
        for text in [
            "partly synced",
            "2 distinct (file, code)",
            "1 distinct code(s)",
            "1 file(s) with syntax errors",
            "2.50 unresolved/kloc",
            "baseline is stale",
            "fixed errors are not compared",
            "previous model retained",
            "excluded 4 diagnostic(s) under 'gen'",
        ] {
            assert!(line.contains(text), "missing {text}: {line}");
        }
        assert!(!rendered.stdout.contains("full block"));
        assert!(
            rendered
                .stderr
                .contains(&format!("=== {} ===\nwarning", project.name))
        );
        context.detail = Detail::All;
        assert!(
            render_reports(reports(), &context)
                .stdout
                .contains("full block")
        );
        let mut missing = previous.projects[0].clone();
        missing.has_baseline = false;
        missing.baseline_stale = None;
        let mut out = String::new();
        assert!(render_delta(
            &mut out,
            &mut String::new(),
            &missing,
            Some(&missing),
            Some(&env)
        ));
        assert!(out.contains("no baseline"));
    }

    #[test]
    fn delta_withholds_unmeasured_statistics() {
        let previous = artifact::tests::run("old", &[("guava", 10)]);
        let mut current = artifact::tests::run("new", &[("guava", 0)]);
        let before = &previous.projects[0];
        let now = &mut current.projects[0];
        let env = environment::tests::env("test", "jdk");
        now.crashed = true;
        now.exit_code = Some(2);
        let mut out = String::new();
        assert!(!render_delta(
            &mut out,
            &mut String::new(),
            now,
            Some(before),
            Some(&env)
        ));
        assert!(out.contains("CRASH: `vlie check` exited with code 2"));
        assert!(
            !out.contains("counted")
                && !out.contains("fixed entries")
                && !out.contains("syntax errors")
        );
        now.crashed = false;
        now.determinism = true;
        for (regressed, expected) in [
            (false, "deterministic across two runs"),
            (true, "NONDETERMINISTIC"),
        ] {
            now.regressed = regressed;
            out.clear();
            assert!(!render_delta(
                &mut out,
                &mut String::new(),
                now,
                Some(before),
                Some(&env)
            ));
            assert!(out.contains(expected));
            assert!(
                !out.contains("counted")
                    && !out.contains("fixed entries")
                    && !out.contains("syntax errors")
            );
        }
        out.clear();
        assert!(!render_delta(
            &mut out,
            &mut String::new(),
            before,
            Some(now),
            Some(&env)
        ));
        assert!(out.contains("did not measure counted diagnostics"));
        assert!(!out.contains("0 -> 10"));
        now.determinism = false;
        now.baseline_stale = Some("unknown baseline environment".into());
        out.clear();
        assert!(!render_delta(
            &mut out,
            &mut String::new(),
            now,
            Some(before),
            Some(&env)
        ));
        assert!(out.contains("fixed errors are not compared"));
        assert!(!out.contains("0 fixed entries"));
    }

    /// REQ-7051: every project left without a model is named, one whose
    /// download failed included, and that failure ends no other project.
    #[test]
    fn a_failed_download_leaves_the_other_projects_prepared() {
        let selected: Vec<_> = projects::all()
            .filter(|p| matches!(p.model, projects::Model::Sync))
            .take(2)
            .collect();
        // A checkout with no build file, which no sync can model.
        let checkout = tempfile::tempdir().unwrap();
        let prepared = prepare(&selected, false, |project| {
            if project.name == selected[0].name {
                bail!("unreachable host");
            }
            Ok(checkout.path().to_path_buf())
        });
        assert_eq!(prepared.unmodeled, [selected[0].name, selected[1].name]);
        assert_eq!(prepared.projects.len(), 1);
        assert_eq!(prepared.projects[0].0.name, selected[1].name);

        // Without a checkout the project is a failure and not a clean result.
        let (project, error) = &prepared.undownloaded[0];
        let absent = checkout.path().join("absent");
        let report = unmeasured_report(project, &absent, None, None, error);
        assert_eq!(exit_status(std::slice::from_ref(&report.artifact)), 2);
        assert!(
            report
                .artifact
                .panic
                .is_some_and(|why| why.contains("unreachable host"))
        );
    }

    /// REQ-7033: the time of a download and of a sync are apart from the
    /// check's, also for a project that then wasn't checked.
    #[test]
    fn a_projects_artifact_has_the_time_of_its_download_and_its_sync() {
        let project = projects::all()
            .find(|p| matches!(p.model, projects::Model::Sync))
            .unwrap();
        // A checkout with no build file, which no sync can model.
        let checkout = tempfile::tempdir().unwrap();
        let slow = std::time::Duration::from_millis(20);
        let prepared = prepare(&[project], false, |_| {
            std::thread::sleep(slow);
            Ok(checkout.path().to_path_buf())
        });
        let mut run = artifact::tests::run("a", &[(project.name, 0), ("another", 0)]);
        record_preparation(&mut run.projects, &prepared.times);
        let [measured, other] = &run.projects[..] else {
            panic!("two projects");
        };
        assert!(measured.download_secs >= slow.as_secs_f64());
        assert!(measured.sync_secs > 0.0);
        assert!(other.download_secs == 0.0 && other.sync_secs == 0.0);
    }

    /// An argument that isn't UTF-8, such as a `--vlie` path, reaches the
    /// detached child as it was given.
    #[cfg(unix)]
    #[test]
    fn a_detached_child_keeps_an_argument_that_is_not_utf8() {
        use std::os::unix::ffi::OsStringExt as _;
        let path = OsString::from_vec(vec![b'/', 0xff]);
        assert_eq!(
            detached_args([path.clone(), "--detach".into()]),
            [path, "--detached-child".into()]
        );
    }

    #[test]
    fn detached_child_arguments_replace_detach() {
        let args = ["check-corpus", "--detach", "--project", "guava"].map(OsString::from);
        assert_eq!(
            detached_args(args),
            ["check-corpus", "--project", "guava", "--detached-child"]
        );
    }

    #[test]
    fn reports_are_order_independent_and_delta_leads() {
        let projects: Vec<_> = projects::all().take(3).collect();
        let names: Vec<_> = projects.iter().map(|p| (p.name, 1)).collect();
        let mut previous = artifact::tests::run("old", &names);
        previous.projects[2].added = 1;
        previous.projects[2]
            .added_entries
            .push(baseline::BaselineEntry {
                file: "A.java".into(),
                line: 1,
                code: "J06004".into(),
            });
        previous.projects[2].fixed = 1;
        previous.projects[2]
            .fixed_entries
            .push(baseline::BaselineEntry {
                file: "B.java".into(),
                line: 2,
                code: "J06004".into(),
            });
        let environment = environment::tests::env("test", "jdk");
        let reports = || {
            projects
                .iter()
                .zip(previous.projects.iter())
                .enumerate()
                .map(|(i, (p, a))| ProjectReport {
                    stdout: format!("details {}\n", p.name),
                    stderr: String::new(),
                    crashed: i == 1,
                    regressed: i == 2,
                    artifact: a.clone(),
                })
                .zip(projects.iter().copied())
                .map(|(report, p)| (p, report))
                .collect::<Vec<_>>()
        };
        let context = ReportContext {
            previous: Some(&previous),
            environment: Some(&environment),
            commit: "new",
            detail: Detail::Changes,
        };
        let RenderedRun {
            stdout: out,
            status,
            artifacts,
            ..
        } = render_reports(reports(), &context);
        let mut reversed = reports();
        reversed.reverse();
        let RenderedRun {
            stdout: other,
            status: other_status,
            artifacts: other_artifacts,
            ..
        } = render_reports(reversed, &context);
        assert_eq!(out, other);
        assert_eq!(status, 2);
        assert_eq!(status, other_status);
        assert_eq!(
            serde_json::to_value(&artifacts).unwrap(),
            serde_json::to_value(&other_artifacts).unwrap()
        );
        assert_eq!(exit_status(&artifacts[2..]), 1);
        assert_eq!(exit_status(&artifacts[..1]), 0);
        assert!(out.starts_with("Since each project's previous run:"));
        assert!(out.find("REGRESSION").unwrap() < out.find("CRASH").unwrap());
        assert_eq!(out.matches(projects[0].name).count(), 1);
        assert!(out.contains("J06004 A.java:1") && out.contains("J06004 B.java:2"));
        assert!(
            out.find(&format!("details {}", projects[1].name)).unwrap()
                < out.find(&format!("details {}", projects[2].name)).unwrap()
        );
        assert!(
            out.contains("Implemented:")
                && out.contains("Observed:")
                && out.contains("Never observed:")
        );
    }
}
