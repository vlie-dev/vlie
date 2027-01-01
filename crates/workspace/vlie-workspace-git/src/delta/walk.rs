// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The delta files a parallel walk of a worktree finds.

use std::io;
use std::path::{Path, PathBuf};

use ignore::{WalkBuilder, WalkState};
use parking_lot::Mutex;
use rustc_hash::FxHashSet;
use vlie_vfs::read_bytes;

use super::{is_delta_file, rules, threads};
use vlie_core::path_from_bytes;
use vlie_project_model::GitDirs;

/// The paths, relative to `root`, of the delta files under it that the ignore
/// rules of the worktree `git` keep: its `.gitignore` files, `info/exclude`,
/// and the repository's or else the user's `core.excludesFile`.
///
/// The walk skips `.git` and, as `git status` does, any nested repository
/// that is not a submodule: one of `submodules`, or a checkout whose Git
/// directory lies under `modules`, which also holds when no index can be read.
pub(super) fn files(
    root: &Path,
    git: Option<&GitDirs>,
    submodules: &FxHashSet<PathBuf>,
) -> io::Result<Vec<PathBuf>> {
    let in_git = git.is_some();
    let excludes = git.and_then(rules::excludes_file);
    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(false)
        .ignore(false)
        .git_global(in_git && excludes.is_none())
        .current_dir(root)
        .require_git(in_git)
        .parents(in_git)
        // Both roots walk at once.
        .threads(threads().div_ceil(2));
    if let Some(excludes) = excludes.filter(|file| file.is_file())
        && let Some(error) = builder.add_ignore(excludes)
    {
        tracing::debug!(%error, "cannot read part of core.excludesFile");
    }
    let top = root.to_path_buf();
    let submodules = submodules.clone();
    builder.filter_entry(move |entry| {
        if entry.file_name() == ".git" {
            return false;
        }
        if entry.depth() == 0 || !entry.file_type().is_some_and(|kind| kind.is_dir()) {
            return true;
        }
        let dot_git = entry.path().join(".git");
        !dot_git.exists()
            || is_submodule_checkout(&dot_git)
            || entry
                .path()
                .strip_prefix(&top)
                .is_ok_and(|relative| submodules.contains(relative))
    });

    let results = Mutex::new(Vec::new());
    builder.build_parallel().run(|| {
        let mut found = Found {
            paths: Vec::new(),
            results: &results,
        };
        Box::new(move |entry| {
            match entry {
                Ok(entry) => {
                    if let Ok(relative) = entry.path().strip_prefix(root)
                        && entry.file_type().is_some_and(|kind| !kind.is_dir())
                        && is_delta_file(relative)
                    {
                        found.paths.push(Ok(relative.to_path_buf()));
                    }
                }
                Err(error) => {
                    // A file may be removed while the walk runs.
                    if error.io_error().map(io::Error::kind) != Some(io::ErrorKind::NotFound) {
                        found.paths.push(Err(io::Error::other(error)));
                        return WalkState::Quit;
                    }
                }
            }
            WalkState::Continue
        })
    });
    results.into_inner().into_iter().collect()
}

/// What one thread of the walk found, handed over when the thread ends.
struct Found<'a> {
    paths: Vec<io::Result<PathBuf>>,
    results: &'a Mutex<Vec<io::Result<PathBuf>>>,
}

impl Drop for Found<'_> {
    fn drop(&mut self) {
        self.results.lock().append(&mut self.paths);
    }
}

/// Whether the `.git` file at `dot_git` names a Git directory that a
/// superproject holds for a submodule.
fn is_submodule_checkout(dot_git: &Path) -> bool {
    read_bytes(dot_git).is_ok_and(|text| {
        text.strip_prefix(b"gitdir:").is_some_and(|target| {
            path_from_bytes(target.trim_ascii())
                .components()
                .any(|part| part.as_os_str() == "modules")
        })
    })
}
