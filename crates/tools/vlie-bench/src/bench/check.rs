// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask bench check`: whole `vlie check` runs on the probe set.
//!
//! Reports the **minimum** of N runs, never the mean (REQ-7060): thermal
//! throttling and background load can only add time, so the fastest run is
//! the one least disturbed. The spread across runs is reported beside it,
//! with a warning above 5%, because a single run at this scale carries
//! several percent of noise (REQ-3908).
//!
//! Throughput is computed against **file analysis**, not the whole analysis
//! phase: decoding the classpath into stubs is demand-driven and lands inside
//! that phase, so including it makes a classpath-heavy project read as a slow
//! analyzer.
//!
//! Memory is split by holder (REQ-3914): the peak resident set from the
//! reporter in [`vlie_real_project_corpus::rusage`], the memory Salsa's memos hold once analysis
//! ends as `vlie check` reports it under `VLIE_MEMORY=1`, and the stub
//! cache's size on disk. At `--jobs 1` every run also records the phase
//! report of `VLIE_PHASES=1`, the only worker count where phase times compare
//! (REQ-3917).

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use clap::Args;

use super::probe::{self, Selected};
use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Stats, Unit};

#[derive(Args)]
pub struct CheckArgs {
    /// Measure one corpus project, by name, instead of the probe set.
    #[arg(long)]
    pub project: Option<String>,
    /// Runs per project; the minimum is reported.
    #[arg(long, default_value_t = 5)]
    pub runs: usize,
    /// Clear the stub cache before every run, measuring cold start. Cold and
    /// warm are different measurements and are never quoted interchangeably.
    #[arg(long)]
    pub cold: bool,
    /// Analysis workers, passed to `vlie check --jobs`; the default lets
    /// `vlie` choose. At 1, each run also records time per phase.
    #[arg(long)]
    pub jobs: Option<usize>,
    /// The name the results are saved under in `target/bench/`, after the
    /// revision.
    #[arg(long)]
    pub label: Option<String>,
    /// Record memory and work counters only.
    #[arg(long, conflicts_with = "cold")]
    pub checks_only: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CacheMode {
    Cold,
    Warm,
}

pub fn run(args: &CheckArgs) -> Result<()> {
    ensure!(args.runs > 0, "--runs must be at least 1");
    let root = probe::workspace_root()?;
    let (binary, profile) = probe::benchmark_binary(&root)?;
    let selected = probe::select(&root, args.project.as_deref())?;
    let conditions = Conditions::current(profile, args.jobs, args.cold);
    let phases = args.jobs == Some(1);
    let cache = if args.cold {
        CacheMode::Cold
    } else {
        CacheMode::Warm
    };

    let mut projects = Vec::new();
    for project in &selected {
        writeln!(
            std::io::stderr(),
            "benchmarking {} ({} runs)...",
            project.name,
            args.runs
        )
        .expect("failed printing to stderr");
        let mut measured = measure(&binary, project, args, phases, cache)?;
        if args.cold {
            writeln!(
                std::io::stderr(),
                "benchmarking {} warm comparison...",
                project.name
            )
            .expect("failed printing to stderr");
            let warm = measure(&binary, project, args, phases, CacheMode::Warm)?;
            validate_cold(&mut measured, &warm)?;
        }
        projects.push(measured);
    }

    let label = args
        .label
        .clone()
        .unwrap_or_else(|| default_label(&conditions.cache, args.jobs));
    let mut record = Record {
        kind: "check".to_string(),
        label,
        gated: false,
        conditions,
        projects,
    };
    if args.checks_only {
        record.retain_checks();
        record.write_checks(&mut std::io::stdout().lock());
    } else {
        for warning in invalid_warnings(&record) {
            writeln!(std::io::stderr(), "{warning}").expect("failed printing to stderr");
        }
        write!(std::io::stdout(), "{}", render_report(&record, &selected))
            .expect("failed printing to stdout");
    }
    let path = record.save(&root)?;
    writeln!(std::io::stdout()).expect("failed printing to stdout");
    writeln!(std::io::stdout(), "saved {}", path.display()).expect("failed printing to stdout");
    Ok(())
}

/// A cold minimum must exceed the entire warm range (REQ-8960).
pub fn cold_is_valid(cold: Stats, warm: Stats) -> bool {
    cold.min > warm.max
}

pub fn validate_cold(cold: &mut ProjectRecord, warm: &ProjectRecord) -> Result<()> {
    let cold_total = cold
        .figure("total")
        .and_then(Figure::stats)
        .context("missing cold total")?;
    let warm_total = warm
        .figure("total")
        .and_then(Figure::stats)
        .context("missing warm total")?;
    if !cold_is_valid(cold_total, warm_total) {
        cold.invalid_reason = Some("cold total did not exceed the warm run range".to_string());
        cold.figures.clear();
    }
    Ok(())
}

/// One run's figures, read from `vlie check`'s report.
#[derive(Default)]
pub struct Sample {
    pub total: f64,
    pub file_analysis: f64,
    pub stub_decode: f64,
    pub files: f64,
    pub lines: f64,
    pub jars: f64,
    /// Whether the run waited for the classpath prefetch before analysis.
    pub prefetch_joined: bool,
    pub peak_rss: Option<f64>,
    pub memos: Option<f64>,
    /// One per `phase` line of the report.
    pub phases: Vec<PhaseSample>,
}

/// One phase's self time and counted work in one run.
pub struct PhaseSample {
    pub name: String,
    pub secs: f64,
    pub counts: Vec<(String, f64)>,
}

fn measure(
    binary: &Path,
    project: &Selected,
    args: &CheckArgs,
    phases: bool,
    cache: CacheMode,
) -> Result<ProjectRecord> {
    let mut samples = Vec::new();
    let mut stub_cache = Vec::new();
    for _ in 0..args.runs {
        if cache == CacheMode::Cold {
            probe::clear_stub_cache()?;
        }
        // Under a peak-RSS reporter when this machine has one — see
        // [`vlie_real_project_corpus::rusage`] for why `getrusage(RUSAGE_CHILDREN)` cannot
        // work here, and why the reporter is optional.
        let mut command = vlie_real_project_corpus::rusage::command_reporting_peak_rss(binary)?;
        configure_check(&mut command, &project.dir, args.jobs, phases);
        let out = command.output().with_context(|| {
            format!("running {} on {}", binary.display(), project.dir.display())
        })?;
        // `vlie check` exits non-zero when it finds diagnostics, which every
        // corpus project does; only the report on stderr matters here.
        let stderr = String::from_utf8_lossy(&out.stderr);
        let sample = parse(&stderr).with_context(|| {
            format!(
                "could not parse the timing report for {}; stderr was:\n{stderr}",
                project.name
            )
        })?;
        samples.push(sample);
        stub_cache.push(probe::stub_cache_bytes()? as f64);
    }

    Ok(ProjectRecord {
        language: project.language,
        invalid_reason: None,
        name: project.name.clone(),
        figures: project_figures(&samples, stub_cache),
    })
}

/// The name a run is saved under when `--label` gives none: the cache mode and
/// the worker count, which two runs must share to be compared.
pub fn default_label(cache: &str, jobs: Option<usize>) -> String {
    format!(
        "check-{cache}-j{}",
        jobs.map_or_else(|| "auto".to_string(), |n| n.to_string())
    )
}

/// Add the arguments and settings of one measured `vlie check` run to
/// `command`.
pub fn configure_check(command: &mut Command, project: &Path, jobs: Option<usize>, phases: bool) {
    command
        .args(["check", "--all", "--project"])
        .arg(project)
        .env("VLIE_MEMORY", "1");
    if let Some(jobs) = jobs {
        command.arg("--jobs").arg(jobs.to_string());
    }
    if phases {
        command.env("VLIE_PHASES", "1");
    }
}

/// The figures of a project's runs: every run's timings and memory, and the
/// source size, counters and prefetch state of the last one. A figure no run
/// gave a value for is left out.
pub fn project_figures(samples: &[Sample], stub_cache: Vec<f64>) -> Vec<Figure> {
    let series =
        |f: &dyn Fn(&Sample) -> Option<f64>| -> Vec<f64> { samples.iter().filter_map(f).collect() };
    let mut figures = vec![
        Figure::new("total", Unit::Seconds, series(&|s| Some(s.total))),
        Figure::new(
            "file_analysis",
            Unit::Seconds,
            series(&|s| Some(s.file_analysis)),
        ),
        Figure::new(
            "stub_decode",
            Unit::Seconds,
            series(&|s| Some(s.stub_decode)),
        ),
        Figure::new("peak_rss", Unit::Bytes, series(&|s| s.peak_rss)),
        Figure::new("memos", Unit::Bytes, series(&|s| s.memos)),
        Figure::new("stub_cache", Unit::Bytes, stub_cache),
    ];
    if let Some(last) = samples.last() {
        figures.push(Figure::new("files", Unit::Count, vec![last.files]));
        figures.push(Figure::new("lines", Unit::Count, vec![last.lines]));
        figures.push(Figure::new("jars", Unit::Count, vec![last.jars]));
        figures.push(Figure::new(
            "prefetch_joined",
            Unit::Count,
            vec![f64::from(u8::from(last.prefetch_joined))],
        ));
        for phase in &last.phases {
            let times: Vec<f64> = samples
                .iter()
                .filter_map(|s| s.phases.iter().find(|p| p.name == phase.name))
                .map(|p| p.secs)
                .collect();
            figures.push(Figure::new(
                format!("phase:{}", phase.name),
                Unit::Seconds,
                times,
            ));
            for (counter, value) in &phase.counts {
                figures.push(Figure::new(
                    format!("count:{counter}"),
                    Unit::Count,
                    vec![*value],
                ));
            }
        }
    }
    figures.retain(|f| !f.samples.is_empty());
    figures
}

/// Pull one run's figures out of `vlie check`'s report on stderr.
///
/// # Errors
///
/// Returns `Err` when a line of the report is missing or malformed, and when
/// the run analyzed no file, whose time measures nothing.
pub fn parse(stderr: &str) -> Result<Sample> {
    let mut sample = Sample {
        peak_rss: probe::parse_peak_rss(stderr).map(|b| b as f64),
        ..Sample::default()
    };
    let (mut size, mut total, mut analysis, mut joined) = (None, None, None, None);
    // The `VLIE_PHASES=1` record, which only a `--jobs 1` run prints.
    let mut recorded = None;
    for line in stderr.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Analyzed ") {
            // "N file(s), M line(s), X MiB source; J classpath jar(s), Y MiB."
            let mut fields = rest.split(',');
            size = leading_number(fields.next())
                .zip(leading_number(fields.next()))
                .zip(leading_number(rest.split(';').nth(1)));
        }
        if trimmed.starts_with("analysis ") && trimmed.contains("stub decode") {
            sample.stub_decode = probe::after(trimmed, "stub decode ")
                .and_then(probe::parse_secs)
                .context("the stub decode time")?
                .as_secs_f64();
            analysis = probe::after(trimmed, "file analysis ")
                .and_then(probe::parse_secs)
                .map(|d| d.as_secs_f64());
        }
        if let Some(rest) = trimmed.strip_prefix("Cold run ") {
            total = probe::parse_secs(rest).map(|d| d.as_secs_f64());
            joined = if rest.contains("prefetch left in the background") {
                Some(false)
            } else if rest.contains("prefetch joined before analysis") {
                Some(true)
            } else {
                None
            };
        }
        if let Some(rest) = trimmed.strip_prefix("prefetch joined=") {
            recorded = Some(rest.parse::<bool>().context("the prefetch record")?);
        }
        if let Some(rest) = trimmed.strip_prefix("Memos: ") {
            sample.memos = leading_number(Some(rest));
        }
        if let Some(rest) = line.strip_prefix("  phase ") {
            let mut fields = rest.split_whitespace();
            let (Some(name), Some(secs)) = (fields.next(), fields.next()) else {
                continue;
            };
            let secs = probe::parse_secs(secs)
                .with_context(|| format!("the time of phase {name}"))?
                .as_secs_f64();
            let counts = fields
                .filter_map(|field| field.split_once('='))
                .filter_map(|(k, v)| v.parse::<f64>().ok().map(|v| (k.to_string(), v)))
                .collect();
            sample.phases.push(PhaseSample {
                name: name.to_string(),
                secs,
                counts,
            });
        }
    }
    ((sample.files, sample.lines), sample.jars) =
        size.context("no `Analyzed` line with the source and classpath size")?;
    ensure!(sample.files > 0.0, "`vlie check` analyzed no file");
    sample.total = total.context("no `Cold run` line with the total time")?;
    sample.prefetch_joined =
        joined.context("the `Cold run` line doesn't state whether the prefetch was joined")?;
    if recorded.is_some_and(|recorded| recorded != sample.prefetch_joined) {
        bail!("the `Cold run` line and the prefetch record disagree");
    }
    sample.file_analysis = analysis.context("no file analysis time")?;
    Ok(sample)
}

