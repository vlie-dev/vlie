// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The places a change can make a model stale (REQ-1132), as the collector of
//! the build-file hashes found them, so a watcher and the hashes agree on
//! what a build input is.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use crate::trust::strip_verbatim_prefix;

use super::hashes::{BUILD_INPUT_PATTERNS, Place};

/// The build inputs of one workspace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildInputs {
    /// Each file a sync reads or would read, under every path that names it,
    /// whether or not it exists, and the published model.
    files: BTreeSet<PathBuf>,
    /// The directories in which a build file can appear, each with the place
    /// that says which files below it are inputs.
    trees: BTreeMap<PathBuf, Place>,
}

impl BuildInputs {
    pub(super) fn add_file(&mut self, path: PathBuf) {
        self.files.insert(path);
    }

    pub(super) fn add_tree(&mut self, path: PathBuf, place: Place) {
        let held = self.trees.entry(path).or_insert(place);
        *held = (*held).max(place);
    }

    /// The names of the files a sync reads wherever they are in a build
    /// directory. A pattern is a file name, after the directories right above
    /// it where it names some, and a `*` at one end of the file name stands
    /// for any text.
    #[must_use]
    pub fn name_patterns() -> &'static [&'static str] {
        BUILD_INPUT_PATTERNS
    }

    /// The files a sync reads or would read, and the published model.
    pub fn files(&self) -> impl Iterator<Item = &Path> {
        self.files.iter().map(PathBuf::as_path)
    }

    /// The build directories, and the directories of the builds' own plugins,
    /// walked for build files.
    pub fn trees(&self) -> impl Iterator<Item = &Path> {
        self.trees.keys().map(PathBuf::as_path)
    }

    /// Those of [`trees`](Self::trees) with the sources of the builds' own
    /// plugins, such as `buildSrc`, in which a file of any name is an input.
    pub fn plugin_trees(&self) -> impl Iterator<Item = &Path> {
        self.trees
            .iter()
            .filter(|(_, place)| !matches!(place, Place::Build { .. }))
            .map(|(tree, _)| tree.as_path())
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
        let from = path.to_path_buf();
        let next_file = self.files.range(from.clone()..).next();
        let next_tree = self.trees.range(from..).next().map(|(tree, _)| tree);
        [next_file, next_tree]
            .into_iter()
            .flatten()
            .any(|held| held.starts_with(path))
            || self
                .trees
                .iter()
                .any(|(tree, place)| grows_in(path, tree, *place))
    }
}

/// Find the preferred root build descriptor of the folder holding
/// `document`, or the first folder with a descriptor if no document was
/// supplied. Physical identity selects the deepest folder, while the result
/// retains the caller's root spelling. This only inspects the filesystem.
#[must_use]
pub fn build_file_for(roots: &[PathBuf], document: Option<&Path>) -> Option<PathBuf> {
    let descriptor = |root: &Path| {
        [
            "build.gradle.kts", "build.gradle", "pom.xml", "settings.gradle.kts",
            "settings.gradle", "MODULE.bazel", "WORKSPACE.bazel", "WORKSPACE",
            "BUILD.bazel", "BUILD",
        ].into_iter().find_map(|name| {
            let path = root.join(name);
            let present = if name == "WORKSPACE" {
                crate::detector::exact_file_exists(root, name)
            } else {
                crate::detector::regular_descriptor_exists(root, name)
            };
            present.then_some(path)
        })
    };
    if let Some(document) = document {
        let document = resolved(document);
        let root = roots.iter().filter_map(|root| {
            let physical = resolved(root);
            document.starts_with(&physical).then_some((physical.components().count(), root))
        }).max_by_key(|(depth, _)| *depth)?.1;
        descriptor(root)
    } else {
        roots.iter().find_map(|root| descriptor(root))
    }
}

/// Whether `path`, inside `tree`, can be a build file the walk of `tree`
/// from `place` finds, or a directory that brings some. Only a path that no
/// name decides is looked up on the disk.
fn grows_in(path: &Path, tree: &Path, place: Place) -> bool {
    let Ok(relative) = path.strip_prefix(tree) else {
        return false;
    };
    place.holds_input(relative) || (place.within(relative).is_some() && path.is_dir())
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A descriptor uses root order, then descriptor preference, and a
    /// document selects its deepest folder even when that folder has no
    /// descriptor.
    #[test]
    fn build_file_for_respects_folder_and_descriptor_precedence() {
        let temp = tempfile::tempdir().unwrap();
        let outer = temp.path().join("outer");
        let inner = outer.join("inner");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(outer.join("pom.xml"), "").unwrap();
        std::fs::write(outer.join("build.gradle.kts"), "").unwrap();
        let roots = [outer.clone(), inner.clone()];
        assert_eq!(build_file_for(&roots, None), Some(outer.join("build.gradle.kts")));
        let document = inner.join("src/Missing.kt");
        assert_eq!(build_file_for(&roots, Some(&document)), None);
        std::fs::write(inner.join("BUILD"), "").unwrap();
        assert_eq!(build_file_for(&roots, Some(&document)), Some(inner.join("BUILD")));
    }

    /// The physical document path can select a folder named through a link.
    #[cfg(unix)]
    #[test]
    fn build_file_for_preserves_the_linked_folder_spelling() {
        let temp = tempfile::tempdir().unwrap();
        let physical = temp.path().join("physical");
        let logical = temp.path().join("logical");
        std::fs::create_dir(&physical).unwrap();
        std::os::unix::fs::symlink(&physical, &logical).unwrap();
        std::fs::write(physical.join("pom.xml"), "").unwrap();
        let document = physical.join("src/Missing.java");
        assert_eq!(
            build_file_for(std::slice::from_ref(&logical), Some(&document)),
            Some(logical.join("pom.xml"))
        );
    }
}
