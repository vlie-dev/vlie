// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask check-corpus` — runs the real `vlie` CLI binary's `check`
//! subcommand against a small, fixed set of downloaded real-world Java/Kotlin
//! projects and compares the result to a committed baseline.
//!
//! Unlike `crates/vlie-corpus/src/corpus/` (the lexer/parser conformance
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

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Context, Result, bail};
use clap::Args;
use serde::{Deserialize, Serialize};
use vlie_corpus::projects;

pub use report::{ReportArgs, run as run_report};

use check::{build_vlie_binary, check_one};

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
    #[arg(long)]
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

pub fn run(args: &CheckCorpusArgs) -> Result<u8> {
    let selected = select(args.project.as_deref(), args.language);
    if selected.is_empty() {
        bail!(
            "no corpus project named {:?} (known: {})",
            args.project,
            projects::all()
                .map(|p| p.name)
                .collect::<Vec<_>>()
                .join(", ")
        );
    }

    let root = workspace_root();
    if args.list {
        for project in &selected {
            println!("{}", download::cache_dir(&root, project).display());
        }
        return Ok(0);
    }

    if args.detach {
        detach()?;
        return Ok(0);
    }

    // Downloading and syncing mutate shared state (the cache directory, and
    // Maven's/Gradle's own caches) and are not safe to run concurrently. They
    // are also cheap once a project is present, so they stay sequential and only
    // the checks fan out.
    let mut prepared = Vec::with_capacity(selected.len());
    let mut unsynced = Vec::new();
    let mut sync_errors = std::collections::BTreeMap::new();
    for project in &selected {
        let dir = download::ensure_downloaded(&root, project)?;
        let modeled = match project.model {
            projects::Model::Sync | projects::Model::SyncExcluding(_) => {
                sync::ensure_synced(project, &dir, args.resync).map_err(|e| e.to_string())
            }
            projects::Model::OpenJdk { feature } => openjdk::ensure_model(&dir, feature)
                .map(|()| None)
                .map_err(|e| format!("{e:#}")),
        };
        match modeled {
            Ok(None) => {}
            // The last model stays in use, so the project isn't model-less.
            Ok(Some(stale)) => {
                sync_errors.insert(project.name, stale);
            }
            Err(error) => {
                unsynced.push(project.name);
                sync_errors.insert(project.name, error);
            }
        }
        prepared.push((*project, dir));
    }
    if args.prepare {
        if !unsynced.is_empty() {
            bail!(
                "{} project(s) have no model and would be checked without a classpath: {}; \
                 rerun with --resync after fixing the build the sync reported",
                unsynced.len(),
                unsynced.join(", ")
            );
        }
        println!(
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
        eprintln!("Clamping --jobs {requested} to {cores} available cores");
    }
    let total = prepared.len();
    let concurrent = jobs.min(total).max(1);
    let workers = engine_jobs(cores, concurrent);
    eprintln!("Checking {total} project(s), {concurrent} at a time, {workers} worker(s) each...");

    let done = AtomicUsize::new(0);
    let in_flight = AtomicUsize::new(0);
    let started = std::time::Instant::now();
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(concurrent)
        .thread_name(|i| format!("check-corpus-{i}"))
        .build()
        .context("building the harness thread pool")?;

    let reports: Vec<Result<ProjectReport>> = pool.install(|| {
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
                };
                let active = InFlight::start(&in_flight);
                let report = check_one(&binary, project, dir, &root, args, workers, &prepared);
                drop(active);
                // Progress on stderr, so a long run still says what it is doing
                // even though the reports themselves are held back for ordering.
                let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                eprintln!(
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
    let mut by_project: Vec<(&projects::Project, ProjectReport)> = Vec::new();
    for ((project, _), report) in prepared.iter().zip(reports) {
        by_project.push((project, report?));
    }
    let commit = artifact::current_commit(&root);
    let RenderedRun {
        stdout,
        stderr,
        status,
        artifacts,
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
    print!("{stdout}");
    eprint!("{stderr}");
    let run = artifact::RunArtifact {
        commit,
        started_unix: artifact::now_unix(),
        harness_jobs: jobs,
        duration_secs: started.elapsed().as_secs_f64(),
        observed_codes: artifact::observed_codes(&artifacts),
        projects: artifacts,
    };
    match run.write(&root, previous.as_ref()) {
        Ok(path) => println!("\nRun artifact: {}", path.display()),
        // A failed artifact write must not fail the gate: it is measurement,
        // not the verdict.
        Err(e) => eprintln!("could not write the run artifact: {e}"),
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
    reports.sort_by_key(|(project, _)| {
        projects::all()
            .position(|p| p.name == project.name)
            .unwrap_or(usize::MAX)
    });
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
        .args(detached_args(std::env::args().skip(1)))
        .stdout(handle)
        .stderr(errors)
        .spawn()
        .context("spawning the detached run")?;

    println!("check-corpus running detached as pid {}.", child.id());
    println!("  log:  {}", log.display());
    println!("  wait: tail -f {}", log.display());
    Ok(())
}

fn detached_args(args: impl IntoIterator<Item = String>) -> Vec<String> {
    args.into_iter()
        .filter(|arg| arg != "--detach")
        .chain(std::iter::once("--detached-child".to_owned()))
        .collect()
}

/// The workspace root, so cache and artifact paths do not depend on the cwd.
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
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
    let implemented: BTreeSet<_> = vlie_common::DiagnosticKind::ALL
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
        let implemented = vlie_common::DiagnosticKind::ALL[0].code();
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

    #[test]
    fn detached_child_arguments_replace_detach() {
        let args = ["check-corpus", "--detach", "--project", "guava"].map(str::to_owned);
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
