// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The identity of the Git repository a workspace root belongs to.
//!
//! Sibling worktrees of one repository share a Git common directory, so the
//! hash of that directory names the group. The common directory is read from
//! `.git` and its `commondir` file; no `git` process starts, and the result
//! does not depend on the user's Git configuration.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

/// The identity of a repository group: the hash of its canonical Git common
/// directory. Every worktree of one repository has the same id.
#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct RepoGroupId([u8; 32]);

impl RepoGroupId {
    /// The id of the repository whose canonical Git common directory is `common_dir`.
    fn of_common_dir(common_dir: &Path) -> RepoGroupId {
        RepoGroupId(*blake3::hash(common_dir.as_os_str().as_encoded_bytes()).as_bytes())
    }

    /// The lowercase hexadecimal form, used as a directory name.
    pub fn to_hex(&self) -> String {
        self.0.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// The directory under `cache_root` where this group keeps what its
    /// worktrees share (see [`vlie_common::repo_group_cache_dir`]).
    pub fn cache_dir(&self, cache_root: &Path) -> PathBuf {
        vlie_common::repo_group_cache_dir(cache_root, &self.to_hex())
    }
}

impl fmt::Display for RepoGroupId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

/// The repository group of the workspace `root`, or `None` when `root` is not
/// inside a Git repository (or its `.git` cannot be read).
///
/// Checks `root` and then each ancestor for a `.git` entry, as `git` does,
/// and stops at a filesystem boundary.
pub fn discover_repo_group(root: &Path) -> Option<RepoGroupId> {
    let start = root.canonicalize().ok()?;
    let start_device = device(&start);
    for dir in start.ancestors() {
        if device(dir) != start_device {
            return None;
        }
        let dot_git = dir.join(".git");
        let Ok(meta) = fs::metadata(&dot_git) else {
            continue;
        };
        let common = if meta.is_dir() {
            dot_git
        } else {
            common_dir_of_gitfile(dir, &dot_git)?
        };
        return Some(RepoGroupId::of_common_dir(&common.canonicalize().ok()?));
    }
    None
}

/// The group of `root`: its repository's, or, outside any repository, a group
/// of its own named by its canonical path.
pub fn repo_group_id(root: &Path) -> RepoGroupId {
    discover_repo_group(root).unwrap_or_else(|| {
        let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        RepoGroupId::of_common_dir(&canonical)
    })
}

/// The Git common directory for the `.git` file at `dot_git` in `worktree`:
/// the directory its `gitdir:` line names, or the directory that directory's
/// `commondir` file names.
fn common_dir_of_gitfile(worktree: &Path, dot_git: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(dot_git).ok()?;
    let target = text.lines().next()?.strip_prefix("gitdir:")?.trim();
    if target.is_empty() {
        return None;
    }
    let gitdir = worktree.join(target);
    match fs::read_to_string(gitdir.join("commondir")) {
        Ok(text) => {
            let common = text.lines().next()?.trim();
            (!common.is_empty()).then(|| gitdir.join(common))
        }
        Err(_) => Some(gitdir),
    }
}

/// The device holding `path`, so the walk up can stop at a filesystem boundary.
#[cfg(unix)]
fn device(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).ok().map(|meta| meta.dev())
}

/// Without device ids the walk runs to the filesystem root.
#[cfg(not(unix))]
fn device(_path: &Path) -> Option<u64> {
    None
}
