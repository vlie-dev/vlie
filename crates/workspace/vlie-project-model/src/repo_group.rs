// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The identity of the Git repository a workspace root belongs to.
//!
//! Sibling worktrees of one repository share a Git common directory, so the
//! hash of that directory names the group. The common directory is read from
//! `.git` and its `commondir` file; no `git` process starts, and the result
//! does not depend on the user's Git configuration.

use std::fmt;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use vlie_core::path_from_bytes;
use vlie_runtime::filesystem::workspace_metadata;

use crate::discovery::{
    DiskPathIdentitySource, DiskWorkspaceSource, PathIdentitySource, WorkspaceSource,
};

/// Authorized Git directory observations and the names of their physical paths.
pub trait RepositorySource: WorkspaceSource {
    /// Path resolution supplies identity without authorizing any file read.
    fn identity(&self) -> &dyn PathIdentitySource;
    /// `Some` when the entry exists and can be inspected, with its directory status.
    fn entry_is_directory(&self, path: &Path) -> Option<bool>;
    /// The device of an authorized path, if the platform reports it.
    fn workspace_device(&self, path: &Path) -> Option<u64>;
}

impl RepositorySource for DiskWorkspaceSource {
    fn identity(&self) -> &dyn PathIdentitySource {
        &DiskPathIdentitySource
    }

    fn entry_is_directory(&self, path: &Path) -> Option<bool> {
        workspace_metadata(path).ok().map(|meta| meta.is_dir())
    }

    fn workspace_device(&self, path: &Path) -> Option<u64> {
        device(path)
    }
}

/// The identity of a repository group: the hash of its canonical Git common
/// directory. Every worktree of one repository has the same id.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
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
    /// worktrees share (see [`vlie_core::repo_group_cache_dir`]).
    pub fn cache_dir(&self, cache_root: &Path) -> PathBuf {
        vlie_core::repo_group_cache_dir(cache_root, &self.to_hex())
    }
}

impl fmt::Display for RepoGroupId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

/// The repository group of the workspace `root`, or `None` when `root` is not
/// inside a Git repository (see [`discover_common_dir`]).
pub fn discover_repo_group(root: &Path) -> Option<RepoGroupId> {
    discover_repo_group_from(&DiskWorkspaceSource, root)
}

/// Discover the repository group through the supplied observations.
pub fn discover_repo_group_from(source: &dyn RepositorySource, root: &Path) -> Option<RepoGroupId> {
    discover_git_dirs_from(source, root).map(|dirs| RepoGroupId::of_common_dir(&dirs.common_dir))
}

/// Where a workspace root sits: its repository group, and the top directory
/// of the worktree holding it, which paths shared across worktrees are
/// relative to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorktreeLocation {
    /// The group every worktree of the repository shares.
    pub group: RepoGroupId,
    /// The canonical directory whose `.git` entry names the repository, or
    /// the canonical root itself outside any repository.
    pub directory: PathBuf,
}

impl WorktreeLocation {
    /// The location of the workspace `root`. A root outside any repository is
    /// a group of its own, named by its canonical path.
    pub fn of(root: &Path) -> WorktreeLocation {
        Self::of_from(&DiskWorkspaceSource, root)
    }

    /// Determine the worktree location using the supplied observations.
    pub fn of_from(source: &dyn RepositorySource, root: &Path) -> WorktreeLocation {
        match discover_git_dirs_from(source, root) {
            Some(dirs) => WorktreeLocation {
                group: RepoGroupId::of_common_dir(&dirs.common_dir),
                directory: dirs.top,
            },
            None => {
                let directory = source
                    .identity()
                    .canonicalize(root)
                    .unwrap_or_else(|_| root.to_path_buf());
                WorktreeLocation {
                    group: RepoGroupId::of_common_dir(&directory),
                    directory,
                }
            }
        }
    }
}

/// Where a worktree's Git state lives.
pub struct GitDirs {
    /// The canonical top directory of the worktree, whose `.git` entry names
    /// the repository.
    pub top: PathBuf,
    /// The canonical Git directory of this worktree, which holds its index.
    pub git_dir: PathBuf,
    /// The canonical common directory the repository's worktrees share.
    pub common_dir: PathBuf,
}

/// The canonical Git common directory of the repository holding `root`, or
/// `None` when there is none.
///
/// Checks `root` and then each ancestor for a `.git` entry, as `git` does: a
/// `.git` directory that is not a Git directory is skipped, and a `.git` file
/// whose target is not a Git directory ends the search with no repository.
/// The walk stops at a filesystem boundary where the platform reports one
/// (Unix); elsewhere it runs to the filesystem root.
pub fn discover_common_dir(root: &Path) -> Option<PathBuf> {
    discover_git_dirs(root).map(|dirs| dirs.common_dir)
}

