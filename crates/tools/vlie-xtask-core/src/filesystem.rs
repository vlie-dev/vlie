// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Filesystem operations used by development tooling.

pub mod effects;

use anyhow::{Context, Result, bail};
use std::path::Path;
use std::process::Command;

/// Copies the directory `from` to a new directory `to`, following links
/// to files and directories while refusing directory cycles.
///
/// # Errors
///
/// Returns an error if the destination exists, is within the source, or
/// any directory cannot be copied.
pub fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    effects::FileSystem::copy_tree(&mut OsFiles, from, to)
        .with_context(|| format!("copying {} -> {}", from.display(), to.display()))
}

fn require_absent(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => bail!("{} already exists", path.display()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}

/// The copy operation requested from the platform's copy program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyMode {
    /// Request copy-on-write while preserving file metadata.
    Reflink,
    /// Use a plain recursive, metadata-preserving copy.
    Plain,
}

/// The outcome of one copy program invocation.
pub enum CopyOutcome {
    /// The program completed successfully.
    Success,
    /// The program failed with the supplied status description.
    Failed(String),
}

/// External operations used to clone a build directory.
pub trait CopyTransport {
    /// Checks that the destination is absent before copying.
    ///
    /// # Errors
    /// The destination exists or its metadata cannot be read.
    fn require_absent(&self, destination: &Path) -> Result<()>;

    /// Removes any partial copy before the plain fallback starts.
    ///
    /// # Errors
    /// The partial destination cannot be removed.
    fn remove_partial(&self, destination: &Path) -> Result<()>;

    /// Runs one copy operation.
    ///
    /// # Errors
    /// The copy program cannot be invoked.
    fn copy(&self, mode: CopyMode, source: &Path, destination: &Path) -> Result<CopyOutcome>;
}

struct OsCopy;

impl CopyTransport for OsCopy {
    fn require_absent(&self, destination: &Path) -> Result<()> {
        require_absent(destination)
    }

    fn remove_partial(&self, destination: &Path) -> Result<()> {
        match std::fs::remove_dir_all(destination) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error)
                .with_context(|| format!("removing partial copy {}", destination.display())),
        }
    }

    fn copy(&self, mode: CopyMode, source: &Path, destination: &Path) -> Result<CopyOutcome> {
        let mut command = Command::new("cp");
        match mode {
            CopyMode::Reflink if cfg!(target_os = "macos") => command.arg("-cRp"),
            CopyMode::Reflink => command.args(["--reflink=auto", "-Rp"]),
            CopyMode::Plain => command.arg("-Rp"),
        };
        let status = command
            .arg(source)
            .arg(destination)
            .status()
            .with_context(|| {
                format!("copying {} -> {}", source.display(), destination.display())
            })?;
        Ok(if status.success() {
            CopyOutcome::Success
        } else {
            CopyOutcome::Failed(status.to_string())
        })
    }
}

/// Copy the directory `src` to `dst`, which doesn't exist, with the
/// modification times of its files.
///
/// # Errors
///
/// Returns an error when the destination exists or cannot be copied.
pub fn copy_cow(src: &Path, dst: &Path) -> Result<&'static str> {
    let (source, destination) = effects::copy_locations(&OsFiles, src, dst)
        .with_context(|| format!("copying {} -> {}", src.display(), dst.display()))?;
    clone_directory(&OsCopy, &source, &destination)
}

/// Clones a new directory through a platform transport. The plain copy is
/// attempted only after any partial copy-on-write destination is removed.
///
/// # Errors
///
/// Returns an error when the destination exists, a program cannot start,
/// partial output cannot be removed, or both copy methods fail.
pub fn clone_directory(
    transport: &dyn CopyTransport,
    src: &Path,
    dst: &Path,
) -> Result<&'static str> {
    transport.require_absent(dst)?;
    let CopyOutcome::Failed(status) = transport.copy(CopyMode::Reflink, src, dst)? else {
        return Ok("copy-on-write");
    };
    transport.remove_partial(dst)?;
    if let CopyOutcome::Failed(fallback) = transport.copy(CopyMode::Plain, src, dst)? {
        bail!(
            "copy of {} -> {} failed with {fallback} (after copy-on-write exited with {status})",
            src.display(),
            dst.display()
        );
    }
    Ok("plain copy fallback")
}

/// Read-only filesystem operations needed to interpret development reports
/// and discover workspaces. Implementations preserve the I/O error kind.
pub trait ReadFileSystem {
    /// Reads the UTF-8 contents of a file.
    ///
    /// # Errors
    /// The file cannot be read or is not UTF-8.
    fn read_text(&self, path: &Path) -> std::io::Result<String>;

    /// Lists the paths of the immediate children of a directory.
    ///
    /// # Errors
    /// The directory or one of its entries cannot be read.
    fn children(&self, path: &Path) -> std::io::Result<Vec<std::path::PathBuf>>;

    /// Returns whether the path resolves to a directory.
    fn is_dir(&self, path: &Path) -> bool;

    /// Returns the length of a regular file, if it can be read.
    fn file_len(&self, path: &Path) -> Option<u64>;
}

/// Files in the invoking process's filesystem.
pub struct OsFiles;

impl ReadFileSystem for OsFiles {
    fn read_text(&self, path: &Path) -> std::io::Result<String> {
        std::fs::read_to_string(path)
    }

    fn children(&self, path: &Path) -> std::io::Result<Vec<std::path::PathBuf>> {
        std::fs::read_dir(path)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect()
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn file_len(&self, path: &Path) -> Option<u64> {
        let metadata = path.metadata().ok()?;
        metadata.is_file().then_some(metadata.len())
    }
}
