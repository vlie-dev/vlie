// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Deterministic xxHash3 build-file hashing for pre-answer staleness detection.
//!
//! Covers every build input that a Gradle, Maven or Bazel sync reads and that
//! is found without running the build tool (REQ-0678):
//! - the files with a name a tool reads, such as build scripts, POMs,
//!   lockfiles, version catalogs and wrapper properties, at any depth
//!   (`names`);
//! - every file of `buildSrc/`, and of the plugin projects of the builds that
//!   the workspace includes, except outputs;
//! - the files those name: parent POMs and modules, included builds, applied
//!   scripts, declared catalogs, Maven settings and imported Bazel options
//!   (`references`);
//! - the `[sync]` settings of `.vlie.toml` and the init scripts they name.

mod names;
pub mod references;
mod source;

pub use source::{BuildDiscoverySource, DiskBuildDiscoverySource};

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use rustc_hash::FxHashSet;

use vlie_project_model::trust::strip_verbatim_prefix;

use super::build_inputs::BuildInputs;
use super::input_hash::BuildInput;
use vlie_project_model::model::ProjectConfig;
use vlie_project_model::model_file::PROJECT_CONFIG_PATH;

pub use names::is_build_input;
pub(crate) use names::{BUILD_INPUT_PATTERNS, Place};
use names::{is_gradle_script, is_named_input, is_settings_gradle, module_files};
use references::maven_option_files;
use references::{NamedPoms, is_known_path, pom_at, resolve_against, resolve_gradle_path};
pub use references::{element_text, maven_base_from, parse_xml};

/// Compute deterministic 64-bit xxHash3 digests (`{:016x}`) for every build
/// file under `root` (and any referenced parent POM, included build, version
/// catalog, or applied script).
///
/// Keys are workspace-relative `/`-separated paths for files inside `root`, and
/// normalized canonical `/`-separated paths for files outside `root`.
pub fn collect_build_file_hashes(
    root: &Path,
    config: Option<&ProjectConfig>,
) -> BTreeMap<String, String> {
    digests(&collect_build_files(source::disk_source(), root, config).states)
}

/// What [`collect_build_file_hashes`] reads, with the inputs it finds and
/// can't hash, under the same keys.
pub fn collect_build_file_states(root: &Path, config: Option<&ProjectConfig>) -> BuildStates {
    collect_build_files(source::disk_source(), root, config).states
}

/// Each build input found, by its key.
pub type BuildStates = BTreeMap<String, BuildInput>;

/// Whether an input is there whose content nobody could read.
pub fn holds_unreadable(states: &BuildStates) -> bool {
    states
        .values()
        .any(|input| *input == BuildInput::Unreadable)
}

/// The digests of the inputs that were read.
pub fn digests(states: &BuildStates) -> BTreeMap<String, String> {
    states
        .iter()
        .filter_map(|(key, input)| match input {
            BuildInput::Regular(digest) => Some((key.clone(), digest.clone())),
            BuildInput::Missing | BuildInput::NotRegular | BuildInput::Unreadable => None,
        })
        .collect()
}

/// Discover build input states and watch paths using the supplied observations.
pub fn build_files_and_inputs_from(
    source: &dyn BuildDiscoverySource,
    root: &Path,
    config: Option<&ProjectConfig>,
) -> (BuildStates, BuildInputs) {
    let collector = collect_build_files(source, root, config);
    (collector.states, collector.inputs)
}

/// The digests [`collect_build_file_hashes`] computes, with the canonical
/// path of each file hashed.
pub(super) fn hashed_build_files(
    root: &Path,
    config: Option<&ProjectConfig>,
) -> (BuildStates, FxHashSet<PathBuf>) {
    let collector = collect_build_files(source::disk_source(), root, config);
    (collector.states, collector.visited_files)
}

