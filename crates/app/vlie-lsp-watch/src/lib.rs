// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP file watch coverage, path matching, and registration input
//! planning.

#[cfg(test)]
use vlie_test_support as _;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use vlie_lsp_protocol::uri;
use vlie_sync_dispatch::BuildInputs;
use vlie_vfs::Vfs;

/// Whether `path` names a Java or Kotlin source file.
pub fn is_source(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("java" | "kt" | "kts")
    )
}

/// Whether `path` is named as a file a sync conventionally reads, or is the
/// model a sync publishes. A sync also reads files of other names, which the
/// folders' [`BuildInputs`] name.
pub fn is_conventional_input(path: &Path) -> bool {
    is_published_model(path)
        || vlie_sync_dispatch::is_build_input(path)
        || path
            .components()
            .any(|component| component.as_os_str() == "buildSrc")
}

/// Whether `path` is a folder's `.vlie/project.json`.
pub fn is_published_model(path: &Path) -> bool {
    path.ends_with(".vlie/project.json")
}

/// Canonicalizes a path's deepest existing ancestor directory after lexically
/// normalizing `.` and `..`, keeping any missing trailing directories and the
/// final file name intact so missing or symlinked target files compare and
/// watch consistently.
pub fn canonical_target_path(path: &Path) -> PathBuf {
    let lexical = vlie_sync_dispatch::normalize_path(path);
    let mut tail = Vec::new();
    let mut current = lexical.as_path();
    while !current.is_dir() {
        let Some(name) = current.file_name() else {
            return lexical;
        };
        tail.push(name.to_os_string());
        let Some(parent) = current.parent() else {
            return lexical;
        };
        current = parent;
    }
    let mut result = Vfs::canonical_path(current);
    for segment in tail.into_iter().rev() {
        result.push(segment);
    }
    result
}

/// Whether the server's watcher passes on an event at `path`: a source, a
/// build file, the configuration, or a directory, which may hold sources;
/// never the server's own store, which it writes itself.
fn watched_by_server(path: &Path) -> bool {
    if is_published_model(path) {
        return true;
    }
    if path
        .components()
        .any(|c| matches!(c.as_os_str().to_str(), Some(".git" | ".vlie")))
    {
        return false;
    }
    is_watched_by_name(path) || path.extension().is_none()
}

/// Whether the patterns that each folder is watched with name `path`, a file
/// inside one: a source, a build file, the model or the configuration.
fn is_watched_by_name(path: &Path) -> bool {
    is_source(path)
        || is_conventional_input(path)
        || path
            .file_name()
            .is_some_and(|name| name == vlie_sync_dispatch::CONFIG_FILE_NAME)
}

/// The build inputs no folder's patterns reach: a file of another name, and
/// anything outside every folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InputWatch {
    /// Existing external build trees that need recursive coverage.
    trees: BTreeSet<PathBuf>,
    /// Existing plugin trees, including those inside a workspace folder,
    /// whose build inputs can have any name.
    plugin_trees: BTreeSet<PathBuf>,
    /// Files and build tree roots, or their deepest watchable ancestor.
    targets: BTreeSet<PathBuf>,
}

impl InputWatch {
    /// Existing external build trees.
    pub fn trees(&self) -> &BTreeSet<PathBuf> {
        &self.trees
    }

    /// Plan watch coverage for build inputs outside normal folder patterns.
    pub fn of(roots: &[PathBuf], inputs: &[Arc<BuildInputs>]) -> Self {
        // The inputs are canonical paths, and a folder need not be.
        let roots: Vec<PathBuf> = roots
            .iter()
            .flat_map(|root| [root.clone(), Vfs::canonical_path(root)])
            .collect();
        let inside = |path: &Path| roots.iter().any(|root| path.starts_with(root));
        let trees: BTreeSet<_> = inputs
            .iter()
            .flat_map(|inputs| inputs.trees())
            .filter(|path| !inside(path))
            .map(Path::to_path_buf)
            .collect();
        let plugin_trees: BTreeSet<_> = inputs
            .iter()
            .flat_map(|inputs| inputs.plugin_trees())
            .filter(|path| !inside(path) || !is_conventional_input(path))
            .map(Path::to_path_buf)
            .collect();
        let targets = inputs
            .iter()
            .flat_map(|inputs| inputs.files())
            .filter(|path| !inside(path) || !is_watched_by_name(path))
            .filter(|path| !plugin_trees.iter().any(|tree| path.starts_with(tree)))
            .chain(trees.iter().map(PathBuf::as_path))
            .chain(plugin_trees.iter().map(PathBuf::as_path))
            .filter_map(watchable_target)
            .collect();
        InputWatch {
            trees: trees.into_iter().filter(|path| path.is_dir()).collect(),
            plugin_trees: plugin_trees
                .into_iter()
                .filter(|path| path.is_dir())
                .collect(),
            targets,
        }
    }
}

