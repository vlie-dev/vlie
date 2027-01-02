// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask pgo train` and `merge`: the profile that the compiler reads.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};
use clap::Args;

use super::require_executable;
use crate::release::commands::{self, Commands, SystemCommands};
use crate::release::pgo_train::{self, FilterArgs, RunArgs, SCENARIOS};
use crate::release::{canonical_path_with, capture, run_command};
use vlie_xtask_core::filesystem::{
    OsFiles,
    effects::{EntryKind, FileSystem},
};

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
    train_profiles(
        &mut OsFiles,
        &args.binary,
        &args.profiles,
        &args.filter,
        |_, args| pgo_train::train(args),
    )
}

/// Clears the raw-profile directory, trains the engine and checks every scenario.
///
/// # Errors
/// The engine, profile directory, training operation or a scenario's raw profiles are invalid.
pub fn train_profiles(
    files: &mut dyn FileSystem,
    binary: &Path,
    profiles: &Path,
    filter: &FilterArgs,
    train: impl FnOnce(&mut dyn FileSystem, &RunArgs) -> Result<()>,
) -> Result<()> {
    require_executable(files, binary)?;
    pgo_train::selected(filter)?;
    match files.entry_kind(profiles) {
        Ok(EntryKind::Directory) => files.remove_tree(profiles)?,
        Ok(_) => anyhow::bail!("{} is not a profile directory", profiles.display()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    files.create_dir_all(profiles)?;
    let profiles = canonical_path_with(files, profiles)?;
    train(
        files,
        &RunArgs {
            binary: binary.to_owned(),
            profiles: Some(profiles.clone()),
            parallel: true,
            filter: filter.clone(),
            ..RunArgs::default()
        },
    )?;
    for scenario in SCENARIOS {
        ensure!(
            raw_profiles(profile_entries(files, &profiles.join(scenario))?)
                .iter()
                .any(|path| files.file_len(path).is_some_and(|len| len > 0)),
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
    let tool = profdata_tool(
        &OsFiles,
        &mut SystemCommands,
        std::env::var_os("LLVM_PROFDATA").as_deref(),
    )?;
    if let Some(parent) = args
        .out
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    merge_profiles(
        &MergePlan {
            tool: &tool,
            profiles: &args.profiles,
            output: &args.out,
        },
        &mut SystemProfiles,
    )
}

/// File and command operations of LLVM profile merging.
pub trait Profiles {
    /// Lists files in a directory, or an empty list for an absent directory.
    ///
    /// # Errors
    ///
    /// The directory listing fails.
    fn entries(&mut self, directory: &Path) -> Result<Vec<PathBuf>>;

    /// Executes one merge command.
    ///
    /// # Errors
    ///
    /// The command cannot run or fails.
    fn merge(&mut self, command: &mut Command) -> Result<()>;

    /// Captures the summary of a merged scenario.
    ///
    /// # Errors
    ///
    /// The command cannot run or fails.
    fn summary(&mut self, command: &mut Command) -> Result<String>;

    /// Whether a nonempty profile was written.
    fn nonempty(&mut self, path: &Path) -> bool;
}

struct SystemProfiles;

impl Profiles for SystemProfiles {
    fn entries(&mut self, directory: &Path) -> Result<Vec<PathBuf>> {
        profile_entries(&OsFiles, directory)
    }

    fn merge(&mut self, command: &mut Command) -> Result<()> {
        run_command("llvm-profdata merge", command)
    }

    fn summary(&mut self, command: &mut Command) -> Result<String> {
        capture(command)
    }

    fn nonempty(&mut self, path: &Path) -> bool {
        fs::metadata(path).is_ok_and(|found| found.is_file() && found.len() > 0)
    }
}

/// Paths needed to merge raw LLVM profiles with weighted scenario totals.
pub struct MergePlan<'a> {
    /// Executable for merge and summary commands.
    pub tool: &'a Path,
    /// Directory containing the per-scenario raw profiles.
    pub profiles: &'a Path,
    /// Location of the final merged profile.
    pub output: &'a Path,
}

/// Merges every scenario first, obtains its total, and then merges them
/// with weights that put every scenario close to the largest one.
///
/// # Errors
///
/// A scenario has no raw profile or count, an operation fails, or the final
/// merged profile is absent or empty.
pub fn merge_profiles(plan: &MergePlan<'_>, io: &mut impl Profiles) -> Result<()> {
    let MergePlan {
        tool,
        profiles,
        output,
    } = *plan;
    let mut counts = Vec::new();
    for scenario in SCENARIOS {
        let directory = profiles.join(scenario);
        let raw = raw_profiles(io.entries(&directory)?);
        ensure!(
            !raw.is_empty(),
            "no .profraw files in {}",
            directory.display()
        );
        let merged = profiles.join(format!("{scenario}.profdata"));
        let mut command = Command::new(tool);
        command.arg("merge").arg(output_argument(&merged)).args(raw);
        io.merge(&mut command)?;
        let mut show = Command::new(tool);
        show.args(["show", "--detailed-summary"]).arg(&merged);
        let count = total_count(&io.summary(&mut show)?).unwrap_or(0);
        ensure!(count > 0, "the {scenario} profile counted nothing");
        counts.push(count);
    }
    let mut command = Command::new(tool);
    command.arg("merge").arg(output_argument(output));
    for ((scenario, count), weight) in SCENARIOS.iter().zip(&counts).zip(weights(&counts)?) {
        let _ = writeln!(
            std::io::stdout(),
            "{scenario}: {count} counts, weight {weight}"
        );
        let mut input = OsString::from(format!("--weighted-input={weight},"));
        input.push(profiles.join(format!("{scenario}.profdata")));
        command.arg(input);
    }
    io.merge(&mut command)?;
    ensure!(
        io.nonempty(output),
        "llvm-profdata wrote no profile to {}",
        output.display()
    );
    Ok(())
}

fn output_argument(path: &Path) -> OsString {
    let mut argument = OsString::from("--output=");
    argument.push(path);
    argument
}

fn profile_entries(files: &dyn FileSystem, directory: &Path) -> Result<Vec<PathBuf>> {
    match files.entry_kind(directory) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
        Ok(EntryKind::Directory) => {}
        Ok(_) => anyhow::bail!("{} is not a profile directory", directory.display()),
    }
    let mut found = Vec::new();
    for path in files.children(directory)? {
        if files.entry_kind(&path)? == EntryKind::File {
            found.push(path);
        }
    }
    Ok(found)
}

fn raw_profiles(mut entries: Vec<PathBuf>) -> Vec<PathBuf> {
    entries.retain(|path| {
        path.extension()
            .is_some_and(|extension| extension == "profraw")
    });
    entries.sort();
    entries
}

/// How many times the code ran in a profile, over all its blocks.
pub fn total_count(summary: &str) -> Option<u64> {
    let mut counts = summary
        .lines()
        .filter_map(|line| line.strip_prefix("Total count: "));
    let count = counts.next()?.trim();
    if counts.next().is_some() || !count.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    count.parse().ok()
}

/// What brings each count closest to the largest, rounding ties upward.
///
/// # Errors
///
/// A profile with a zero count cannot receive a weight.
pub fn weights(counts: &[u64]) -> Result<Vec<u64>> {
    ensure!(
        !counts.contains(&0),
        "cannot weight a profile with no counts"
    );
    let largest = counts.iter().copied().max().unwrap_or(0);
    Ok(counts
        .iter()
        .map(|&count| {
            let remainder = largest % count;
            largest / count + u64::from(remainder >= count - remainder)
        })
        .collect())
}

/// `$LLVM_PROFDATA`, or the tool of the Rust toolchain.
///
/// # Errors
/// The toolchain cannot be queried or its profiler is missing.
pub fn profdata_tool(
    files: &dyn FileSystem,
    io: &mut impl Commands,
    override_path: Option<&std::ffi::OsStr>,
) -> Result<PathBuf> {
    if let Some(tool) = override_path.filter(|tool| !tool.is_empty()) {
        return Ok(tool.into());
    }
    let sysroot = commands::capture(io, Command::new("rustc").args(["--print", "sysroot"]))?;
    let version = commands::capture(io, Command::new("rustc").arg("-vV"))?;
    let host = version
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .filter(|host| !host.is_empty() && !host.contains(['/', '\\', ':']))
        .context("rustc names no host")?;
    let tool = Path::new(&sysroot)
        .join("lib/rustlib")
        .join(host)
        .join("bin")
        .join(format!("llvm-profdata{}", std::env::consts::EXE_SUFFIX));
    ensure!(
        files.file_len(&tool).is_some(),
        "llvm-profdata not found: run 'rustup component add llvm-tools'"
    );
    Ok(tool)
}