fn collect_build_files<'a>(
    source: &'a dyn BuildDiscoverySource,
    root: &Path,
    config: Option<&ProjectConfig>,
) -> BuildFileCollector<'a> {
    let canonical_root = source
        .canonicalize(root)
        .unwrap_or_else(|_| strip_verbatim_prefix(root));

    let is_bazel = config.and_then(|c| c.build_system.as_deref()) == Some("bazel")
        || vlie_project_model::detector::bazel_workspace_marker_from(
            source.workspace(),
            &canonical_root,
        )
        .is_some();
    let mut collector = BuildFileCollector::new(source, canonical_root, is_bazel);
    collector.expect_file(&collector.canonical_root.join(PROJECT_CONFIG_PATH));
    let root = collector.canonical_root.clone();
    collector.collect_tree(&root);
    let mut found = None;
    let user = source.user_config_path();
    for candidate in
        vlie_project_model::config::config_candidates_from(source.workspace(), &root, user)
    {
        // A change to any of these can change which file is found.
        collector.expect_file(&candidate);
        if source.workspace().is_file(&candidate) {
            found = Some(candidate);
            break;
        }
        // Discovery passes over what isn't a file, such as a link to
        // itself, which is an input all the same.
        collector.record_file(&candidate, &root);
    }
    if let Some(path) = found {
        if let Ok(settings) = vlie_project_model::config::load_sync_with(source.workspace(), &path)
        {
            if settings != vlie_project_model::config::SyncSection::default() {
                collector.record_sync_settings(&path, &settings);
            }
            for script in settings.gradle.init_scripts {
                let script = root.join(script);
                collector.expect_file(&script);
                collector.record_file(&script, &root);
            }
        } else {
            collector.record_file(&path, &root);
        }
    }

    if let Some(cfg) = config {
        for module in &cfg.modules {
            if let Some(rel) = module.path.as_deref() {
                let dir = resolve_against(&collector.canonical_root, rel);
                collector.inspect_module_dir(&dir);
            }
        }
        for included in &cfg.included_builds {
            let dir = resolve_against(&collector.canonical_root, included);
            collector.enqueue_build_dir(dir);
        }
        // A removed file is an input still: it can come back.
        for key in cfg.build_files.iter().flat_map(BTreeMap::keys) {
            collector.expect_file(&collector.canonical_root.join(key));
        }
    }

    collector.drain_worklists();
    // Maven takes its project options from the nearest `.mvn` at or above the
    // directory it runs in, and from no other: a parent POM brings none. The
    // walk finds one inside the workspace.
    if let Some(base) = references::maven_base_with(&root, |path| source.is_directory(path))
        && base != root
        && collector.holds_pom()
    {
        collector.record_maven_options(base);
        collector.drain_worklists();
    }
    collector
}

/// How the collector came to a file, which decides what its text is read as.
#[derive(Copy, Clone)]
enum InputOrigin {
    /// By its place, so its name decides.
    Discovered,
    /// A Gradle script applies it.
    Applied,
    /// A file of its kind, or the option of a tool, names it.
    Linked(Linking),
}

/// The files outside Gradle whose text names other build files.
#[derive(Copy, Clone)]
enum Linking {
    Pom,
    MavenOptions,
    BazelOptions,
}

impl Linking {
    fn of(name: &str) -> Option<Self> {
        match name {
            "pom.xml" => Some(Self::Pom),
            "maven.config" => Some(Self::MavenOptions),
            ".bazelrc" => Some(Self::BazelOptions),
            _ => None,
        }
    }
}

struct BuildFileCollector<'a> {
    source: &'a dyn BuildDiscoverySource,
    canonical_root: PathBuf,
    is_bazel: bool,
    states: BuildStates,
    visited_files: FxHashSet<PathBuf>,
    inputs: BuildInputs,
    visited_dirs: FxHashSet<PathBuf>,
    /// The canonical roots of the builds that the workspace's build includes.
    included_roots: FxHashSet<PathBuf>,
    pending_build_dirs: Vec<PathBuf>,
    scanned_links: FxHashSet<PathBuf>,
    pending_links: Vec<(PathBuf, Linking)>,
    /// Each Gradle script scanned, with the root of the build it was read in.
    scanned_scripts: FxHashSet<(PathBuf, PathBuf)>,
    pending_gradle_scripts: Vec<(PathBuf, PathBuf)>,
    pending_settings: Vec<(PathBuf, PathBuf)>,
    /// Whether an included build's directory is walked for its build files.
    walks_trees: bool,
}

