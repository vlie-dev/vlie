// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask pgo compare`: what the passes gain.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde::Serialize;

use super::require_executable;
use crate::actions;
use crate::release::pgo_train::{self, FilterArgs, RunArgs};

#[derive(Args)]
pub(crate) struct CompareArgs {
    /// An engine built without the passes.
    baseline: PathBuf,
    /// The engine built with them.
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
}

/// The wall times of the workload, in milliseconds.
#[derive(Debug, PartialEq, Serialize)]
struct Comparison {
    schema_version: u32,
    platform: String,
    runs: usize,
    /// The shortest run of each engine.
    baseline_ms: u64,
    optimized_ms: u64,
    /// The shortest optimized run divided by the shortest baseline run.
    ratio: f64,
    /// Every run, in order.
    baseline_runs_ms: Vec<u64>,
    optimized_runs_ms: Vec<u64>,
}

/// Times both engines on the workload. The runs alternate, so a drift of a
/// shared runner reaches both.
pub(super) fn run(args: &CompareArgs) -> Result<()> {
    require_executable(&args.baseline)?;
    require_executable(&args.optimized)?;
    let (mut baseline, mut optimized) = (Vec::new(), Vec::new());
    for _ in 0..args.runs {
        baseline.push(time(&args.baseline)?);
        optimized.push(time(&args.optimized)?);
    }
    let comparison = compare(args.platform.clone(), baseline, optimized)?;
    if let Some(path) = &args.json {
        let mut text = serde_json::to_string_pretty(&comparison)?;
        text.push('\n');
        fs::write(path, text).with_context(|| format!("writing {}", path.display()))?;
    }
    let table = markdown(&comparison);
    println!("{table}");
    if std::env::var_os("GITHUB_STEP_SUMMARY").is_some() {
        actions::summary(&table)?;
    }
    Ok(())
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

fn compare(
    platform: String,
    baseline_runs_ms: Vec<u64>,
    optimized_runs_ms: Vec<u64>,
) -> Result<Comparison> {
    let best = |times: &[u64]| times.iter().copied().min().context("no run");
    let (baseline_ms, optimized_ms) = (best(&baseline_runs_ms)?, best(&optimized_runs_ms)?);
    ensure!(baseline_ms > 0, "the baseline took no time");
    let seconds = |ms: u64| std::time::Duration::from_millis(ms).as_secs_f64();
    Ok(Comparison {
        schema_version: 1,
        platform,
        runs: baseline_runs_ms.len(),
        baseline_ms,
        optimized_ms,
        ratio: seconds(optimized_ms) / seconds(baseline_ms),
        baseline_runs_ms,
        optimized_runs_ms,
    })
}

fn markdown(comparison: &Comparison) -> String {
    format!(
        "### PGO and BOLT against plain dist ({})\n\n\
         | binary | best of {} (ms) |\n| --- | --- |\n\
         | baseline `dist` | {} |\n| PGO and BOLT | {} |\n\n\
         Optimized / baseline wall time: {:.3}\n",
        comparison.platform,
        comparison.runs,
        comparison.baseline_ms,
        comparison.optimized_ms,
        comparison.ratio
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_best_runs_are_compared() {
        let comparison = compare(
            "linux-x64-glibc".to_owned(),
            vec![1200, 1000],
            vec![900, 800],
        )
        .unwrap();
        assert_eq!(comparison.baseline_ms, 1000);
        assert_eq!(comparison.optimized_ms, 800);
        let json = serde_json::to_value(&comparison).unwrap();
        assert_eq!(json["ratio"], 0.8);
        assert_eq!(json["schema_version"], 1);
        // The report of the release reads these.
        assert_eq!(json["platform"], "linux-x64-glibc");
        assert_eq!(json["runs"], 2);
        assert_eq!(json["baseline_ms"], 1000);
        assert_eq!(json["optimized_ms"], 800);
        assert_eq!(json["optimized_runs_ms"], serde_json::json!([900, 800]));
        let text = markdown(&comparison);
        assert!(text.starts_with("### PGO and BOLT against plain dist (linux-x64-glibc)\n"));
        assert!(text.contains("| binary | best of 2 (ms) |\n| --- | --- |\n"));
        assert!(text.contains("| baseline `dist` | 1000 |\n| PGO and BOLT | 800 |\n"));
        assert!(text.ends_with("Optimized / baseline wall time: 0.800\n"));
        assert!(compare(String::new(), Vec::new(), Vec::new()).is_err());
        assert!(compare(String::new(), vec![0], vec![1]).is_err());
    }
}
