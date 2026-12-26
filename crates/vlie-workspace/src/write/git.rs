// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Git uncommitted-change query for [`crate::write`] and callers that guard
//! edits against dirty files (`REQ-0656`).
//!
//! Invokes `git status --porcelain=v1 -z -uall` only when the workspace is
//! trusted under [`vlie_project::is_workspace_trusted`]. Outside a Git
//! repository, every file counts as uncommitted.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use rustc_hash::FxHashSet;
use vlie_common::path_from_bytes;
use vlie_project::{discover_git_dirs, is_workspace_trusted, is_workspace_trusted_in};

/// Outcome of querying a workspace for uncommitted Git changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitDirtyStatus {
    /// The workspace is a trusted Git repository; holds the canonicalized
    /// absolute paths of all files with uncommitted changes (staged, unstaged,
    /// or untracked).
    TrustedRepo {
        /// Canonical top-level directory of the Git worktree.
        worktree_top: PathBuf,
        /// Paths reported as dirty by `git status --porcelain=v1 -z -uall`.
        dirty: FxHashSet<PathBuf>,
    },
    /// The workspace is not under Git version control; every touched file
    /// counts as uncommitted (REQ-0656).
    NotVersionControlled,
    /// The workspace is inside a Git repository that is not trusted, so `git`
    /// was not executed.
    Untrusted,
}

/// Query which files in `workspace_root` have uncommitted changes.
///
/// Uses the default per-user trust list via
/// [`vlie_project::is_workspace_trusted`].
///
/// # Errors
///
/// Returns an I/O error if `git status` fails to start or exits non-zero in a
/// trusted Git workspace.
pub fn git_dirty_files(workspace_root: &Path) -> io::Result<GitDirtyStatus> {
    git_dirty_files_with_trust_dir(workspace_root, None)
}

/// Like [`git_dirty_files`], using an explicit per-user `trust_config_dir`
/// when `Some` instead of reading environment variables.
///
/// # Errors
///
/// Returns an I/O error if `git status` fails to start or exits non-zero in a
/// trusted Git workspace.
pub fn git_dirty_files_with_trust_dir(
    workspace_root: &Path,
    trust_config_dir: Option<&Path>,
) -> io::Result<GitDirtyStatus> {
    let Some(dirs) = discover_git_dirs(workspace_root) else {
        return Ok(GitDirtyStatus::NotVersionControlled);
    };
    let trusted = match trust_config_dir {
        Some(config_dir) => {
            is_workspace_trusted_in(workspace_root, Some(config_dir))
                || is_workspace_trusted_in(&dirs.top, Some(config_dir))
        }
        None => is_workspace_trusted(workspace_root) || is_workspace_trusted(&dirs.top),
    };
    if !trusted {
        return Ok(GitDirtyStatus::Untrusted);
    }

    let output = Command::new("git")
        .args(["status", "--porcelain=v1", "-z", "-uall"])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .current_dir(&dirs.top)
        .output()?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(io::Error::other(format!(
            "git status failed ({}): {}",
            output.status,
            stderr.trim()
        )));
    }

    let dirty = parse_porcelain_z(&dirs.top, &output.stdout);
    Ok(GitDirtyStatus::TrustedRepo {
        worktree_top: dirs.top,
        dirty,
    })
}

/// Parse the NUL-delimited output of `git status --porcelain=v1 -z -uall` into
/// absolute paths rooted at `worktree_top`.
pub(crate) fn parse_porcelain_z(worktree_top: &Path, stdout: &[u8]) -> FxHashSet<PathBuf> {
    let mut dirty = FxHashSet::default();
    let mut records = stdout.split(|&b| b == 0);
    while let Some(record) = records.next() {
        if record.len() < 4 {
            continue;
        }
        let x = record[0];
        let y = record[1];
        // Ignore entries are only emitted with `--ignored`, but guard anyway.
        if x == b'!' && y == b'!' {
            continue;
        }
        let path_bytes = &record[3..];
        insert_path(&mut dirty, worktree_top, path_bytes);

        // Renames (`R`) and copies (`C`) emit a second NUL-terminated path for
        // the original location.
        if (matches!(x, b'R' | b'C') || matches!(y, b'R' | b'C'))
            && let Some(orig_bytes) = records.next()
            && !orig_bytes.is_empty()
        {
            insert_path(&mut dirty, worktree_top, orig_bytes);
        }
    }
    dirty
}

fn insert_path(dirty: &mut FxHashSet<PathBuf>, worktree_top: &Path, rel_bytes: &[u8]) {
    if !rel_bytes.is_empty() {
        let rel = path_from_bytes(rel_bytes);
        dirty.insert(worktree_top.join(rel));
    }
}

/// Normalize a candidate path against `worktree_top` for membership checks in
/// [`GitDirtyStatus::TrustedRepo::dirty`].
pub(crate) fn normalize_for_dirty_check(path: &Path) -> PathBuf {
    if let Ok(canon) = path.canonicalize() {
        return canon;
    }
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
        && let Ok(canon_parent) = parent.canonicalize()
    {
        return canon_parent.join(name);
    }
    path.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_porcelain_z_modified_untracked_and_renamed() {
        let top = Path::new("/repo");
        let raw = b" M src/A.java\0?? src/New.kt\0R  src/NewName.java\0src/OldName.java\0";
        let dirty = parse_porcelain_z(top, raw);
        assert!(dirty.contains(&top.join("src/A.java")));
        assert!(dirty.contains(&top.join("src/New.kt")));
        assert!(dirty.contains(&top.join("src/NewName.java")));
        assert!(dirty.contains(&top.join("src/OldName.java")));
        assert_eq!(dirty.len(), 4);
    }
}