impl<'a> BuildFileCollector<'a> {
    fn new(source: &'a dyn BuildDiscoverySource, canonical_root: PathBuf, is_bazel: bool) -> Self {
        Self {
            source,
            canonical_root,
            is_bazel,
            states: BTreeMap::new(),
            visited_files: FxHashSet::default(),
            inputs: BuildInputs::default(),
            visited_dirs: FxHashSet::default(),
            included_roots: FxHashSet::default(),
            pending_build_dirs: Vec::new(),
            scanned_links: FxHashSet::default(),
            pending_links: Vec::new(),
            scanned_scripts: FxHashSet::default(),
            pending_gradle_scripts: Vec::new(),
            pending_settings: Vec::new(),
            walks_trees: true,
        }
    }

    /// Record that the collector looks at `path`, found or not.
    fn expect_file(&mut self, path: &Path) {
        self.inputs.add_file(self.source.resolved(path));
    }

    fn enqueue_build_dir(&mut self, dir: PathBuf) {
        if !self.walks_trees {
            return;
        }
        if self.source.is_directory(&dir) {
            self.included_roots.insert(self.source.resolved(&dir));
            self.pending_build_dirs.push(dir);
        } else {
            self.expect_file(&dir);
        }
    }

    fn collect_tree(&mut self, build_root: &Path) {
        let Ok(canon_dir) = self.source.canonicalize(build_root) else {
            return;
        };
        if !self.visited_dirs.insert(canon_dir.clone()) {
            return;
        }
        let bazel = self.is_bazel
            || vlie_project_model::detector::bazel_workspace_marker_from(
                self.source.workspace(),
                &canon_dir,
            )
            .is_some();
        self.walk(&canon_dir, Place::Build { bazel }, &canon_dir);
    }

    /// Record each input in `dir`, a directory at `place`, as a file of the
    /// build at `build_root`.
    fn walk(&mut self, dir: &Path, place: Place, build_root: &Path) {
        let source = self.source;
        self.inputs.add_tree(source.resolved(dir), place);
        source.walk(
            dir,
            &|path| {
                path.strip_prefix(dir).is_ok_and(|relative| {
                    place.enters_directory_with(path, relative, |path| source.has_vcs_marker(path))
                })
            },
            &mut |path| {
                if path
                    .strip_prefix(dir)
                    .is_ok_and(|relative| place.holds_input(relative))
                {
                    self.record_file(path, build_root);
                }
            },
        );
    }

    /// Record the inputs right in `dir`, a module the synced model names,
    /// wherever it is.
    fn inspect_module_dir(&mut self, dir: &Path) {
        if !self.source.is_directory(dir) {
            return;
        }
        let dir = self.source.resolved(dir);
        let build_root = self.canonical_root.clone();
        // No walk need reach the module, so nothing else says that a build
        // file can appear in it.
        for name in module_files(self.is_bazel) {
            self.inputs.add_file(dir.join(name));
        }
        for entry in self.source.entries(&dir) {
            if entry
                .file_name()
                .is_some_and(|name| is_named_input(Path::new(name)))
            {
                self.record_file(&entry, &build_root);
            }
        }
        self.walk_plugin_dir(&dir.join("buildSrc"), Place::BuildSrc, &build_root);
    }

    /// Record every input in `dir`, a directory at `place` with a build's own
    /// plugins. One that isn't there is a tree still: a watcher may report
    /// only the files that appear in it.
    fn walk_plugin_dir(&mut self, dir: &Path, place: Place, build_root: &Path) {
        if self.source.is_directory(dir) {
            self.walk(dir, place, build_root);
        } else {
            self.inputs.add_tree(self.source.resolved(dir), place);
        }
    }