/// The client's watcher of the single file or directory at `path`, or none for
/// a path that names none.
fn path_watcher(path: &Path, relative: bool) -> Option<Value> {
    let (directory, name) = path.parent().zip(path.file_name())?;
    Some(if relative {
        json!({"globPattern": {
            "baseUri": uri::from_path(directory).0,
            "pattern": name.to_string_lossy(),
        }})
    } else {
        json!({"globPattern": vlie_core::logical_path(path).as_str()})
    })
}

/// The client's watchers for `watch`.
pub fn input_watchers(watch: &InputWatch, relative: bool) -> Vec<Value> {
    let under = |base: &Path, pattern: &str| {
        if relative {
            json!({"globPattern": {"baseUri": uri::from_path(base).0, "pattern": pattern}})
        } else {
            json!({"globPattern": format!("{}/{pattern}", vlie_core::logical_path(base))})
        }
    };
    let mut out = Vec::new();
    let build_globs = build_input_globs();
    for tree in watch.trees.difference(&watch.plugin_trees) {
        out.extend(build_globs.iter().map(|glob| under(tree, glob)));
    }
    for tree in &watch.plugin_trees {
        out.push(under(tree, "**/*"));
    }
    out.extend(
        watch
            .targets
            .iter()
            .filter_map(|path| path_watcher(path, relative)),
    );
    out
}

/// Configuration paths covered by the running watchers, including external
/// project configurations, configured baselines, and extension configuration
/// names and imports.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConfigWatch {
    names: vlie_workspace_extensions::ConfigNames,
    files: std::collections::BTreeSet<PathBuf>,
    extension_targets: BTreeSet<PathBuf>,
    /// The external files the folders' configurations come from, or can come
    /// from once a preferred one goes.
    project_files: std::collections::BTreeSet<PathBuf>,
    /// The `watch_file` target of each of them, as for the baselines.
    project_watch_targets: BTreeSet<PathBuf>,
    baseline_files: std::collections::BTreeSet<PathBuf>,
    /// The actual `watch_file` target for each baseline: either the baseline
    /// path itself when its parent exists, or the deepest missing ancestor
    /// directory whose own parent exists so creation can be observed and
    /// upgraded to the real parent.
    baseline_watch_targets: std::collections::BTreeSet<PathBuf>,
}

/// Returns `file` when its parent directory exists, otherwise the deepest
/// missing directory along `file`'s ancestor chain whose parent exists.
fn watchable_target(file: &Path) -> Option<PathBuf> {
    let mut candidate = file;
    loop {
        let parent = candidate.parent()?;
        if parent.is_dir() {
            return Some(Vfs::canonical_path(parent).join(candidate.file_name()?));
        }
        candidate = parent;
    }
}

impl ConfigWatch {
    /// Add coverage for project configuration and lint baseline targets.
    pub fn with_projects(
        self,
        roots: &[PathBuf],
        baselines: impl Iterator<Item = PathBuf>,
    ) -> Self {
        let mut config = self;
        config.extension_targets = config
            .files
            .iter()
            .filter_map(|file| watchable_target(file))
            .collect();
        let canonical_roots: Vec<_> = roots.iter().map(|root| Vfs::canonical_path(root)).collect();
        config.project_files = roots
            .iter()
            // All of them, not only the one in effect, so falling back from
            // one to the next leaves the coverage as it is.
            .flat_map(|root| vlie_sync_dispatch::inherited_config_files(root))
            .filter(|file| needs_config_watch(file, roots))
            // Canonicalize the parent, keeping the watched file name even
            // when the configuration itself is a symlink.
            .filter_map(|file| {
                file.parent()
                    .zip(file.file_name())
                    .map(|(directory, name)| Vfs::canonical_path(directory).join(name))
            })
            .filter(|file| needs_config_watch(file, &canonical_roots))
            .collect();
        config.target_project_files();
        config.baseline_files = baselines.map(|path| canonical_target_path(&path)).collect();
        config.baseline_watch_targets = config
            .baseline_files
            .iter()
            .filter_map(|file| watchable_target(file))
            .collect();
        config
    }

    /// Aim the watches of the project files at what exists now.
    fn target_project_files(&mut self) {
        self.project_watch_targets = self
            .project_files
            .iter()
            .filter_map(|file| watchable_target(file))
            .collect();
    }

