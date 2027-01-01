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

use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use clap::Args;

use super::probe::{self, Selected};
use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Stats, Unit};

#[derive(Args)]
pub(crate) struct CheckArgs {
    /// Measure one corpus project, by name, instead of the probe set.
    #[arg(long)]
    project: Option<String>,
    /// Runs per project; the minimum is reported.
    #[arg(long, default_value_t = 5)]
    runs: usize,
    /// Clear the stub cache before every run, measuring cold start. Cold and
    /// warm are different measurements and are never quoted interchangeably.
    #[arg(long)]
    cold: bool,
    /// Analysis workers, passed to `vlie check --jobs`; the default lets
    /// `vlie` choose. At 1, each run also records time per phase.
    #[arg(long)]
    jobs: Option<usize>,
    /// The name the results are saved under in `target/bench/`, after the
    /// revision.
    #[arg(long)]
    label: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CacheMode {
    Cold,
    Warm,
}

pub(crate) fn run(args: &CheckArgs) -> Result<()> {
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
        eprintln!("benchmarking {} ({} runs)...", project.name, args.runs);
        let mut measured = measure(&binary, project, args, phases, cache)?;
        if args.cold {
            eprintln!("benchmarking {} warm comparison...", project.name);
            let warm = measure(&binary, project, args, phases, CacheMode::Warm)?;
            validate_cold(&mut measured, &warm)?;
        }
        projects.push(measured);
    }

    let label = args.label.clone().unwrap_or_else(|| {
        format!(
            "check-{}-j{}",
            conditions.cache,
            args.jobs
                .map_or_else(|| "auto".to_string(), |n| n.to_string())
        )
    });
    let record = Record {
        kind: "check".to_string(),
        label,
        gated: false,
        conditions,
        projects,
    };
    report(&record, &selected);
    let path = record.save(&root)?;
    println!();
    println!("saved {}", path.display());
    Ok(())
}

/// A cold minimum must exceed the entire warm range (REQ-8960).
fn cold_is_valid(cold: Stats, warm: Stats) -> bool {
    cold.min > warm.max
}