    /// Whether a POM in the workspace is among the inputs.
    fn holds_pom(&self) -> bool {
        self.visited_files.iter().any(|file| {
            file.file_name().is_some_and(|name| name == "pom.xml")
                && file.starts_with(&self.canonical_root)
        })
    }

    /// Record the semantic sync table, keeping the configuration path watched.
    fn record_sync_settings(
        &mut self,
        path: &Path,
        settings: &vlie_project_model::config::SyncSection,
    ) {
        let canonical = self.source.resolved(path);
        self.inputs.add_file(path.to_path_buf());
        self.inputs.add_file(canonical.clone());
        if let Ok(bytes) = serde_json::to_vec(settings) {
            let digest = xxhash_rust::xxh3::xxh3_64(&bytes);
            let input = BuildInput::Regular(format!("{digest:016x}"));
            self.states.insert(self.format_key(&canonical), input);
            self.visited_files.insert(canonical);
        }
    }

    /// Hash the file at `path`, found by its place in the tree under
    /// `tree_root`, and queue what it leads to. A Gradle script is read in
    /// the context of the build that owns it, wherever the walk that found
    /// it started.
    fn record_file(&mut self, path: &Path, tree_root: &Path) {
        self.record(path, tree_root, InputOrigin::Discovered);
    }

    /// Hash the file at `path`, which another build file names, and queue what
    /// it leads to. One that isn't there is an input still: it can appear.
    fn record_named(&mut self, path: &Path, build_root: &Path, origin: InputOrigin) {
        self.expect_file(path);
        self.record(path, build_root, origin);
    }

