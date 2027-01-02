// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP native file watch lifecycle, path coverage, and registration planning.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A client registers watchers again only for places they do not cover yet. | incremental recomputation | REQ-9950 | `tests/crates/vlie-lsp-watch-tests/tests/it/registration.rs::watch_coverage_is_replaced_only_for_new_places` |
//! | Superseded client watch acknowledgments keep native coverage until the current revision is installed. | concurrency or cancellation | REQ-9862 | `tests/crates/vlie-lsp-watch-tests/tests/it/registration.rs::watch_coverage_superseded_acknowledgment_keeps_native` |
//! | Files a sync reads are told apart from sources by name. | a pure data structure or algorithm | REQ-1132 | `tests/crates/vlie-lsp-watch-tests/tests/it/paths.rs::conventional_inputs_are_told_apart_from_sources` |
//! | A watch target keeps the names that do not exist below the deepest directory that does. | a pure data structure or algorithm | REQ-9950 | `tests/crates/vlie-lsp-watch-tests/tests/it/paths.rs::a_target_keeps_the_names_that_do_not_exist` |
//! | A watch target resolves directory symlinks left-to-right before folding parent traversal. | a pure data structure or algorithm | REQ-9950 | `tests/crates/vlie-lsp-watch-tests/tests/it/paths.rs::a_target_resolves_symlink_before_parent_dir_traversal` |
//! | Client watchers cover every named build input of a folder and of an external build. | configuration, project-model or command-line parsing | REQ-1132 | `tests/crates/vlie-lsp-watch-tests/tests/it/inputs.rs::client_watchers_cover_every_named_build_input` |
//! | Patterns of a folder count below it and not for its own path. | configuration, project-model or command-line parsing | REQ-1132 | `tests/crates/vlie-lsp-watch-tests/tests/it/inputs.rs::a_plugin_project_of_a_folder_in_a_build_source_directory_is_watched` |
//! | A folder covers every project configuration it can inherit. | configuration, project-model or command-line parsing | REQ-9950 | `tests/crates/vlie-lsp-watch-tests/tests/it/config.rs::a_folder_covers_every_configuration_it_can_inherit` |
//! | A folder below a store directory is watched as any other. | configuration, project-model or command-line parsing | REQ-9862 | `tests/crates/vlie-lsp-watch-tests/tests/it/config.rs::a_folder_below_a_store_directory_is_watched` |
//! | Native deletion events for removed dot-named and external-import directories survive filtering. | configuration, project-model or command-line parsing | REQ-9862 | `tests/crates/vlie-lsp-watch-tests/tests/it/config.rs::deleted_dot_named_and_external_import_directories_survive_native_filtering` |
//! | An imported configuration gets a watcher only where no name pattern covers it. | configuration, project-model or command-line parsing | REQ-1497 | `tests/crates/vlie-lsp-watch-tests/tests/it/watchers.rs::an_imported_file_is_watched_where_no_name_pattern_covers_it` |
//! | Native targets are the trees and the files outside them. | a pure data structure or algorithm | REQ-1132 | `tests/crates/vlie-lsp-watch-tests/tests/it/watchers.rs::native_targets_are_trees_and_the_files_outside_them` |
//! | A full buffer of changes records loss. | a pure data structure or algorithm | REQ-8633 | `tests/crates/vlie-lsp-watch-tests/tests/it/session_watch.rs::watch_coverage_full_buffer_preserves_loss` |
//! | A batch of an earlier watch generation never reaches the database. | concurrency or cancellation | REQ-9862 | `tests/crates/vlie-lsp-watch-tests/tests/it/session_watch.rs::a_batch_of_another_generation_is_dropped` |
//! | The native watcher reports before the scanner starts. | concurrency or cancellation | REQ-8633 | `tests/crates/vlie-lsp-watch-tests/tests/it/native.rs::the_watcher_reports_before_the_scanner_starts` |
//! | A folder that cannot be watched is logged. | an error path that no source file can reach | REQ-9822 | `tests/crates/vlie-lsp-watch-tests/tests/it/native.rs::a_folder_that_cannot_be_watched_is_logged` |
//! | A confirmed client registration retires the native watcher. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-9862 | `tests/crates/vlie-lsp-watch-tests/tests/it/registration.rs::a_confirmed_registration_retires_the_native_watcher` |
//! | A rejected removal retains the confirmed registration and native coverage. | concurrency or cancellation | REQ-9862 | `tests/crates/vlie-lsp-watch-tests/tests/it/registration.rs::watch_coverage_rejected_removal_retains_confirmed_revision` |
//! | An answer that arrives after a reload is removed before the new registration. | concurrency or cancellation | REQ-9862 | `tests/crates/vlie-lsp-watch-tests/tests/it/registration.rs::an_answer_after_a_reload_is_removed_first` |
//! | The departure of the watching connection releases its coverage. | concurrency or cancellation | REQ-9862 | `tests/crates/vlie-lsp-watch-tests/tests/it/registration.rs::the_watch_passes_on_when_its_owner_leaves` |
//! | The background scanner reports the sources the workspace lacks. | concurrency or cancellation | REQ-1095 | `tests/crates/vlie-lsp-watch-tests/tests/it/scanner.rs::the_scanner_reports_sources_the_workspace_does_not_hold` |
//! | A changed trust decision wakes the main loop. | concurrency or cancellation | REQ-0792 | `tests/crates/vlie-lsp-watch-tests/tests/it/scanner.rs::a_changed_trust_decision_wakes_the_main_loop` |

