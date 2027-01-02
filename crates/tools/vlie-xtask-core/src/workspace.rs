// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which checkout an `xtask` run works on (ADR-0874), and the locks and the
//! Git calls that several of its commands share.
//!
//! Walking up from the current working directory instead of baking
//! `env!("CARGO_MANIFEST_DIR")` ensures an `xtask` binary seeded from another
//! git worktree via copy-on-write (`cargo xtask worktree-seed`) always operates
//! on the caller's worktree rather than the donor worktree.

use std::ffi::OsStr;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

use crate::filesystem::{OsFiles, ReadFileSystem};
use crate::locks::{LockAccess, LockMode, LockPort, LockState, OsLocks};

/// Locate the Vlie workspace root for the active checkout.
///
/// Walks upward from [`std::env::current_dir`], then from the running
/// executable, whose `target/` belongs to the worktree it was seeded into.
/// `CARGO_MANIFEST_DIR` is the last resort, for an executable copied out of
/// the checkout and started elsewhere.
pub fn workspace_root() -> Result<PathBuf> {
    for start in [std::env::current_dir(), std::env::current_exe()] {
        if let Ok(start) = start
            && let Some(root) = find_workspace_root(&start)
        {
            return Ok(root);
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .context("locating workspace root from CARGO_MANIFEST_DIR")
}

/// The nearest directory above `start` that holds this crate, or without one
/// the nearest whose `Cargo.toml` declares a `[workspace]` table. `fuzz/` and
/// `editors/zed/` are workspaces of their own inside the checkout, so the
/// table alone doesn't name the root.
pub fn find_workspace_root(start: &Path) -> Option<PathBuf> {
    find_workspace_in(&OsFiles, start)
}

/// Discovers the checkout above `start` using an explicit filesystem source.
/// The checkout's xtask manifest takes precedence over nested workspaces.
pub fn find_workspace_in(source: &dyn ReadFileSystem, start: &Path) -> Option<PathBuf> {
    let checkout = start.ancestors().find(|dir| {
        source
            .file_len(&dir.join("crates/tools/vlie-xtask/Cargo.toml"))
            .is_some()
    });
    let workspace = || {
        start.ancestors().find(|dir| {
            source
                .read_text(&dir.join("Cargo.toml"))
                .is_ok_and(|text| text.lines().any(|line| line.trim() == "[workspace]"))
        })
    };
    checkout.or_else(workspace).map(Path::to_path_buf)
}

/// Cargo's lock files in `profile`, a `target/<profile>/` directory, held so
/// that no build starts in it. `None` when a build holds one, unless `wait`
/// is set. Empty when Cargo never built there.
pub fn lock_profile(profile: &Path, wait: bool) -> Result<Option<Vec<File>>> {
    lock_profile_with(&OsLocks, profile, wait)
}

/// Holds both Cargo lock files through the supplied lock boundary. An
/// absent file is skipped; a busy one releases any locks already acquired.
pub fn lock_profile_with<L: LockPort>(
    locks: &L,
    profile: &Path,
    wait: bool,
) -> Result<Option<Vec<L::Guard>>> {
    lock_profile_files(locks, profile, wait, LockAccess::Existing)
}

pub(crate) const CARGO_LOCKS: [&str; 2] = [".cargo-lock", ".cargo-build-lock"];

pub(crate) fn lock_profile_files<L: LockPort>(
    locks: &L,
    profile: &Path,
    wait: bool,
    access: LockAccess,
) -> Result<Option<Vec<L::Guard>>> {
    let mode = if wait { LockMode::Wait } else { LockMode::Try };
    let mut held = Vec::new();
    for name in CARGO_LOCKS {
        let path = profile.join(name);
        match locks
            .acquire(&path, access, mode)
            .map_err(|error| error.at(&path))?
        {
            LockState::Held(guard) => held.push(guard),
            LockState::Busy => return Ok(None),
            LockState::Missing if access == LockAccess::Existing => {}
            LockState::Missing => bail!("a lock could not be created at {}", path.display()),
        }
    }
    Ok(Some(held))
}

/// What `git` prints when run in `cwd`. Its messages go to standard error.
pub fn git<I, S>(cwd: &Path, args: I) -> Result<Vec<u8>>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .stderr(Stdio::inherit())
        .output()
        .context("running git")?;
    if !output.status.success() {
        bail!("git failed: {}", output.status);
    }
    Ok(output.stdout)
}

/// `text` with each line ended by a single `\n`, as every host reads it.
pub fn universal_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}
