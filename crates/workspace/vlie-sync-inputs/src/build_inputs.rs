// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The places a change can make a model stale (REQ-1132), as the collector of
//! the build-file hashes found them, so a watcher and the hashes agree on
//! what a build input is.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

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

    /// Record an explicitly discovered or declared build input file path.
    #[must_use]
    pub fn with_file(mut self, path: impl Into<PathBuf>) -> Self {
        self.add_file(path.into());
        self
    }

    /// Record a build directory tree walked under Gradle/Maven (`bazel = false`)
    /// or Bazel (`bazel = true`) conventions.
    #[must_use]
    pub fn with_build_tree(mut self, path: impl Into<PathBuf>, bazel: bool) -> Self {
        self.add_tree(path.into(), Place::Build { bazel });
        self
    }

    /// Record a `buildSrc` plugin directory tree and its `src` subtree.
    #[must_use]
    pub fn with_plugin_tree(mut self, path: impl Into<PathBuf>) -> Self {
        let tree = path.into();
        self.add_tree(tree.join("src"), Place::PluginSources);
        self.add_tree(tree, Place::BuildSrc);
        self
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
        self.admits_file_with(path, vlie_project_model::trust::has_vcs_root_marker)
    }

    /// Admit `path` against discovered inputs, evaluating nested VCS roots
    /// through `has_vcs_marker`.
    #[must_use]
    pub fn admits_file_with(&self, path: &Path, has_vcs_marker: impl Fn(&Path) -> bool) -> bool {
        self.contains_file(path)
            || self
                .trees
                .iter()
                .any(|(tree, place)| place.reaches_file_with(tree, path, &has_vcs_marker))
    }

    /// Admit a conventionally named input before the first discovery has
    /// landed. Only paths reachable by the workspace build walk qualify.
    #[must_use]
    pub fn admits_root_file(root: &Path, path: &Path) -> bool {
        let root = resolved(root);
        let bazel = vlie_project_model::detector::has_bazel_workspace_marker(&root)
            || vlie_project_model::model_file::load_project_config(&root)
                .ok()
                .flatten()
                .is_some_and(|model| model.build_system.as_deref() == Some("bazel"));
        Self::admits_root_file_with(
            &root,
            bazel,
            path,
            vlie_project_model::trust::has_vcs_root_marker,
        )
    }

    /// Admit a conventionally named input under an already-resolved `root`
    /// using `bazel` and `has_vcs_marker`.
    #[must_use]
    pub fn admits_root_file_with(
        root: &Path,
        bazel: bool,
        path: &Path,
        has_vcs_marker: impl Fn(&Path) -> bool,
    ) -> bool {
        Place::Build { bazel }.reaches_file_with(root, path, has_vcs_marker)
    }

    /// Select the deepest containing folder of `physical` using `resolve` to
    /// obtain physical directory identity while preserving caller spelling.
    #[must_use]
    pub fn folder_holding_with(
        roots: &[PathBuf],
        physical: &Path,
        resolve: impl Fn(&Path) -> PathBuf,
    ) -> Option<PathBuf> {
        roots
            .iter()
            .filter_map(|root| {
                let resolved_root = resolve(root);
                physical
                    .starts_with(&resolved_root)
                    .then_some((resolved_root.components().count(), root))
            })
            .max_by_key(|(depth, _)| *depth)
            .map(|(_, root)| root.clone())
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
                vlie_project_model::detector::exact_file_exists(root, name)
            } else {
                vlie_project_model::detector::regular_descriptor_exists(root, name)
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

/// Resolve `path` by canonicalizing its deepest existing prefix and stripping
/// any Windows verbatim prefix.
#[must_use]
pub fn resolved(path: &Path) -> PathBuf {
    vlie_project_model::trust::resolved_path(path)
}