fn leading_number(field: Option<&str>) -> Option<f64> {
    field?.split_whitespace().next()?.parse().ok()
}

/// One line per valid project with its time per phase, for a `--jobs 1` record.
pub fn phase_rows(projects: &[ProjectRecord]) -> Vec<String> {
    let mut rows = Vec::new();
    for project in projects.iter().filter(|p| p.invalid_reason.is_none()) {
        let cells: Vec<String> = project
            .figures
            .iter()
            .filter_map(|f| {
                let phase = f.name.strip_prefix("phase:")?;
                let stats = f.stats()?;
                Some(format!(
                    "{phase} {:.3}s ({:.1}%)",
                    stats.min,
                    100.0 * stats.spread()
                ))
            })
            .collect();
        if !cells.is_empty() {
            rows.push(format!("  {:<18} {}", project.name, cells.join(", ")));
        }
    }
    rows
}

/// One warning per project whose cold measurement is invalid.
pub fn invalid_warnings(record: &Record) -> Vec<String> {
    record
        .projects
        .iter()
        .filter_map(|p| {
            let reason = p.invalid_reason.as_ref()?;
            Some(format!(
                "WARNING: {}: invalid cold measurement: {reason}",
                p.name
            ))
        })
        .collect()
}

/// The table of a run, its questions, its noisy projects and its phase times.
/// An invalid project has no row.
pub fn render_report(record: &Record, selected: &[Selected]) -> String {
    let mut out = String::new();
    let _ = writeln!(out);
    let _ = writeln!(out, "`vlie check` on the probe set — minimum of runs");
    let _ = writeln!(out, "{}", record.conditions.describe());
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "{:<18} {:>7} {:>9} {:>5} {:>9} {:>9} {:>7} {:>10} {:>8} {:>9} {:>9} {:>9}  probe",
        "project",
        "files",
        "lines",
        "jars",
        "analysis",
        "total",
        "spread",
        "lines/s",
        "decode",
        "peak RSS",
        "memos",
        "stubs"
    );
    let min = |p: &ProjectRecord, name: &str| p.figure(name).and_then(Figure::stats).map(|s| s.min);
    let mut noisy = Vec::new();
    for (p, project) in record.projects.iter().zip(selected) {
        if p.invalid_reason.is_some() {
            continue;
        }
        let analysis = p.figure("file_analysis").and_then(Figure::stats);
        let spread = analysis.map_or(0.0, |s| s.spread());
        let lines = min(p, "lines").unwrap_or(0.0);
        let best = analysis.map_or(0.0, |s| s.min);
        let _ = writeln!(
            out,
            "{:<18} {:>7} {:>9} {:>5} {:>8.3}s {:>8.3}s {:>6.1}% {:>10.0} {:>7.3}s {:>9} {:>9} {:>9} {}",
            p.name,
            min(p, "files").unwrap_or(0.0),
            lines,
            min(p, "jars").unwrap_or(0.0),
            best,
            min(p, "total").unwrap_or(0.0),
            100.0 * spread,
            if best > 0.0 { lines / best } else { 0.0 },
            min(p, "stub_decode").unwrap_or(0.0),
            probe::format_mb(min(p, "peak_rss")),
            probe::format_mb(min(p, "memos")),
            probe::format_mb(min(p, "stub_cache")),
            if project.expect_movement {
                ""
            } else {
                "falsification"
            }
        );
        // Compare the bounds directly so an exact 5% increase is not
        // rounded above the threshold by subtracting and dividing.
        if analysis.is_some_and(|s| s.min > 0.0 && s.max > s.min * 1.05) {
            noisy.push((p.name.as_str(), spread));
        }
    }

    let _ = writeln!(out);
    for project in selected {
        let _ = writeln!(out, "  {:<18} {}", project.name, project.question);
    }

    if !noisy.is_empty() {
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "warning: {} project(s) varied more than 5% across runs — a difference \
             smaller than a project's spread is noise:",
            noisy.len()
        );
        for (name, spread) in noisy {
            let _ = writeln!(out, "  {name:<18} {:.1}%", 100.0 * spread);
        }
    }

    let rows = phase_rows(&record.projects);
    if !rows.is_empty() {
        let _ = writeln!(out);
        let _ = writeln!(out, "Self time per phase, minimum of runs (spread):");
        for row in rows {
            let _ = writeln!(out, "{row}");
        }
    }

    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "Projects marked `falsification` are expected NOT to move. A change that \
         improves every project is evidence the measurement is wrong."
    );
    out
}
