// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Git commands for preparing pinned corpus checkouts.

use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};

/// Runs `git` with `args` on the repository in `dir`, failing with its error
/// output.
///
/// The variables Git sets for a hook would point the command at the caller's
/// repository, so they are cleared. A stalled transfer or a prompt for
/// credentials is an error instead of a wait without end, and the caller's
/// `core.autocrlf` doesn't rewrite the files.
///
/// # Errors
/// Returns the Git command failure or an error starting Git.
pub fn git(dir: &Path, args: &[&str]) -> Result<()> {
    let output = Command::new("git")
        .args(["-c", "core.autocrlf=false"])
        .args(["-c", "http.lowSpeedLimit=1", "-c", "http.lowSpeedTime=300"])
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .context("failed to run `git`; is it installed?")?;
    if !output.status.success() {
        bail!(
            "git {} failed with {}: {}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}