    fn record(&mut self, path: &Path, tree_root: &Path, origin: InputOrigin) {
        let canonical = match self.source.canonicalize(path) {
            Ok(canonical) => canonical,
            Err(error)
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
            {
                return;
            }
            // Something is there, such as a link to itself.
            Err(_) => self.source.resolved(path),
        };
        if !self.visited_files.contains(&canonical) {
            let input = self.source.hash(&canonical);
            if input == BuildInput::Missing {
                return;
            }
            let read = matches!(input, BuildInput::Regular(_));
            self.states.insert(self.format_key(&canonical), input);
            if !read {
                // It names no other file, and a change to it still counts.
                self.inputs.add_file(path.to_path_buf());
                self.inputs.add_file(canonical);
                return;
            }
            self.visited_files.insert(canonical.clone());
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        // A link is an input under its own path too.
        self.inputs.add_file(path.to_path_buf());
        self.inputs.add_file(canonical.clone());
        // A POM can have any filename and may already be hashed as another
        // input. Follow what it names once, even in a cycle.
        let linking = match origin {
            InputOrigin::Linked(linking) => Some(linking),
            InputOrigin::Discovered => Linking::of(name),
            InputOrigin::Applied => None,
        };
        if let Some(linking) = linking {
            if self.scanned_links.insert(canonical.clone()) {
                self.pending_links.push((canonical, linking));
            }
            return;
        }
        // One file is scanned once for each build it is read in: a script
        // two builds apply names different files by `$rootDir` in each.
        // Gradle evaluates an applied script in the applying build, whichever
        // build's directory holds the file.
        let build_root = match origin {
            InputOrigin::Applied => tree_root.to_path_buf(),
            _ if is_gradle_script(name) || is_settings_gradle(name) => {
                owning_build_root(self.source, &canonical, tree_root)
            }
            _ => return,
        };
        if !self
            .scanned_scripts
            .insert((canonical.clone(), build_root.clone()))
        {
            return;
        }
        if is_settings_gradle(name) {
            self.pending_settings
                .push((canonical.clone(), build_root.clone()));
        }
        self.pending_gradle_scripts.push((canonical, build_root));
    }

    /// Follow what the recorded files name until nothing new turns up. The
    /// scripts come last, once the settings scripts have said which builds
    /// are included.
    fn drain_worklists(&mut self) {
        loop {
            if let Some(dir) = self.pending_build_dirs.pop() {
                self.collect_tree(&dir);
            } else if let Some((file, linking)) = self.pending_links.pop() {
                self.follow_links_of(&file, linking);
            } else if let Some((settings_file, build_root)) = self.pending_settings.pop() {
                self.scan_settings_file(&settings_file, &build_root);
            } else if let Some((script_file, build_root)) = self.pending_gradle_scripts.pop() {
                self.scan_script(&script_file, &build_root);
            } else {
                break;
            }
        }
    }

    fn follow_links_of(&mut self, file: &Path, linking: Linking) {
        let (Some(text), Some(dir)) = (self.source.read_text(file), file.parent()) else {
            return;
        };
        let root = self.canonical_root.clone();
        match linking {
            Linking::Pom => self.follow_pom(&NamedPoms::of(&text), dir),
            Linking::MavenOptions => {
                // Maven resolves them against the directory it runs in, the
                // root of the build whose `.mvn` this is, unless the file is
                // above the workspace.
                let base = dir
                    .parent()
                    .filter(|base| base.starts_with(&root))
                    .unwrap_or(&root);
                for (_, named) in maven_option_files(&text) {
                    if !is_known_path(named) {
                        continue;
                    }
                    let named = resolve_against(base, named);
                    self.record_named(&named, &root, InputOrigin::Discovered);
                }
            }
            Linking::BazelOptions => {
                for named in references::bazelrc_imports(&text) {
                    let named = resolve_against(&root, &named);
                    let origin = InputOrigin::Linked(Linking::BazelOptions);
                    self.record_named(&named, &root, origin);
                }
            }
        }
    }

    /// Record the parent and the modules that the POM in `dir` names.
    fn follow_pom(&mut self, named: &NamedPoms, dir: &Path) {
        let root = self.canonical_root.clone();
        let origin = InputOrigin::Linked(Linking::Pom);
        if let Some(parent) = &named.parent {
            self.record_named(
                &pom_at(dir, parent, |path| self.source.is_directory(path)),
                &root,
                origin,
            );
        }
        for module in &named.modules {
            self.record_named(
                &pom_at(dir, module, |path| self.source.is_directory(path)),
                &root,
                origin,
            );
        }
    }

    /// Record the files that Maven reads from the `.mvn` in `base`.
    fn record_maven_options(&mut self, base: &Path) {
        let root = self.canonical_root.clone();
        for file in BUILD_INPUT_PATTERNS
            .iter()
            .filter(|pattern| pattern.starts_with(".mvn/"))
        {
            self.record_named(&base.join(file), &root, InputOrigin::Discovered);
        }
    }

    fn scan_settings_file(&mut self, settings_path: &Path, build_root: &Path) {
        let (Some(text), Some(settings_dir)) =
            (self.source.read_text(settings_path), settings_path.parent())
        else {
            return;
        };
        for included in references::included_builds(&text) {
            if let Some(dir) = resolve_gradle_path(&included, settings_dir, build_root, false) {
                self.enqueue_build_dir(dir);
            }
        }
        for catalog in references::version_catalogs(&text) {
            if let Some(file) = resolve_gradle_path(&catalog, settings_dir, build_root, false) {
                self.record_named(&file, build_root, InputOrigin::Discovered);
            }
        }
    }

    fn scan_script(&mut self, script_path: &Path, build_root: &Path) {
        let (Some(text), Some(script_dir)) =
            (self.source.read_text(script_path), script_path.parent())
        else {
            return;
        };
        for (raw_path, from_root_project) in references::applied_scripts(&text) {
            if let Some(file) =
                resolve_gradle_path(&raw_path, script_dir, build_root, from_root_project)
            {
                self.record_named(&file, build_root, InputOrigin::Applied);
            }
        }
        // The including build runs the plugins this project compiles, so its
        // sources decide the model as those of `buildSrc` do.
        if self.included_roots.contains(build_root) && references::builds_plugins(&text) {
            let sources = script_dir.join("src/main");
            self.walk_plugin_dir(&sources, Place::PluginSources, build_root);
        }
    }

    fn format_key(&self, canonical_file: &Path) -> String {
        if let Ok(rel) = canonical_file.strip_prefix(&self.canonical_root) {
            slash_path(rel)
        } else {
            slash_path(canonical_file)
        }
    }
}

fn slash_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Normalize parent traversals for worktree comparisons. Resolve the parent
/// through the filesystem, retaining the final file name and paths that
/// already have no parent traversal so symlink aliases remain candidates.
fn normalize_reference_path<'a>(
    source: &dyn BuildDiscoverySource,
    path: &'a Path,
) -> Cow<'a, Path> {
    if !path.components().any(|part| part == Component::ParentDir) {
        return Cow::Borrowed(path);
    }
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
        return Cow::Owned(source.resolved(parent).join(name));
    }
    Cow::Owned(source.resolved(path))
}

