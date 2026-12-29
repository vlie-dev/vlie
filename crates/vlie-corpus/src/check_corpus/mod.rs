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
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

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
    /// Re-run the build system even when `.vlie/project.json` already exists.
    ///
    /// A sync that half-succeeded is cached forever, because its only test is
    /// whether the file is present. Use this after changing sync itself, or when
    /// a project's unresolved-reference rate says its classpath is incomplete.
    #[arg(long)]
    pub resync: bool,
    /// Run detached and return immediately; the report lands in a log file.
    ///
    /// Even a two-minute synchronous gate is two minutes of not working.
    #[arg(long)]
    pub detach: bool,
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

/// One diagnostic from `vlie check --format json`, with only the fields the
/// comparison needs. `line` is 1-based.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct DiagnosticRecord {
    file: String,
    line: u32,
    code: String,
    severity: String,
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

pub fn run(args: &CheckCorpusArgs) -> Result<ExitCode> {
    let selected: Vec<_> = projects::all()
        .filter(|p| args.project.as_deref().is_none_or(|name| name == p.name))
        .filter(|p| args.language.is_none_or(|lang| lang == p.language))
        .collect();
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

    if args.list {
        for project in &selected {
            println!("{}", download::cache_dir(project).display());
        }
        return Ok(ExitCode::SUCCESS);
    }

    if args.detach {
        detach()?;
        return Ok(ExitCode::SUCCESS);
    }

    // Downloading and syncing mutate shared state (the cache directory, and
    // Maven's/Gradle's own caches) and are not safe to run concurrently. They
    // are also cheap once a project is present, so they stay sequential and only
    // the checks fan out.
    let mut prepared = Vec::with_capacity(selected.len());
    let mut unsynced = Vec::new();
    let mut sync_errors = std::collections::BTreeMap::new();
    for project in &selected {
        let dir = download::ensure_downloaded(project)?;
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
        return Ok(ExitCode::SUCCESS);
    }

    let binary = match &args.vlie {
        Some(path) if path.is_file() => path.clone(),
        Some(path) => bail!("--vlie names {}, which isn't a file", path.display()),
        None => build_vlie_binary(&args.profile)?,
    };

    let root = workspace_root();
    let previous = artifact::RunArtifact::previous(&root);
    // Durations, memory and counts from another environment are not estimates
    // or baselines for this one (`REQ-3761`); the merge below keeps them.
    let environment = std::env::current_dir()
        .ok()
        .and_then(|dir| environment::Environment::detect(&dir));
    let environment = environment.as_ref();
    let comparable = previous.as_ref().map(|p| p.comparable_with(environment));

    // Longest-processing-time-first. With one project dominating the tail, LPT
    // is the difference between a makespan of `max(project)` and one of
    // `max(project)` plus a chunk of everything else — the heavy projects have
    // to start first or the machine waits on them at the end. Durations come
    // from the previous run's artifact; without one, declaration order stands.
    if let Some(prev) = &comparable {
        let known = prev.by_name();
        prepared.sort_by(|(a, _), (b, _)| {
            let cost = |name: &str| {
                known
                    .get(name)
                    .map(|p| p.duration_secs)
                    .unwrap_or(f64::INFINITY)
            };
            cost(b.name)
                .total_cmp(&cost(a.name))
                // Unmeasured projects sort first (infinite cost) but must still
                // order deterministically among themselves.
                .then_with(|| a.name.cmp(b.name))
        });
    }

    let jobs = match args.jobs {
        Some(0) | None => memory_bounded_jobs(previous.as_ref()),
        Some(n) => n,
    };
    let total = prepared.len();
    let concurrent = jobs.min(total).max(1);
    let workers = engine_jobs(available_cores(), concurrent);
    eprintln!("Checking {total} project(s), {concurrent} at a time, {workers} worker(s) each...");

    let done = std::sync::atomic::AtomicUsize::new(0);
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
                let baseline = baseline::baseline_path(project.name);
                let prepared = check::Preparation {
                    sync_error,
                    environment,
                    baseline: &baseline,
                };
                let report = check_one(&binary, project, dir, &root, args, workers, &prepared);
                // Progress on stderr, so a long run still says what it is doing
                // even though the reports themselves are held back for ordering.
                let n = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                eprintln!(
                    "  [{n}/{total}] {} ({:.0}s elapsed)",
                    project.name,
                    started.elapsed().as_secs_f64()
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
    by_project.sort_by_key(|(project, _)| {
        projects::all()
            .position(|p| p.name == project.name)
            .unwrap_or(usize::MAX)
    });

    let mut crashed = false;
    let mut regressed = false;
    let mut artifacts = Vec::with_capacity(by_project.len());
    let commit = artifact::current_commit();
    for (project, report) in &mut by_project {
        report.artifact.commit = commit.clone();
        println!(
            "\n=== {} ({} {} at {}) ===",
            project.name,
            project.repo,
            project.branch,
            &project.commit[..12]
        );
        print!("{}", report.stdout);
        eprint!("{}", report.stderr);
        crashed |= report.crashed;
        regressed |= report.regressed;
        artifacts.push(report.artifact.clone());
    }

    let run = artifact::RunArtifact {
        commit,
        started_unix: artifact::now_unix(),
        harness_jobs: jobs,
        duration_secs: started.elapsed().as_secs_f64(),
        projects: artifacts,
    };
    report_coverage(&run);
    if let Some(prev) = &previous {
        report_delta(prev, &run, environment);
    }
    match run.write(&root, previous.as_ref()) {
        Ok(path) => println!("\nRun artifact: {}", path.display()),
        // A failed artifact write must not fail the gate: it is measurement,
        // not the verdict.
        Err(e) => eprintln!("could not write the run artifact: {e}"),
    }

    if crashed {
        return Ok(ExitCode::from(2));
    }
    if regressed {
        return Ok(ExitCode::from(1));
    }
    Ok(ExitCode::SUCCESS)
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

    let args: Vec<String> = std::env::args()
        .filter(|a| a != "--detach")
        .skip(1)
        .collect();
    let child = Command::new(std::env::current_exe()?)
        .args(&args)
        .stdout(handle)
        .stderr(errors)
        .spawn()
        .context("spawning the detached run")?;

    println!("check-corpus running detached as pid {}.", child.id());
    println!("  log:  {}", log.display());
    println!("  wait: tail -f {}", log.display());
    Ok(())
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
fn memory_bounded_jobs(previous: Option<&artifact::RunArtifact>) -> usize {
    let cores = available_cores();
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
    let budget = total_memory_bytes().map(|m| m / 2).unwrap_or(0);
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
fn report_coverage(run: &artifact::RunArtifact) {
    let observed: BTreeSet<&str> = run
        .projects
        .iter()
        .flat_map(|p| p.by_code.keys().map(String::as_str))
        .collect();
    let implemented = vlie_common::DiagnosticKind::ALL.len();
    println!(
        "\nCoverage: {} of {} implemented code(s) observed on the corpus ({} unexercised).",
        observed.len(),
        implemented,
        implemented.saturating_sub(observed.len())
    );
}

/// What changed since each project's previous run — the only question anyone
/// asks of a gate. A description of the present requires the reader to
/// remember the past.
///
/// `previous` holds every project's last measurement, whichever run took it,
/// so a run of one project compares with that project's own last run.
fn report_delta(
    previous: &artifact::RunArtifact,
    current: &artifact::RunArtifact,
    environment: Option<&environment::Environment>,
) {
    println!("\nSince each project's previous run:");
    let moved = delta_lines(previous, current, environment);
    if moved.is_empty() {
        println!("  no project changed its counted diagnostics.");
    } else {
        for line in moved {
            println!("{line}");
        }
    }
}

/// One line per project whose counted errors moved since its previous run,
/// or that has no previous run. A previous run from another or an unknown
/// environment is no basis for a delta, and says so instead of reporting one.
fn delta_lines(
    previous: &artifact::RunArtifact,
    current: &artifact::RunArtifact,
    environment: Option<&environment::Environment>,
) -> Vec<String> {
    let was = previous.by_name();
    let mut moved = Vec::new();
    for project in &current.projects {
        let Some(before) = was.get(project.name.as_str()) else {
            moved.push(format!("  {:<18} first run", project.name));
            continue;
        };
        if !environment::Environment::compare(before.environment.as_ref(), environment)
            .is_comparable()
        {
            moved.push(format!(
                "  {:<18} previous run (since {}) was in another or an unknown environment",
                project.name, before.commit
            ));
            continue;
        }
        if before.counted != project.counted {
            let delta = project.counted as i64 - before.counted as i64;
            moved.push(format!(
                "  {:<18} {:>7} -> {:<7} ({:+}) since {}",
                project.name, before.counted, project.counted, delta, before.commit
            ));
        }
    }
    moved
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

    /// A run of one project compares with that project's own last run, not
    /// with whichever project the last run happened to check.
    #[test]
    fn a_partial_run_compares_each_project_with_its_own_last_run() {
        let full = artifact::tests::run("aaa", &[("guava", 10), ("vavr", 3)]);
        let only_vavr = artifact::tests::run("bbb", &[("vavr", 4)]);
        let latest = only_vavr.merged_over(&full);
        let only_guava = artifact::tests::run("ccc", &[("guava", 10)]);
        assert!(
            delta_lines(&latest, &only_guava, test_environment().as_ref()).is_empty(),
            "guava didn't move since its own last run"
        );
        let again = artifact::tests::run("ddd", &[("vavr", 5), ("pmd", 1)]);
        assert_eq!(
            delta_lines(&latest, &again, test_environment().as_ref()),
            [
                "  vavr                     4 -> 5       (+1) since bbb",
                "  pmd                first run"
            ]
        );
    }

    fn test_environment() -> Option<environment::Environment> {
        environment::tests::env("test", "jdk").into()
    }

    /// REQ-3761: a previous run from another machine gives no delta.
    #[test]
    fn a_delta_is_withheld_across_environments() {
        let mut before = artifact::tests::run("aaa", &[("guava", 10), ("vavr", 3)]);
        before.projects[0].environment = Some(environment::tests::env("ci", "jdk"));
        before.projects[1].environment = None;
        let now = artifact::tests::run("bbb", &[("guava", 12), ("vavr", 5)]);
        let lines = delta_lines(&before, &now, test_environment().as_ref());
        assert_eq!(lines.len(), 2);
        assert!(
            lines
                .iter()
                .all(|l| l.contains("another or an unknown environment")),
            "{lines:?}"
        );
    }
}
