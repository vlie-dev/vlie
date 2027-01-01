// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Filesystem operations used by development tooling.

use anyhow::{Context, Result, bail};
use std::path::Path;
use std::process::Command;

/// Copies the directory `from` to `to`, which must not exist yet.
pub fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to).with_context(|| format!("creating {}", to.display()))?;
    for entry in std::fs::read_dir(from).with_context(|| format!("reading {}", from.display()))? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if std::fs::metadata(entry.path())?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)
                .with_context(|| format!("copying {}", entry.path().display()))?;
        }
    }
    Ok(())
}

/// Copy the directory `src` to `dst`, which doesn't exist, with the
/// modification times of its files.
pub fn copy_cow(src: &Path, dst: &Path) -> Result<&'static str> {
    let mut cmd = Command::new("cp");
    if cfg!(target_os = "macos") {
        cmd.arg("-cRp");
    } else {
        cmd.args(["--reflink=auto", "-Rp"]);
    }
    let status = cmd
        .arg(src)
        .arg(dst)
        .status()
        .with_context(|| format!("cloning {} -> {}", src.display(), dst.display()))?;
    if status.success() {
        return Ok("copy-on-write");
    }

    // Fall back gracefully when the underlying filesystem or `cp` binary does
    // not support reflinks or APFS clones (for example cross-mount Docker
    // bind mounts or non-GNU `cp`).
    if dst.exists() {
        let _ = std::fs::remove_dir_all(dst);
    }
    let fallback = Command::new("cp")
        .arg("-Rp")
        .arg(src)
        .arg(dst)
        .status()
        .with_context(|| format!("copying {} -> {}", src.display(), dst.display()))?;
    if !fallback.success() {
        bail!(
            "copy of {} -> {} failed with {fallback} (after copy-on-write exited with {status})",
            src.display(),
            dst.display()
        );
    }
    Ok("plain copy fallback")
}
