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
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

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
/// inside a Git repository (see [`discover_common_dir`]).
pub fn discover_repo_group(root: &Path) -> Option<RepoGroupId> {
    discover_common_dir(root).map(|common| RepoGroupId::of_common_dir(&common))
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
    common_dir_from(root, device)
}

/// [`discover_common_dir`] with `device` naming the filesystem holding a path.
fn common_dir_from(root: &Path, device: impl Fn(&Path) -> Option<u64>) -> Option<PathBuf> {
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
        if meta.is_dir() {
            if is_git_dir(&dot_git) {
                return dot_git.canonicalize().ok();
            }
            continue;
        }
        return common_dir_of_gitfile(dir, &dot_git)?.canonicalize().ok();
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
/// `commondir` file names. `None` when the file is malformed or the result is
/// not a Git directory.
fn common_dir_of_gitfile(worktree: &Path, dot_git: &Path) -> Option<PathBuf> {
    let text = fs::read(dot_git).ok()?;
    let line = text.split(|&b| b == b'\n').next()?;
    let target = line.strip_prefix(b"gitdir:")?.trim_ascii();
    if target.is_empty() {
        return None;
    }
    let gitdir = worktree.join(path_from_bytes(target));
    let common = match fs::read(gitdir.join("commondir")) {
        Ok(text) => {
            let line = text.split(|&b| b == b'\n').next()?.trim_ascii();
            if line.is_empty() {
                return None;
            }
            gitdir.join(path_from_bytes(line))
        }
        Err(err) if err.kind() == ErrorKind::NotFound => gitdir.clone(),
        Err(_) => return None,
    };
    (fs::metadata(gitdir.join("HEAD")).is_ok() && is_git_dir(&common)).then_some(common)
}

/// Whether `dir` looks like a Git directory the way `git` checks: it holds a
/// `HEAD` and `objects` and `refs` directories.
fn is_git_dir(dir: &Path) -> bool {
    let is_dir = |name: &str| fs::metadata(dir.join(name)).is_ok_and(|meta| meta.is_dir());
    fs::metadata(dir.join("HEAD")).is_ok() && is_dir("objects") && is_dir("refs")
}

/// The path spelled by `bytes`, which need not be UTF-8 on Unix.
#[cfg(unix)]
fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    PathBuf::from(std::ffi::OsStr::from_bytes(bytes))
}

/// The path spelled by `bytes`, with invalid UTF-8 replaced.
#[cfg(not(unix))]
fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn make_git_dir(dir: &Path) {
        fs::create_dir_all(dir.join("objects")).expect("objects");
        fs::create_dir_all(dir.join("refs")).expect("refs");
        fs::write(dir.join("HEAD"), "ref: refs/heads/main\n").expect("HEAD");
    }

    #[test]
    fn walk_stops_at_a_filesystem_boundary() {
        let tmp = tempfile::TempDir::new().expect("tempdir");
        let repo = tmp.path().canonicalize().expect("canonical").join("repo");
        let nested = repo.join("mount/project");
        fs::create_dir_all(&nested).expect("nested");
        make_git_dir(&repo.join(".git"));
        let same = |_: &Path| Some(1);
        assert!(common_dir_from(&nested, same).is_some());
        let mount = repo.join("mount");
        let split = |path: &Path| Some(u64::from(path.starts_with(&mount)));
        assert_eq!(common_dir_from(&nested, split), None);
    }

    #[test]
    fn invalid_git_directory_is_skipped() {
        let tmp = tempfile::TempDir::new().expect("tempdir");
        let outer = tmp.path().canonicalize().expect("canonical");
        make_git_dir(&outer.join(".git"));
        let inner = outer.join("inner");
        fs::create_dir_all(inner.join(".git")).expect("empty .git");
        assert_eq!(common_dir_from(&inner, device), Some(outer.join(".git")),);
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_gitdir_resolves() {
        use std::os::unix::ffi::OsStrExt;
        let tmp = tempfile::TempDir::new().expect("tempdir");
        let base = tmp.path().canonicalize().expect("canonical");
        let name = std::ffi::OsStr::from_bytes(b"repo-\xff.git");
        let real = base.join(name);
        make_git_dir(&real);
        let root = base.join("root");
        fs::create_dir_all(&root).expect("root");
        let mut text = b"gitdir: ../".to_vec();
        text.extend_from_slice(name.as_bytes());
        fs::write(root.join(".git"), text).expect("gitfile");
        assert_eq!(common_dir_from(&root, device), Some(real));
    }
}
