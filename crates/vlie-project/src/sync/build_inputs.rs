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

    /// Whether discovery names this file exactly, including declared inputs
    /// that do not exist. The supplied path must already be resolved or be
    /// one of the recorded aliases. No filesystem access is needed.
    #[must_use]
    pub fn contains_file(&self, path: &Path) -> bool {
        self.files.contains(path)
    }

    /// Whether a file of this name can belong to the discovered build.
    /// Unlike `affected_by`, this excludes ancestor-directory events and
    /// does not consult the filesystem.
    #[must_use]
    pub fn allows_file(&self, path: &Path) -> bool {
        self.contains_file(path)
            || self.trees.iter().any(|(tree, place)| {
                path.strip_prefix(tree).is_ok_and(|relative| {
                    !relative.as_os_str().is_empty() && place.holds_input(relative)
                })
            })
    }

    /// Admit a file for a disk observation against the discovered inputs.
    /// A new path must be reachable by the same walk as discovery, including
    /// its VCS-root boundaries. Explicitly discovered or declared paths are
    /// admitted even outside those trees. `path` is the resolved path.
    #[must_use]
    pub fn admits_file(&self, path: &Path) -> bool {
        self.contains_file(path)
            || self
                .trees
                .iter()
                .any(|(tree, place)| place.reaches_file(tree, path))
    }

    /// Admit a conventionally named input before the first discovery has
    /// landed. Only paths reachable by the workspace build walk qualify.
    #[must_use]
    pub fn admits_root_file(root: &Path, path: &Path) -> bool {
        let root = resolved(root);
        let bazel = crate::detector::has_bazel_workspace_marker(&root)
            || crate::load_project_config(&root)
                .ok()
                .flatten()
                .is_some_and(|model| model.build_system.as_deref() == Some("bazel"));
        Place::Build { bazel }.reaches_file(&root, path)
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

/// The deepest workspace folder holding `path`, using physical identity
/// through the longest existing ancestor. The returned folder keeps its
/// caller-provided spelling.
#[must_use]
pub fn folder_holding(roots: &[PathBuf], path: &Path) -> Option<PathBuf> {
    let path = resolved(path);
    roots
        .iter()
        .filter_map(|root| {
            let physical = resolved(root);
            path.starts_with(&physical)
                .then_some((physical.components().count(), root))
        })
        .max_by_key(|(depth, _)| *depth)
        .map(|(_, root)| root.clone())
}

/// Find the preferred root build descriptor of the folder holding
/// `document`, or the first folder with a descriptor if no document was
/// supplied. Physical identity selects the deepest folder, while the result
/// retains the caller's root spelling. This only inspects the filesystem.
#[must_use]
pub fn build_file_for(roots: &[PathBuf], document: Option<&Path>) -> Option<PathBuf> {
    let descriptor = |root: &Path| {
        [
            "build.gradle.kts",
            "build.gradle",
            "pom.xml",
            "settings.gradle.kts",
            "settings.gradle",
            "MODULE.bazel",
            "WORKSPACE.bazel",
            "WORKSPACE",
            "BUILD.bazel",
            "BUILD",
        ]
        .into_iter()
        .find_map(|name| {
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
        let root = folder_holding(roots, document)?;
        descriptor(&root)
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
#[must_use]
pub fn resolved(path: &Path) -> PathBuf {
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
        assert_eq!(
            build_file_for(&roots, None),
            Some(outer.join("build.gradle.kts"))
        );
        let document = inner.join("src/Missing.kt");
        assert_eq!(build_file_for(&roots, Some(&document)), None);
        std::fs::write(inner.join("BUILD"), "").unwrap();
        assert_eq!(
            build_file_for(&roots, Some(&document)),
            Some(inner.join("BUILD"))
        );
        let through_missing = outer.join("missing/../inner/src/Missing.kt");
        assert_eq!(
            build_file_for(&roots, Some(&through_missing)),
            Some(inner.join("BUILD"))
        );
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
            folder_holding(std::slice::from_ref(&logical), &document),
            Some(logical.clone())
        );
        assert_eq!(
            build_file_for(std::slice::from_ref(&logical), Some(&document)),
            Some(logical.join("pom.xml"))
        );
    }

    #[test]
    fn a_path_belongs_to_its_deepest_folder() {
        let roots = [PathBuf::from("/w"), PathBuf::from("/w/app")];
        assert_eq!(
            folder_holding(&roots, Path::new("/w/app/build.gradle")),
            Some(PathBuf::from("/w/app"))
        );
        assert_eq!(
            folder_holding(&roots, Path::new("/w/pom.xml")),
            Some(PathBuf::from("/w"))
        );
        assert_eq!(folder_holding(&roots, Path::new("/x/pom.xml")), None);
    }

    /// Missing intermediate directories do not change the physical
    /// ownership of a path that goes back up through them.
    #[test]
    fn folder_holding_resolves_parent_after_missing_directory() {
        let temp = tempfile::tempdir().unwrap();
        let outer = temp.path().to_path_buf();
        let inner = outer.join("inner");
        std::fs::create_dir(&inner).unwrap();
        let roots = [outer.clone(), inner.clone()];
        let path = outer.join("missing/../inner/App.java");
        assert_eq!(folder_holding(&roots, &path), Some(inner));
    }

    #[cfg(unix)]
    #[test]
    fn folder_holding_matches_files_reached_through_a_workspace_alias() {
        use std::os::unix::fs::symlink;

        let real = tempfile::tempdir().unwrap();
        let inner = real.path().join("inner");
        let file = inner.join("src/App.java");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "class App {}").unwrap();
        let missing = inner.join("src/test/java/Missing.java");

        let alias_parent = tempfile::tempdir().unwrap();
        let outer_alias = alias_parent.path().join("outer-alias");
        let inner_alias = alias_parent.path().join("inner-alias");
        symlink(real.path(), &outer_alias).unwrap();
        symlink(&inner, &inner_alias).unwrap();

        // Single aliased root matches canonical file path and missing descendant.
        let single = vec![outer_alias.clone()];
        assert_eq!(folder_holding(&single, &file), Some(outer_alias.clone()));
        assert_eq!(folder_holding(&single, &missing), Some(outer_alias));

        // Overlapping real outer root + aliased deeper root must choose the deeper root
        // for both existing and missing files under the deeper folder.
        let overlapping = vec![real.path().canonicalize().unwrap(), inner_alias.clone()];
        assert_eq!(
            folder_holding(&overlapping, &file),
            Some(inner_alias.clone()),
            "an aliased deeper folder must win over an outer real folder"
        );
        assert_eq!(
            folder_holding(&overlapping, &missing),
            Some(inner_alias),
            "a missing file under an aliased deeper folder must still select that folder"
        );
        assert_eq!(
            folder_holding(&overlapping, &real.path().join("pom.xml")),
            Some(real.path().canonicalize().unwrap())
        );
    }

    #[cfg(windows)]
    #[test]
    fn folder_holding_matches_overlapping_verbatim_and_ordinary_windows_roots() {
        let strip_verbatim = |path: &Path| -> PathBuf {
            let text = path.to_string_lossy();
            PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
        };
        let tmp = tempfile::tempdir().unwrap();
        let verbatim_outer = tmp.path().canonicalize().unwrap();
        let ordinary_outer = strip_verbatim(&verbatim_outer);
        let verbatim_inner = verbatim_outer.join("inner");
        let ordinary_inner = ordinary_outer.join("inner");
        let file = ordinary_inner.join("src/App.java");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "class App {}").unwrap();
        let missing = verbatim_inner.join("src/test/java/Missing.java");

        let roots = vec![ordinary_outer.clone(), verbatim_inner.clone()];
        assert_eq!(folder_holding(&roots, &file), Some(verbatim_inner.clone()));
        assert_eq!(folder_holding(&roots, &missing), Some(verbatim_inner));
        assert_eq!(
            folder_holding(&roots, &verbatim_outer.join("pom.xml")),
            Some(ordinary_outer)
        );
    }

    #[test]
    fn build_file_for_requires_exact_workspace_file() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir(root.join("workspace")).unwrap();
        let roots = [root.to_path_buf()];
        assert!(build_file_for(&roots, None).is_none());
        std::fs::remove_dir(root.join("workspace")).unwrap();
        std::fs::write(root.join("workspace"), "").unwrap();
        assert!(build_file_for(&roots, None).is_none());
        std::fs::remove_file(root.join("workspace")).unwrap();
        std::fs::write(root.join("WORKSPACE"), "").unwrap();
        assert_eq!(build_file_for(&roots, None), Some(root.join("WORKSPACE")));
        std::fs::write(root.join("MODULE.bazel"), "").unwrap();
        assert_eq!(
            build_file_for(&roots, None),
            Some(root.join("MODULE.bazel"))
        );
    }
}