/// The root of the Gradle build that owns the script at `script`, which
/// `$rootDir` names inside it: the nearest directory above the script, up to
/// `tree_root`, that holds a settings file or is a `buildSrc`, and
/// `tree_root` itself where none does.
fn owning_build_root(
    source: &dyn BuildDiscoverySource,
    script: &Path,
    tree_root: &Path,
) -> PathBuf {
    let mut dir = script.parent();
    while let Some(current) = dir {
        if current == tree_root {
            break;
        }
        let is_build_root = current.file_name().is_some_and(|name| name == "buildSrc")
            || ["settings.gradle", "settings.gradle.kts"]
                .iter()
                .any(|settings| source.is_file(&current.join(settings)));
        if is_build_root {
            return current.to_path_buf();
        }
        dir = current.parent();
    }
    tree_root.to_path_buf()
}

/// The inputs inside `root` that the Gradle scripts and POMs among
/// `build_files`, paths relative to `root`, lead to by naming them: declared
/// version catalogs, applied scripts, parent and module POMs, Maven settings
/// and imported Bazel options, plus configured Gradle init scripts, whether or
/// not they are there. The result is relative to `root` and also holds the
/// files of `build_files` that are there, one that can't be read included. It
/// is sorted and deduplicated after resolving parent traversals. No directory
/// is walked.
pub fn referenced_build_inputs<'a>(
    root: &Path,
    build_files: impl IntoIterator<Item = &'a Path>,
) -> Vec<PathBuf> {
    referenced_build_inputs_from(source::disk_source(), root, build_files)
}

/// Follow named references using the supplied build input observations.
pub fn referenced_build_inputs_from<'a>(
    source: &dyn BuildDiscoverySource,
    root: &Path,
    build_files: impl IntoIterator<Item = &'a Path>,
) -> Vec<PathBuf> {
    let Ok(root) = source.canonicalize(root) else {
        return Vec::new();
    };
    let mut collector = BuildFileCollector::new(source, root.clone(), false);
    collector.walks_trees = false;
    let config = vlie_project_model::config::find_config_file_from(
        source.workspace(),
        &root,
        source.user_config_path(),
    );
    if let Some(path) = config
        && let Ok(settings) = vlie_project_model::config::load_sync_with(source.workspace(), &path)
    {
        for script in settings.gradle.init_scripts {
            let script = root.join(script);
            collector.expect_file(&script);
            collector.record_file(&script, &root);
        }
    }
    for relative in build_files {
        let name = relative.file_name().and_then(|name| name.to_str());
        if name.is_some_and(|name| {
            Linking::of(name).is_some() || is_gradle_script(name) || is_settings_gradle(name)
        }) {
            collector.record_file(&root.join(relative), &root);
        }
    }
    collector.drain_worklists();
    let mut paths: Vec<_> = collector
        .inputs
        .files()
        .map(|path| normalize_reference_path(source, path))
        .filter_map(|file| file.strip_prefix(&root).ok().map(Path::to_path_buf))
        .collect();
    paths.sort();
    paths.dedup();
    paths
}
