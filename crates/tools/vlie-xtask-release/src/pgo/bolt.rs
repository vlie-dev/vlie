// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask pgo bolt`: the layout of the Linux engine.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, ensure};
use clap::Args;

use super::require_executable;
use crate::release::canonical_path;
use crate::release::commands::{self, Commands, SystemCommands};
use crate::release::pgo_train::{self, FilterArgs, RunArgs};
use vlie_xtask_core::filesystem::{
    OsFiles,
    effects::{EntryKind, FileSystem},
};

const ELF: [u8; 4] = *b"\x7fELF";

#[derive(Args)]
pub(crate) struct BoltArgs {
    /// The engine, linked with `--emit-relocs`. It is replaced.
    binary: PathBuf,
}

/// Rewrites the engine from a profile of an instrumented copy: the hosted
/// runners expose no branch records to sample.
///
/// A static engine is instrumented to write its profile each second, because
/// `aarch64-unknown-linux-musl` links it without a hook that runs at its end.
/// The runtime clears its counters after each write unless told not to, which
/// would leave only the work of the last second.
pub(super) fn run(args: &BoltArgs) -> Result<()> {
    let binary = &args.binary;
    require_executable(&OsFiles, binary)?;
    ensure!(
        is_elf(fs::File::open(binary)?)?,
        "{} is not an ELF binary: BOLT applies to ELF targets only",
        binary.display()
    );
    let bolt = find_tool("llvm-bolt", "LLVM_BOLT")?;
    let merge_fdata = find_tool("merge-fdata", "MERGE_FDATA")?;
    let directory = tempfile::tempdir()?;
    let work = canonical_path(directory.path())?;
    let optimized = optimize(
        &mut OsFiles,
        &mut SystemCommands,
        &mut SystemTraining,
        &BoltPlan {
            binary,
            bolt: &bolt,
            merge_fdata: &merge_fdata,
            work: &work,
        },
    )?;
    replace(binary, &optimized)
}

/// The programs and paths for a BOLT optimization run.
pub struct BoltPlan<'a> {
    /// Original executable to optimize.
    pub binary: &'a Path,
    /// LLVM BOLT tool.
    pub bolt: &'a Path,
    /// BOLT profile merge tool.
    pub merge_fdata: &'a Path,
    /// Scratch directory, on the same host as the engine.
    pub work: &'a Path,
}

/// Workload training and merging a profile whose contents can be very large.
pub trait BoltTraining {
    /// Runs the selected training projects.
    fn train(&mut self, files: &mut dyn FileSystem, args: &RunArgs) -> Result<()>;
    /// Merges the profiles, streaming the tool's stdout into the output file.
    fn merge(
        &mut self,
        files: &mut dyn FileSystem,
        command: &mut Command,
        output: &Path,
    ) -> Result<()>;
}

struct SystemTraining;

impl BoltTraining for SystemTraining {
    fn train(&mut self, _: &mut dyn FileSystem, args: &RunArgs) -> Result<()> {
        pgo_train::train(args)
    }

    fn merge(
        &mut self,
        _: &mut dyn FileSystem,
        command: &mut Command,
        output: &Path,
    ) -> Result<()> {
        command.stdout(fs::File::create(output)?);
        commands::run(&mut SystemCommands, "merge-fdata", command)
    }
}

