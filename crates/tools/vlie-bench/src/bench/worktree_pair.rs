// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Git side of a generated repository with a linked worktree, which `bench
//! attach` and `bench delta` measure.

use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, ensure};

/// Commits everything under `base` as a new repository, and checks it out in a
/// linked worktree at `target`.
pub(crate) fn commit_with_worktree(base: &Path, target: &Path) -> Result<()> {
    git(base, &["init", "-q"])?;
    git(base, &["add", "-A"])?;
    git(base, &["commit", "-qm", "base"])?;
    let target = target.to_str().context("a UTF-8 temporary directory")?;
    git(base, &["worktree", "add", "-q", "--detach", target])
}

/// Runs `git` in `dir`, with an identity and without the user's signing and
/// hooks.
fn git(dir: &Path, args: &[&str]) -> Result<()> {
    let status = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=bench",
            "-c",
            "user.email=bench@example.com",
        ])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .status()
        .context("starting git")?;
    ensure!(status.success(), "git {args:?} failed: {status}");
    Ok(())
}
