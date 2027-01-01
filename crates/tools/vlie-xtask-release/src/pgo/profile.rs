// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask pgo train` and `merge`: the profile that the compiler reads.

use std::ffi::OsString;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};
use clap::Args;

use super::require_executable;
use crate::release::pgo_train::{self, FilterArgs, RunArgs, SCENARIOS};
use crate::release::{canonical_path, capture, run_command};

#[derive(Args)]
pub(crate) struct TrainArgs {
    /// The instrumented engine.
    binary: PathBuf,
    /// The folder for the raw profiles. What it holds is deleted.
    profiles: PathBuf,
    #[command(flatten)]
    filter: FilterArgs,
}

#[derive(Args)]
pub(crate) struct MergeArgs {
    /// The folder with the raw profiles.
    profiles: PathBuf,
    /// The merged profile.
    out: PathBuf,
}

pub(super) fn train(args: &TrainArgs) -> Result<()> {
    require_executable(&args.binary)?;
    if args.profiles.exists() {
        fs::remove_dir_all(&args.profiles)?;
    }
    fs::create_dir_all(&args.profiles)?;
    // The engine reads the path from another folder.
    let profiles = canonical_path(&args.profiles)?;
    pgo_train::train(&RunArgs {
        binary: args.binary.clone(),
        profiles: Some(profiles.clone()),
        parallel: true,
        filter: args.filter.clone(),
        ..RunArgs::default()
    })?;
    for scenario in SCENARIOS {
        ensure!(
            !raw_profiles(&profiles.join(scenario))?.is_empty(),
            "the {scenario} training wrote no profile into {}",
            profiles.display()
        );
    }
    Ok(())
}

/// Merges the raw profiles so that each scenario counts the same. A check of
/// whole projects runs many times more code than a session of an editor or an
/// agent, and an unweighted merge would optimize for the check alone.
pub(super) fn merge(args: &MergeArgs) -> Result<()> {
    let tool = profdata_tool()?;
    if let Some(parent) = args.out.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut counts = Vec::new();
    for scenario in SCENARIOS {
        let directory = args.profiles.join(scenario);
        let raw = raw_profiles(&directory)?;
        ensure!(
            !raw.is_empty(),
            "no .profraw files in {}",
            directory.display()
        );
        let merged = args.profiles.join(format!("{scenario}.profdata"));
        let mut command = Command::new(&tool);
        command.arg("merge").arg(output_argument(&merged)).args(raw);
        run_command("llvm-profdata merge", &mut command)?;
        let mut show = Command::new(&tool);
        show.args(["show", "--detailed-summary"]).arg(&merged);
        let count = total_count(&capture(&mut show)?).unwrap_or(0);
        ensure!(count > 0, "the {scenario} profile counted nothing");
        counts.push(count);
    }
    let mut command = Command::new(&tool);
    command.arg("merge").arg(output_argument(&args.out));
    for ((scenario, count), weight) in SCENARIOS.iter().zip(&counts).zip(weights(&counts)) {
        let _ = writeln!(
            std::io::stdout(),
            "{scenario}: {count} counts, weight {weight}"
        );
        let mut input = OsString::from(format!("--weighted-input={weight},"));
        input.push(args.profiles.join(format!("{scenario}.profdata")));
        command.arg(input);
    }
    run_command("llvm-profdata merge", &mut command)?;
    ensure!(
        fs::metadata(&args.out).is_ok_and(|found| found.len() > 0),
        "llvm-profdata wrote no profile to {}",
        args.out.display()
    );
    Ok(())
}

fn output_argument(path: &Path) -> OsString {
    let mut argument = OsString::from("--output=");
    argument.push(path);
    argument
}

fn raw_profiles(directory: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    if directory.is_dir() {
        for entry in fs::read_dir(directory)? {
            let path = entry?.path();
            if path
                .extension()
                .is_some_and(|extension| extension == "profraw")
            {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// How many times the code ran in a profile, over all its blocks.
fn total_count(summary: &str) -> Option<u64> {
    summary
        .lines()
        .find_map(|line| line.strip_prefix("Total count: "))?
        .trim()
        .parse()
        .ok()
}

/// What brings each count closest to the largest.
fn weights(counts: &[u64]) -> Vec<u64> {
    let largest = counts.iter().copied().max().unwrap_or(0);
    counts
        .iter()
        .map(|count| largest.saturating_add(count / 2) / count)
        .collect()
}

/// `$LLVM_PROFDATA`, or the tool of the Rust toolchain.
fn profdata_tool() -> Result<PathBuf> {
    if let Some(tool) = std::env::var_os("LLVM_PROFDATA").filter(|tool| !tool.is_empty()) {
        return Ok(tool.into());
    }
    let sysroot = capture(Command::new("rustc").args(["--print", "sysroot"]))?;
    let version = capture(Command::new("rustc").arg("-vV"))?;
    let host = version
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .context("rustc names no host")?;
    let tool = Path::new(&sysroot)
        .join("lib/rustlib")
        .join(host)
        .join("bin")
        .join(format!("llvm-profdata{}", std::env::consts::EXE_SUFFIX));
    ensure!(
        tool.is_file(),
        "llvm-profdata not found: run 'rustup component add llvm-tools'"
    );
    Ok(tool)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_scenario_gets_the_weight_that_makes_it_count_the_same() {
        assert_eq!(weights(&[9000, 300, 2000]), [1, 30, 5]);
        assert_eq!(weights(&[7, 7, 7]), [1, 1, 1]);
        assert_eq!(weights(&[1, u64::MAX]), [u64::MAX, 1]);
    }

    #[test]
    fn the_total_count_is_a_line_of_the_summary() {
        let summary = "Instrumentation level: IR\nTotal functions: 3\nTotal count: 42\n";
        assert_eq!(total_count(summary), Some(42));
        assert_eq!(total_count("Total functions: 3\n"), None);
    }
}