pub mod session_watch;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use vlie_lsp_protocol::uri;
use vlie_sync_dispatch::BuildInputs;
use vlie_vfs::{ChangeKind, Vfs};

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

/// Resolves path components left-to-right through existing directory symlinks
/// before folding `.` and `..` or appending missing trailing segments, keeping
/// final non-directory file symlinks intact so missing or symlinked target
/// files compare and watch consistently.
pub fn canonical_target_path(path: &Path) -> PathBuf {
    Vfs::canonical_target_path(path)
}

/// Whether the server's watcher passes on an event at `path` with `kind`,
/// which is at `relative` in its folder: a source, a build file, the
/// configuration, or a directory, which may hold sources; never the server's
/// own store, which it writes itself. A folder can lie in a directory of those
/// names. On deletion, dot-named directories are already absent from disk and
/// cannot be told apart from files via `path.is_dir()`, so deletions outside
/// `.git` and `.vlie` pass through.
fn watched_by_server(path: &Path, relative: &Path, kind: ChangeKind) -> bool {
    if is_published_model(relative) {
        return true;
    }
    if relative
        .components()
        .any(|c| matches!(c.as_os_str().to_str(), Some(".git" | ".vlie")))
    {
        return false;
    }
    is_watched_by_name(relative)
        || relative.extension().is_none()
        || path.is_dir()
        || kind == ChangeKind::Deleted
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

/// Whether `named` accepts `path` as the patterns of one of `roots` read it:
/// below the folder, whatever the directories above it are called.
fn in_a_folder(roots: &[PathBuf], path: &Path, named: impl Fn(&Path) -> bool) -> bool {
    roots
        .iter()
        .any(|root| path.strip_prefix(root).is_ok_and(&named))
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
            .filter(|path| !in_a_folder(&roots, path, is_conventional_input))
            .map(Path::to_path_buf)
            .collect();
        let targets = inputs
            .iter()
            .flat_map(|inputs| inputs.files())
            .filter(|path| !in_a_folder(&roots, path, is_watched_by_name))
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
    /// paths to select only the external configurations actually covered,
    /// preserving `ChangeKind::Deleted` events on removed dot-named and
    /// external-import ancestor directories.
    pub fn covers_native_event(&self, roots: &[PathBuf], path: &Path, kind: ChangeKind) -> bool {
        let watched = |path: &Path| {
            in_a_folder(roots, path, |relative| {
                watched_by_server(path, relative, kind) || self.covers_extension_by_name(path)
            })
        };
        if watched(path) {
            return true;
        }
        if self.files.is_empty()
            && self.project_files.is_empty()
            && self.baseline_files.is_empty()
            && roots.iter().any(|root| path.starts_with(root))
        {
            return false;
        }
        let target = canonical_target_path(path);
        let canonical = Vfs::canonical_path(path);
        watched(&target)
            || watched(&canonical)
            || self.files.contains(&target)
            || self.files.contains(&canonical)
            || self.project_files.contains(path)
            || self.project_files.contains(&target)
            || self.project_files.contains(&canonical)
            || self.project_watch_targets.contains(&target)
            || self.project_watch_targets.contains(&canonical)
            || self.covers_baseline(path)
            || self.covers_extension_ancestor(&target)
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