/// The Git directories of the worktree holding `root`, found as
/// [`discover_common_dir`] finds the common one.
pub fn discover_git_dirs(root: &Path) -> Option<GitDirs> {
    discover_git_dirs_from(&DiskWorkspaceSource, root)
}

/// Discover Git directories through repository observations.
pub fn discover_git_dirs_from(source: &dyn RepositorySource, root: &Path) -> Option<GitDirs> {
    let start = source.identity().canonicalize(root).ok()?;
    let start_device = source.workspace_device(&start);
    for dir in start.ancestors() {
        if !source.contains(dir) || source.workspace_device(dir) != start_device {
            return None;
        }
        let dot_git = dir.join(".git");
        let Some(is_directory) = source.entry_is_directory(&dot_git) else {
            continue;
        };
        let (git_dir, common_dir) = if !is_directory {
            dirs_of_gitfile(source, dir, &dot_git)?
        } else if is_git_dir(source, &dot_git) {
            (dot_git.clone(), dot_git)
        } else {
            continue;
        };
        let git_dir = source.identity().canonicalize(&git_dir).ok()?;
        let common_dir = source.identity().canonicalize(&common_dir).ok()?;
        return Some(GitDirs {
            top: dir.to_path_buf(),
            git_dir,
            common_dir,
        });
    }
    None
}

/// The group of `root`: its repository's, or, outside any repository, a group
/// of its own named by its canonical path.
pub fn repo_group_id(root: &Path) -> RepoGroupId {
    WorktreeLocation::of(root).group
}

const MAX_GITFILE_BYTES: u64 = 64 * 1024;

fn read_bounded_bytes(source: &dyn RepositorySource, path: &Path) -> Result<Vec<u8>, ErrorKind> {
    source
        .read(path, MAX_GITFILE_BYTES)
        .map_err(|error| error.kind())
}

/// The Git and common directories for the `.git` file at `dot_git` in
/// `worktree`: the directory its `gitdir:` line names, and that directory or
/// the one its `commondir` file names. `None` when the file is malformed or
/// the common directory is not a Git directory.
fn dirs_of_gitfile(
    source: &dyn RepositorySource,
    worktree: &Path,
    dot_git: &Path,
) -> Option<(PathBuf, PathBuf)> {
    let text = read_bounded_bytes(source, dot_git).ok()?;
    let line = text.split(|&b| b == b'\n').next()?;
    let target = line.strip_prefix(b"gitdir:")?.trim_ascii();
    if target.is_empty() {
        return None;
    }
    let gitdir = vlie_core::join_path(worktree, &path_from_bytes(target));
    let common = match read_bounded_bytes(source, &gitdir.join("commondir")) {
        Ok(text) => {
            let line = text.split(|&b| b == b'\n').next()?.trim_ascii();
            if line.is_empty() {
                return None;
            }
            vlie_core::join_path(&gitdir, &path_from_bytes(line))
        }
        Err(ErrorKind::NotFound) => gitdir.clone(),
        Err(_) => return None,
    };
    (source.is_file(&gitdir.join("HEAD")) && is_git_dir(source, &common))
        .then_some((gitdir, common))
}

/// Whether `dir` looks like a Git directory the way `git` checks: it holds a
/// `HEAD` and `objects` and `refs` directories.
fn is_git_dir(source: &dyn RepositorySource, dir: &Path) -> bool {
    source.is_file(&dir.join("HEAD"))
        && source.is_directory(&dir.join("objects"))
        && source.is_directory(&dir.join("refs"))
}

/// The device holding `path`, so the walk up can stop at a filesystem boundary.
#[cfg(unix)]
fn device(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    workspace_metadata(path).ok().map(|meta| meta.dev())
}

/// Without device ids the walk runs to the filesystem root.
#[cfg(not(unix))]
fn device(_path: &Path) -> Option<u64> {
    None
}

/// Construct a read-only Git request bound to a discovered worktree.
/// The caller checks workspace trust before executing the request.
/// Inherited repository selectors cannot redirect the operation.
pub fn git_read_request(root: &Path, worktree_top: &Path) -> vlie_core::ProcessRequest {
    let mut request = vlie_core::ProcessRequest::new("git")
        .current_dir(root)
        .arg("-c")
        .arg("core.fsmonitor=false")
        .arg("--no-optional-locks")
        .arg("--work-tree")
        .arg(worktree_top.as_os_str())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1");
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_PREFIX",
        "GIT_CEILING_DIRECTORIES",
    ] {
        request = request.env_remove(name);
    }
    request
}