    /// Coverage names and imported paths supplied by the extension loader.
    pub fn extensions(
        names: vlie_workspace_extensions::ConfigNames,
        files: BTreeSet<PathBuf>,
    ) -> Self {
        ConfigWatch {
            names,
            files,
            ..Self::default()
        }
    }

    /// The initial extension names when a project has not loaded yet.
    pub fn set_names(&mut self, names: vlie_workspace_extensions::ConfigNames) {
        self.names = names;
    }

    /// Keep known external project paths until their generation ends.
    pub fn retain_projects(&mut self, previous: &Self) {
        self.project_files
            .extend(previous.project_files.iter().cloned());
        self.target_project_files();
    }

    /// Keep known imports while discovery reads their replacements.
    pub fn retain_extensions(&mut self, previous: &Self) {
        self.files.extend(previous.files.iter().cloned());
        self.extension_targets = self
            .files
            .iter()
            .filter_map(|file| watchable_target(file))
            .collect();
    }

    /// Whether a report may bring or remove a project configuration.
    pub fn covers_project_ancestor(&self, path: &Path) -> bool {
        self.project_watch_targets.contains(path) && !self.project_files.contains(path)
    }

    /// Explicit inherited project configuration watch targets.
    pub fn project_watch_targets(&self) -> &BTreeSet<PathBuf> {
        &self.project_watch_targets
    }

    /// Whether an event may change a configured lint baseline.
    fn covers_baseline(&self, path: &Path) -> bool {
        if self.baseline_files.is_empty() {
            return false;
        }
        if self.baseline_files.contains(path) || self.baseline_watch_targets.contains(path) {
            return true;
        }
        let target = canonical_target_path(path);
        self.baseline_files.contains(&target)
            || self.baseline_watch_targets.contains(&target)
            || self
                .baseline_files
                .iter()
                .any(|file| file.starts_with(&target))
    }

    /// Match an extension's named configuration file without touching the
    /// filesystem.
    fn covers_extension_by_name(&self, path: &Path) -> bool {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| self.names.contains(name))
    }

    /// Whether an extension configuration matches the path.
    pub fn covers(&self, path: &Path) -> bool {
        if self.covers_extension_by_name(path) {
            return true;
        }
        if self.files.is_empty() {
            return false;
        }
        self.files.contains(&Vfs::canonical_path(path))
    }

    /// A canonical native directory may bring or remove a covered import.
    pub fn covers_extension_ancestor(&self, canonical: &Path) -> bool {
        if self.files.is_empty() {
            return false;
        }
        self.files
            .range((
                std::ops::Bound::Excluded(canonical.to_path_buf()),
                std::ops::Bound::Unbounded,
            ))
            .next()
            .is_some_and(|file| file.starts_with(canonical))
    }

    /// Native parent watches also report siblings. Use canonical native
    /// paths to select only the external configurations actually covered.
    pub fn covers_native_event(&self, roots: &[PathBuf], path: &Path) -> bool {
        let inside = roots.iter().any(|root| path.starts_with(root));
        if inside {
            if watched_by_server(path) || self.covers_extension_by_name(path) {
                return true;
            }
            if self.files.is_empty()
                && self.project_files.is_empty()
                && self.baseline_files.is_empty()
            {
                return false;
            }
        }
        let canonical = Vfs::canonical_path(path);
        let inside = inside || roots.iter().any(|root| canonical.starts_with(root));
        (inside && (watched_by_server(path) || self.covers_extension_by_name(path)))
            || self.files.contains(&canonical)
            || self.project_files.contains(path)
            || self.project_files.contains(&canonical)
            || self.project_watch_targets.contains(&canonical)
            || self.covers_baseline(path)
            || self.covers_extension_ancestor(&canonical)
    }
}

/// Native directory and individual-target coverage of a workspace.
#[derive(PartialEq, Eq)]
pub struct NativeTargets {
    /// Directory roots to watch recursively.
    pub trees: BTreeSet<PathBuf>,
    /// Files and directory entries to watch individually.
    pub files: BTreeSet<PathBuf>,
}

