// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The places a change can make a model stale (REQ-1132), as the collector of
//! the build-file hashes found them, so a watcher and the hashes agree on
//! what a build input is.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

use crate::trust::strip_verbatim_prefix;

use super::hashes::{is_inside_buildsrc, is_pruned_dir, is_tracked_build_file};

/// The build inputs of one workspace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildInputs {
    /// Each file a sync reads or would read, under every path that names it,
    /// whether or not it exists, and the published model.
    files: BTreeSet<PathBuf>,
    /// The directories in which a build file can appear.
    trees: BTreeSet<PathBuf>,
}

impl BuildInputs {
    pub(super) fn add_file(&mut self, path: PathBuf) {
        self.files.insert(path);
    }

    pub(super) fn add_tree(&mut self, path: PathBuf) {
        self.trees.insert(path);
    }

    /// The files a sync reads or would read, and the published model.
    pub fn files(&self) -> impl Iterator<Item = &Path> {
        self.files.iter().map(PathBuf::as_path)
    }

    /// The build directories and `buildSrc` directories walked for build
    /// files.
    pub fn trees(&self) -> impl Iterator<Item = &Path> {
        self.trees.iter().map(PathBuf::as_path)
    }

    /// Whether a change to `path`, a file or a directory that was written,
    /// created or removed, can change the model's freshness.
    #[must_use]
    pub fn affected_by(&self, path: &Path) -> bool {
        if self.names(path) {
            return true;
        }
        let real = resolved(path);
        real != path && self.names(&real)
    }

    fn names(&self, path: &Path) -> bool {
        // A directory that holds an input, or is one, takes it along. The
        // paths below `path` sort right after it.
        let holds_one = |set: &BTreeSet<PathBuf>| {
            set.range(path.to_path_buf()..)
                .next()
                .is_some_and(|held| held.starts_with(path))
        };
        holds_one(&self.files)
            || holds_one(&self.trees)
            || self.trees.iter().any(|tree| grows_in(path, tree))
    }
}

/// Whether `path`, inside `tree`, can be a build file the walk of `tree`
/// finds, or a directory that brings some.
fn grows_in(path: &Path, tree: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(tree) else {
        return false;
    };
    let in_buildsrc =
        tree.file_name() == Some(OsStr::new("buildSrc")) || is_inside_buildsrc(path, tree);
    let is_bazel = crate::detector::has_bazel_workspace_marker(tree);
    let pruned = relative.parent().is_some_and(|parent| {
        parent.components().any(|component| match component {
            Component::Normal(name) => {
                is_pruned_dir(&name.to_string_lossy(), in_buildsrc, is_bazel)
            }
            _ => false,
        })
    });
    !pruned && (in_buildsrc || is_tracked_build_file(path, tree) || path.is_dir())
}

/// `path` with its existing part canonical, as the collector names files, so a
/// removed or linked path still matches.
pub(super) fn resolved(path: &Path) -> PathBuf {
    let path = strip_verbatim_prefix(path);
    let mut existing = path.as_path();
    let mut rest = Vec::new();
    loop {
        if let Ok(canonical) = existing.canonicalize() {
            let mut out = strip_verbatim_prefix(&canonical);
            for part in rest.into_iter().rev() {
                match part {
                    Component::ParentDir => {
                        out.pop();
                    }
                    Component::CurDir => {}
                    other => out.push(other),
                }
            }
            return out;
        }
        let mut components = existing.components();
        let Some(last) = components.next_back() else {
            return path;
        };
        rest.push(last);
        existing = components.as_path();
    }
}
