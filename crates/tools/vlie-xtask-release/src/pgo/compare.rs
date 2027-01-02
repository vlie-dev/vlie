// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask pgo compare`: what the optimization passes gain.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde::Serialize;

use super::require_executable;
use crate::release::passes::Passes;
use crate::release::pgo_train::{self, FilterArgs, RunArgs};
use vlie_xtask_core::actions;
use vlie_xtask_core::filesystem::{OsFiles, effects::FileSystem};

#[derive(Args)]
pub(crate) struct CompareArgs {
    /// An engine built without the passes.
    baseline: PathBuf,
    /// The engine built with those that are turned on.
    optimized: PathBuf,
    /// How often each engine runs the workload.
    #[arg(default_value_t = 5, value_parser = clap::value_parser!(u32).range(1..))]
    runs: u32,
    /// The platform, for the heading and the JSON file.
    #[arg(long, env = "PLATFORM")]
    platform: String,
    /// A file for the figures as JSON.
    #[arg(long)]
    json: Option<PathBuf>,
    /// The passes of the optimized engine.
    #[command(flatten)]
    passes: Passes,
}

/// The wall times of the workload, in milliseconds.
#[derive(Debug, PartialEq, Serialize)]
pub struct Comparison {
    schema_version: u32,
    platform: String,
    /// The names of the passes that the optimized engine has.
    passes: Vec<&'static str>,
    runs: usize,
    /// The shortest run of each engine.
    pub baseline_ms: u64,
    pub optimized_ms: u64,
    /// The shortest optimized run divided by the shortest baseline run.
    ratio: f64,
    /// Every run, in order.
    baseline_runs_ms: Vec<u64>,
    optimized_runs_ms: Vec<u64>,
}

/// Times both engines on the workload. The runs alternate, so a drift of a
/// shared runner reaches both.
pub(super) fn run(args: &CompareArgs) -> Result<()> {
    let comparison = measure(
        &mut OsFiles,
        &MeasurePlan {
            baseline: &args.baseline,
            optimized: &args.optimized,
            runs: args.runs,
            platform: &args.platform,
            passes: args.passes,
            json: args.json.as_deref(),
        },
        time,
    )?;
    let table = markdown(&comparison, args.passes);
    let _ = writeln!(std::io::stdout(), "{table}");
    if std::env::var_os("GITHUB_STEP_SUMMARY").is_some() {
        actions::summary(&table)?;
    }
    Ok(())
}

/// The two engines, enabled passes, run count and optional report destination.
pub struct MeasurePlan<'a> {
    /// Baseline engine without optimization passes.
    pub baseline: &'a Path,
    /// Engine with the selected passes.
    pub optimized: &'a Path,
    /// Number of alternating runs for each engine.
    pub runs: u32,
    /// Name of the platform being measured.
    pub platform: &'a str,
    /// Optimization passes enabled for the second engine.
    pub passes: Passes,
    /// Destination of the JSON comparison, if requested.
    pub json: Option<&'a Path>,
}

/// Measures alternating invocations and writes the comparison report.
///
/// # Errors
/// No pass or run is selected, either executable is absent, a run fails, or the report cannot be written.
pub fn measure(
    files: &mut dyn FileSystem,
    plan: &MeasurePlan<'_>,
    mut time: impl FnMut(&Path) -> Result<u64>,
) -> Result<Comparison> {
    ensure!(
        plan.passes.any(),
        "name the passes of the optimized engine: --pgo, --bolt"
    );
    ensure!(plan.runs > 0, "no run");
    require_executable(files, plan.baseline)?;
    require_executable(files, plan.optimized)?;
    let (mut baseline, mut optimized) = (Vec::new(), Vec::new());
    for _ in 0..plan.runs {
        baseline.push(time(plan.baseline)?);
        optimized.push(time(plan.optimized)?);
    }
    let comparison = compare(plan.platform.to_owned(), plan.passes, baseline, optimized)?;
    if let Some(path) = plan.json {
        let mut text = serde_json::to_string_pretty(&comparison)?;
        text.push('\n');
        files
            .write(path, text.as_bytes())
            .with_context(|| format!("writing {}", path.display()))?;
    }
    Ok(comparison)
}

fn time(binary: &Path) -> Result<u64> {
    let start = Instant::now();
    pgo_train::train(&RunArgs {
        binary: binary.to_owned(),
        filter: FilterArgs {
            bolt: true,
            ..FilterArgs::default()
        },
        ..RunArgs::default()
    })?;
    Ok(u64::try_from(start.elapsed().as_millis())?)
}

pub fn compare(
    platform: String,
    passes: Passes,
    baseline_runs_ms: Vec<u64>,
    optimized_runs_ms: Vec<u64>,
) -> Result<Comparison> {
    ensure!(
        baseline_runs_ms.len() == optimized_runs_ms.len(),
        "the engines ran a different number of times"
    );
    let best = |times: &[u64]| times.iter().copied().min().context("no run");
    let (baseline_ms, optimized_ms) = (best(&baseline_runs_ms)?, best(&optimized_runs_ms)?);
    ensure!(baseline_ms > 0, "the baseline took no time");
    let seconds = |ms: u64| std::time::Duration::from_millis(ms).as_secs_f64();
    Ok(Comparison {
        schema_version: 1,
        platform,
        passes: passes.names(),
        runs: baseline_runs_ms.len(),
        baseline_ms,
        optimized_ms,
        ratio: seconds(optimized_ms) / seconds(baseline_ms),
        baseline_runs_ms,
        optimized_runs_ms,
    })
}

pub fn markdown(comparison: &Comparison, passes: Passes) -> String {
    format!(
        "### {passes} against plain dist ({})\n\n\
         | binary | best of {} (ms) |\n| --- | --- |\n\
         | baseline `dist` | {} |\n| {passes} | {} |\n\n\
         Optimized / baseline wall time: {:.3}\n",
        comparison.platform,
        comparison.runs,
        comparison.baseline_ms,
        comparison.optimized_ms,
        comparison.ratio
    )
}
