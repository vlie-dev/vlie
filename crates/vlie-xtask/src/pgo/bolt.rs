// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask pgo bolt`: the layout of the Linux engine.

use std::ffi::OsString;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, ensure};
use clap::Args;

use super::require_executable;
use crate::release::pgo_train::{self, FilterArgs, RunArgs};
use crate::release::{canonical_path, capture, run_command};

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
    require_executable(binary)?;
    ensure!(
        is_elf(binary)?,
        "{} is not an ELF binary: BOLT applies to ELF targets only",
        binary.display()
    );
    let bolt = find_tool("llvm-bolt", "LLVM_BOLT")?;
    let merge_fdata = find_tool("merge-fdata", "MERGE_FDATA")?;
    let headers = capture(Command::new("readelf").arg("-lW").arg(binary))?;
    let is_static = !headers
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| word == "INTERP");

    let directory = tempfile::tempdir()?;
    let work = canonical_path(directory.path())?;
    let profile = work.join("profile.fdata");
    let instrumented = work.join("vlied.instrumented");
    let mut instrument = Command::new(&bolt);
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
    run_command("llvm-bolt -instrument", &mut instrument)?;
    make_executable(&instrumented)?;
    pgo_train::train(&RunArgs {
        binary: instrumented,
        parallel: !is_static,
        static_profile: is_static.then(|| profile.clone()),
        merge_fdata: is_static.then(|| merge_fdata.clone()),
        filter: FilterArgs {
            bolt: true,
            ..FilterArgs::default()
        },
        ..RunArgs::default()
    })?;

    let profiles = written_profiles(&work)?;
    ensure!(
        !profiles.is_empty(),
        "the BOLT training run wrote no profile"
    );
    let merged = work.join("merged.fdata");
    let mut merge = Command::new(&merge_fdata);
    merge.args(profiles).stdout(fs::File::create(&merged)?);
    run_command("merge-fdata", &mut merge)?;
    let optimized = work.join("vlied.bolted");
    let mut layout = Command::new(&bolt);
    layout.arg(binary).arg("-o").arg(&optimized);
    layout.arg(option("-data=", &merged)).args([
        "-reorder-blocks=ext-tsp",
        "-reorder-functions=cdsort",
        "-split-functions",
        "-split-all-cold",
        "-split-eh",
        "-dyno-stats",
    ]);
    run_command("llvm-bolt", &mut layout)?;
    make_executable(&optimized)?;
    // One that can't start must not replace the one that can.
    let status = Command::new(&optimized)
        .arg("--build-id")
        .stdout(Stdio::null())
        .status()
        .context("starting the BOLTed binary")?;
    ensure!(
        status.success(),
        "the BOLTed binary exited {} on 'vlied --build-id'",
        status
            .code()
            .map_or_else(|| "by a signal".to_owned(), |code| code.to_string())
    );
    fs::copy(&optimized, binary).with_context(|| format!("replacing {}", binary.display()))?;
    make_executable(binary)
}

fn is_elf(binary: &Path) -> Result<bool> {
    let mut start = Vec::new();
    fs::File::open(binary)?.take(4).read_to_end(&mut start)?;
    Ok(start == ELF)
}

fn option(name: &str, path: &Path) -> OsString {
    let mut argument = OsString::from(name);
    argument.push(path);
    argument
}

/// Each process of a dynamic engine, and each run of a static one, has a file
/// of its own whose name starts with the one that BOLT was given.
fn written_profiles(directory: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with("profile.fdata")
        {
            found.push(entry.path());
        }
    }
    found.sort();
    Ok(found)
}

/// The tool that `variable` names, the one on the `PATH`, or the one of the
/// newest LLVM package.
fn find_tool(name: &str, variable: &str) -> Result<PathBuf> {
    if let Some(tool) = std::env::var_os(variable).filter(|tool| !tool.is_empty()) {
        return Ok(tool.into());
    }
    if let Ok(tool) = which::which(name) {
        return Ok(tool);
    }
    let release = |directory: &fs::DirEntry| {
        let name = directory.file_name().into_string().ok()?;
        name.strip_prefix("llvm-")?.parse::<u32>().ok()
    };
    fs::read_dir("/usr/lib")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|directory| {
            let tool = directory.path().join("bin").join(name);
            Some((release(&directory)?, tool))
        })
        .filter(|(_, tool)| tool.is_file())
        .max()
        .map(|(_, tool)| tool)
        .with_context(|| format!("{name} not found"))
}

#[cfg(unix)]
fn make_executable(binary: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(binary, fs::Permissions::from_mode(0o755))
        .with_context(|| format!("changing the mode of {}", binary.display()))
}

#[cfg(not(unix))]
fn make_executable(_binary: &Path) -> Result<()> {
    anyhow::bail!("BOLT runs on Linux")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_profile_of_a_run_is_merged() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["profile.fdata.12", "profile.fdata", "merged.fdata", "vlied"] {
            fs::write(dir.path().join(name), "").unwrap();
        }
        assert_eq!(
            written_profiles(dir.path()).unwrap(),
            ["profile.fdata", "profile.fdata.12"].map(|name| dir.path().join(name))
        );
    }

    #[test]
    fn an_elf_file_is_known_by_its_first_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("vlied");
        for (bytes, expected) in [
            (&b"\x7fELF\x02"[..], true),
            (b"\x7fEL", false),
            (b"\xcf\xfa\xed\xfe", false),
        ] {
            fs::write(&file, bytes).unwrap();
            assert_eq!(is_elf(&file).unwrap(), expected);
        }
    }
}