fn validate_cold(cold: &mut ProjectRecord, warm: &ProjectRecord) -> Result<()> {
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
struct Sample {
    total: f64,
    file_analysis: f64,
    stub_decode: f64,
    files: f64,
    lines: f64,
    jars: f64,
    /// Whether the run waited for the classpath prefetch before analysis.
    prefetch_joined: bool,
    peak_rss: Option<f64>,
    memos: Option<f64>,
    /// One per `phase` line of the report.
    phases: Vec<PhaseSample>,
}

/// One phase's self time and counted work in one run.
struct PhaseSample {
    name: String,
    secs: f64,
    counts: Vec<(String, f64)>,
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
        let mut command = vlie_real_project_corpus::rusage::command_reporting_peak_rss(binary);
        command
            .args(["check", "--all", "--project"])
            .arg(&project.dir)
            .env("VLIE_MEMORY", "1");
        if let Some(jobs) = args.jobs {
            command.arg("--jobs").arg(jobs.to_string());
        }
        if phases {
            command.env("VLIE_PHASES", "1");
        }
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
    Ok(ProjectRecord {
        language: project.language,
        invalid_reason: None,
        name: project.name.clone(),
        figures,
    })
}

/// Pull one run's figures out of `vlie check`'s report on stderr.
///
/// # Errors
///
/// Returns `Err` when a line of the report is missing or malformed, and when
/// the run analyzed no file, whose time measures nothing.
fn parse(stderr: &str) -> Result<Sample> {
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

fn report(record: &Record, selected: &[Selected]) {
    println!();
    println!("`vlie check` on the probe set — minimum of runs");
    println!("{}", record.conditions.describe());
    println!();
    println!(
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
        if let Some(reason) = &p.invalid_reason {
            eprintln!("WARNING: {}: invalid cold measurement: {reason}", p.name);
            continue;
        }
        let analysis = p.figure("file_analysis").and_then(Figure::stats);
        let spread = analysis.map_or(0.0, |s| s.spread());
        let lines = min(p, "lines").unwrap_or(0.0);
        let best = analysis.map_or(0.0, |s| s.min);
        println!(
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
        if spread > 0.05 {
            noisy.push((p.name.as_str(), spread));
        }
    }

    println!();
    for project in selected {
        println!("  {:<18} {}", project.name, project.question);
    }

    if !noisy.is_empty() {
        println!();
        println!(
            "warning: {} project(s) varied more than 5% across runs — a difference \
             smaller than a project's spread is noise:",
            noisy.len()
        );
        for (name, spread) in noisy {
            println!("  {name:<18} {:.1}%", 100.0 * spread);
        }
    }

    report_phases(record);

    println!();
    println!(
        "Projects marked `falsification` are expected NOT to move. A change that \
         improves every project is evidence the measurement is wrong."
    );
}

/// Time per phase, minimum of runs, for a `--jobs 1` record.
fn report_phases(record: &Record) {
    let rows = phase_rows(&record.projects);
    if rows.is_empty() {
        return;
    }
    println!();
    println!("Self time per phase, minimum of runs (spread):");
    for row in rows {
        println!("{row}");
    }
}

fn phase_rows(projects: &[ProjectRecord]) -> Vec<String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cold_comparison_rejects_inversion_and_warm_spread() {
        let warm = Stats { min: 2.0, max: 3.0 };
        for (minimum, valid) in [
            (1.0, false),
            (2.0, false),
            (2.5, false),
            (3.0, false),
            (3.1, true),
        ] {
            assert_eq!(
                cold_is_valid(
                    Stats {
                        min: minimum,
                        max: minimum
                    },
                    warm
                ),
                valid,
                "cold minimum {minimum}"
            );
            let project = |samples| ProjectRecord {
                language: None,
                name: "probe".to_string(),
                invalid_reason: None,
                figures: vec![Figure::new("total", Unit::Seconds, samples)],
            };
            let mut cold = project(vec![minimum]);
            validate_cold(&mut cold, &project(vec![warm.min, warm.max])).unwrap();
            assert_eq!(
                cold.invalid_reason.is_none(),
                valid,
                "cold minimum {minimum}"
            );
            assert_eq!(!cold.figures.is_empty(), valid, "cold minimum {minimum}");
        }
    }

    #[test]
    fn phase_report_omits_invalid_projects_and_projects_without_phase_data() {
        let project = |name: &str, figures| ProjectRecord {
            language: None,
            name: name.to_string(),
            invalid_reason: None,
            figures,
        };
        let mut invalid = project("invalid", Vec::new());
        invalid.invalid_reason = Some("cold condition failed".to_string());
        let valid = project(
            "valid",
            vec![Figure::new("phase:parse", Unit::Seconds, vec![1.0])],
        );
        let without_phases = project(
            "no phases",
            vec![Figure::new("total", Unit::Seconds, vec![2.0])],
        );
        assert_eq!(
            phase_rows(&[invalid, valid, without_phases]),
            vec!["  valid              parse 1.000s (0.0%)"]
        );
    }

    #[test]
    fn parse_reads_a_joined_prefetch() {
        let stderr = "\
Analyzed 3 file(s), 120 line(s), 0.1 MiB source; 4 classpath jar(s), 9.0 MiB.
Cold run 1.500s = workspace 0.100s + classpath 0.200s + shared warmup 0.050s + prefetch 0.010s + analysis 1.140s, prefetch joined before analysis. No build-system invocation.
  analysis 1.140s = stub decode 0.140s (12%) + file analysis 1.000s (120 lines/s analyzed).
";
        // Above one worker there is no phase record.
        assert!(parse(stderr).unwrap().prefetch_joined);
        let recorded = format!("{stderr}  prefetch joined=true\n");
        assert!(parse(&recorded).unwrap().prefetch_joined);
        for (case, report) in [
            (
                "the Cold run line does not state the join",
                recorded.replace(", prefetch joined before analysis", ""),
            ),
            (
                "the two records disagree",
                recorded.replace("joined=true", "joined=false"),
            ),
            (
                "the record is malformed",
                recorded.replace("joined=true", "joined=yes"),
            ),
            (
                "the size of the source isn't stated",
                stderr.replace("Analyzed 3 file(s)", "Read 3 file(s)"),
            ),
            (
                "no file was analyzed",
                stderr.replace("Analyzed 3 file(s)", "Analyzed 0 file(s)"),
            ),
        ] {
            assert!(parse(&report).is_err(), "{case}");
        }
    }

    #[test]
    fn parse_reads_the_check_report() {
        let stderr = "\
Analyzed 3 file(s), 120 line(s), 0.1 MiB source; 4 classpath jar(s), 9.0 MiB.
Cold run 1.500s = workspace 0.100s + classpath 0.200s + shared warmup 0.050s + prefetch 0.010s + analysis 1.140s, prefetch left in the background. No build-system invocation.
  analysis 1.140s = stub decode 0.140s (12%) + file analysis 1.000s (120 lines/s analyzed).
Phase totals (self time; counted work):
  phase lexing 0.010000s files_lexed=3 tokens_lexed=900
  phase parsing 0.020000s full_parses=3
  prefetch joined=false
Memos: 4096 bytes in 12 memo(s), inline size and metadata only.
";
        let sample = parse(stderr).unwrap();
        assert_eq!(sample.files, 3.0);
        assert_eq!(sample.lines, 120.0);
        assert_eq!(sample.jars, 4.0);
        assert!(!sample.prefetch_joined);
        assert_eq!(sample.total, 1.5);
        assert_eq!(sample.file_analysis, 1.0);
        assert_eq!(sample.stub_decode, 0.14);
        assert_eq!(sample.memos, Some(4096.0));
        assert_eq!(sample.phases.len(), 2);
        assert_eq!(sample.phases[0].name, "lexing");
        assert_eq!(
            sample.phases[0].counts[1],
            ("tokens_lexed".to_string(), 900.0)
        );
    }

    #[test]
    fn run_rejects_zero_runs() {
        let args = CheckArgs {
            project: None,
            runs: 0,
            cold: false,
            jobs: None,
            label: None,
        };
        assert!(run(&args).unwrap_err().to_string().contains("--runs"));
    }
}