impl NativeTargets {
    /// Resolve the native roots and individual file targets for this plan.
    pub fn of(roots: &[PathBuf], config: &ConfigWatch, extra: &InputWatch) -> Self {
        let (outside, project_files, baseline_watch_targets) = {
            let outside: Vec<PathBuf> = config
                .files
                .iter()
                .filter(|file| !roots.iter().any(|root| file.starts_with(root)))
                .cloned()
                .collect();
            (
                outside,
                config.project_files.clone(),
                config.baseline_watch_targets.clone(),
            )
        };
        let trees: BTreeSet<_> = roots
            .iter()
            .chain(&extra.trees)
            .filter(|path| path.is_dir())
            .map(|path| Vfs::canonical_path(path))
            .collect();
        let files: BTreeSet<_> = outside
            .into_iter()
            .chain(project_files)
            .chain(baseline_watch_targets)
            .chain(extra.targets.iter().cloned())
            .filter_map(|path| watchable_target(&path))
            .filter(|path| {
                !trees
                    .iter()
                    .any(|tree| path.parent().is_some_and(|parent| parent.starts_with(tree)))
            })
            .collect();
        NativeTargets { trees, files }
    }
}

/// The file watchers for the extensions' configuration (REQ-1497): each
/// configuration file name under every folder, and each imported file no
/// folder holds, by its directory where the client takes relative patterns
/// and by its path otherwise.
pub fn extension_config_watchers(
    roots: &[PathBuf],
    relative: bool,
    watch: &ConfigWatch,
) -> Vec<Value> {
    let globs: Vec<String> = watch.names.names().map(|n| format!("**/{n}")).collect();
    let mut out: Vec<Value> = if relative && !roots.is_empty() {
        roots
            .iter()
            .flat_map(|root| {
                let base = uri::from_path(root).0;
                globs
                    .iter()
                    .map(move |glob| json!({"globPattern": {"baseUri": base, "pattern": glob}}))
            })
            .collect()
    } else {
        globs.iter().map(|g| json!({"globPattern": g})).collect()
    };
    let canonical_roots: Vec<PathBuf> = if watch.extension_targets.is_empty() {
        Vec::new()
    } else {
        roots.iter().map(|root| Vfs::canonical_path(root)).collect()
    };
    for file in &watch.extension_targets {
        if file
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| watch.names.contains(name))
            && roots
                .iter()
                .zip(&canonical_roots)
                .any(|(root, canonical)| file.starts_with(root) || file.starts_with(canonical))
        {
            continue;
        }
        out.extend(path_watcher(file, relative));
    }
    out
}

/// A configuration needs an explicit watch unless a folder's `.vlie.toml`
/// glob already covers it.
fn needs_config_watch(file: &Path, roots: &[PathBuf]) -> bool {
    file.file_name()
        .is_none_or(|name| name != vlie_sync_dispatch::CONFIG_FILE_NAME)
        || !roots.iter().any(|root| file.starts_with(root))
}

/// The file watchers for configured `[lint].baseline` files.
pub fn baseline_watchers(relative: bool, watch: &ConfigWatch) -> Vec<Value> {
    watch
        .baseline_watch_targets
        .iter()
        .filter_map(|file| path_watcher(file, relative))
        .collect()
}

/// The patterns of the files a sync reads by their names in any build
/// directory (REQ-1132).
fn build_input_globs() -> Vec<String> {
    let (placed, names): (Vec<&str>, Vec<&str>) = BuildInputs::name_patterns()
        .iter()
        .copied()
        .partition(|pattern| pattern.contains('/'));
    // A group holds plain names only: not every client reads a `/` in one.
    std::iter::once(format!("**/{{{}}}", names.join(",")))
        .chain(placed.iter().map(|pattern| format!("**/{pattern}")))
        .chain(std::iter::once("**/buildSrc/**".to_owned()))
        .collect()
}

/// The file watchers for `roots`: each folder's sources, build files and
/// `.vlie.toml`. Folder-relative patterns also watch each external project
/// configuration reached during the watch generation.
pub fn watchers(
    roots: &[PathBuf],
    relative: bool,
    configs: &std::collections::BTreeSet<PathBuf>,
) -> Vec<Value> {
    let mut globs = vec!["**/*.{java,kt,kts}".to_owned()];
    globs.extend(build_input_globs());
    // The model a sync writes, and the configuration.
    globs.extend(["**/.vlie/project.json", "**/.vlie.toml"].map(str::to_owned));
    let configs = configs
        .iter()
        .filter(|file| needs_config_watch(file, roots))
        .filter_map(|file| path_watcher(file, relative && !roots.is_empty()));
    if !relative || roots.is_empty() {
        return globs
            .iter()
            .map(|glob| json!({"globPattern": glob}))
            .chain(configs)
            .collect();
    }
    roots
        .iter()
        .flat_map(|root| {
            let base = uri::from_path(root).0;
            globs
                .iter()
                .map(move |glob| json!({"globPattern": {"baseUri": base, "pattern": glob}}))
        })
        .chain(configs)
        .collect()
}