/// Instruments, trains, merges and lays out an ELF binary, validating the new binary before returning it.
///
/// # Errors
/// Any command or file operation fails, the training writes no profile, or the new engine cannot run.
pub fn optimize(
    files: &mut dyn FileSystem,
    io: &mut impl Commands,
    training: &mut impl BoltTraining,
    plan: &BoltPlan<'_>,
) -> Result<PathBuf> {
    let BoltPlan {
        binary,
        bolt,
        merge_fdata,
        work,
    } = *plan;
    let headers = commands::capture(io, Command::new("readelf").arg("-lW").arg(binary))?;
    let is_static = !headers
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| word == "INTERP");

    let profile = work.join("profile.fdata");
    let instrumented = work.join("vlied.instrumented");
    let mut instrument = Command::new(bolt);
    instrument.arg(binary).arg("-o").arg(&instrumented);
    instrument
        .arg("-instrument")
        .arg(option("-instrumentation-file=", &profile))
        .args(if is_static {
            &[
                "-instrumentation-sleep-time=1",
                "-instrumentation-no-counters-clear",
            ][..]
        } else {
            &["-instrumentation-file-append-pid"]
        });
    commands::run(io, "llvm-bolt -instrument", &mut instrument)?;
    files.set_executable(&instrumented)?;
    training.train(
        files,
        &RunArgs {
            binary: instrumented,
            parallel: !is_static,
            static_profile: is_static.then(|| profile.clone()),
            merge_fdata: is_static.then(|| merge_fdata.to_owned()),
            filter: FilterArgs {
                bolt: true,
                ..FilterArgs::default()
            },
            ..RunArgs::default()
        },
    )?;

    let profiles = written_profiles(files, work)?;
    ensure!(
        !profiles.is_empty(),
        "the BOLT training run wrote no profile"
    );
    let merged = work.join("merged.fdata");
    let mut merge = Command::new(merge_fdata);
    merge.args(profiles);
    training.merge(files, &mut merge, &merged)?;
    ensure!(
        files.file_len(&merged).is_some_and(|len| len > 0),
        "merge-fdata wrote no profile"
    );
    let optimized = work.join("vlied.bolted");
    let mut layout = Command::new(bolt);
    layout.arg(binary).arg("-o").arg(&optimized);
    layout.arg(option("-data=", &merged)).args([
        "-reorder-blocks=ext-tsp",
        "-reorder-functions=cdsort",
        "-split-functions",
        "-split-all-cold",
        "-split-eh",
        "-dyno-stats",
    ]);
    commands::run(io, "llvm-bolt", &mut layout)?;
    files.set_executable(&optimized)?;
    // One that can't start must not replace the one that can.
    let status = io
        .status(
            Command::new(&optimized)
                .arg("--build-id")
                .stdout(Stdio::null()),
            None,
        )
        .context("starting the BOLTed binary")?;
    ensure!(
        status.success(),
        "the BOLTed binary exited {} on 'vlied --build-id'",
        status
            .code()
            .map_or_else(|| "by a signal".to_owned(), |code| code.to_string())
    );
    Ok(optimized)
}

/// Puts a copy of `replacement` in the place of `binary`, with the permissions
/// of `binary`. The copy is written beside it and then renamed, so that a
/// failure leaves the whole old file and never a part of the new one.
pub fn replace(binary: &Path, replacement: &Path) -> Result<()> {
    let context = || format!("replacing {}", binary.display());
    // A link stays, and the file it names is replaced.
    let binary = canonical_path(binary)?;
    let permissions = fs::metadata(&binary).with_context(context)?.permissions();
    let directory = binary.parent().context("the engine is in no folder")?;
    let staged = tempfile::NamedTempFile::new_in(directory)
        .with_context(context)?
        .into_temp_path();
    fs::copy(replacement, &staged).with_context(context)?;
    fs::set_permissions(&staged, permissions).with_context(context)?;
    staged.persist(&binary).with_context(context)
}

/// Whether the leading bytes identify an ELF binary. Only four bytes are read.
pub fn is_elf(binary: impl Read) -> Result<bool> {
    let mut start = Vec::new();
    binary.take(4).read_to_end(&mut start)?;
    Ok(start == ELF)
}

fn option(name: &str, path: &Path) -> OsString {
    let mut argument = OsString::from(name);
    argument.push(path);
    argument
}

/// Each process of a dynamic engine, and each run of a static one, has a file
/// of its own whose name starts with the one that BOLT was given.
pub fn written_profiles(files: &dyn FileSystem, directory: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for path in files.children(directory)? {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let profile = name == "profile.fdata"
            || name.strip_prefix("profile.fdata.").is_some_and(|suffix| {
                !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
            });
        if profile
            && files.entry_kind(&path)? == EntryKind::File
            && files.file_len(&path).is_some_and(|len| len > 0)
        {
            found.push(path);
        }
    }
    found.sort();
    Ok(found)
}

/// The tool that `variable` names, the one on the `PATH`, or the one of the
/// newest LLVM package.
fn find_tool(name: &str, variable: &str) -> Result<PathBuf> {
    let configured = std::env::var_os(variable).map(PathBuf::from);
    let from_path = which::which(name).ok();
    locate_tool(&OsFiles, name, configured, from_path, Path::new("/usr/lib"))
}

/// Selects the configured tool, a tool on PATH, or the newest installed LLVM version.
///
/// # Errors
/// No usable LLVM tool was found, or the library directory could not be listed.
pub fn locate_tool(
    files: &dyn FileSystem,
    name: &str,
    configured: Option<PathBuf>,
    from_path: Option<PathBuf>,
    libraries: &Path,
) -> Result<PathBuf> {
    if let Some(tool) = configured
        .filter(|tool| !tool.as_os_str().is_empty())
        .or(from_path)
    {
        return Ok(tool);
    }
    let directories = match files.children(libraries) {
        Ok(directories) => directories,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error.into()),
    };
    directories
        .into_iter()
        .filter_map(|directory| {
            let name_component = directory.file_name()?.to_str()?;
            let version = name_component.strip_prefix("llvm-")?.parse::<u32>().ok()?;
            let tool = directory.join("bin").join(name);
            files.executable(&tool).then_some((version, tool))
        })
        .max()
        .map(|(_, tool)| tool)
        .with_context(|| format!("{name} not found"))
}
