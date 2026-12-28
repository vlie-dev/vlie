// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Deterministic xxHash3 build-file hashing for pre-answer staleness detection.
//!
//! Covers every build input read by Gradle and Maven sync (REQ-0678):
//! - every module's and every parent's `build.gradle`, `build.gradle.kts`, and
//!   `pom.xml`, at any depth;
//! - `settings.gradle*`, `gradle.properties`, version catalogs, and
//!   `gradle/wrapper/gradle-wrapper.properties`;
//! - `buildSrc/`, every included build's build and settings files, and every
//!   local script applied with `apply from:` / `apply(from = ...)`;
//! - `.mvn/maven.config` and `.mvn/extensions.xml`.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use regex_lite::Regex;
use rustc_hash::FxHashSet;
use walkdir::WalkDir;

use crate::trust::strip_verbatim_prefix;

use super::build_inputs::{BuildInputs, resolved};
use super::config::ProjectConfig;
use super::model_file::PROJECT_CONFIG_PATH;

/// Read buffer size when streaming build files into xxHash3.
const HASH_BUFFER_BYTES: usize = 8_192;

/// Compute deterministic 64-bit xxHash3 digests (`{:016x}`) for every build
/// file under `root` (and any referenced parent POM, included build, version
/// catalog, or `apply from:` script).
///
/// Keys are workspace-relative `/`-separated paths for files inside `root`, and
/// normalized canonical `/`-separated paths for files outside `root`.
pub fn collect_build_file_hashes(
    root: &Path,
    config: Option<&ProjectConfig>,
) -> BTreeMap<String, String> {
    collect_build_files(root, config).hashes
}

/// The digests [`collect_build_file_hashes`] computes, with the places a
/// change to them can come from.
pub(super) fn build_files_and_inputs(
    root: &Path,
    config: Option<&ProjectConfig>,
) -> (BTreeMap<String, String>, BuildInputs) {
    let collector = collect_build_files(root, config);
    (collector.hashes, collector.inputs)
}

/// The digests [`collect_build_file_hashes`] computes, with the canonical
/// path of each file hashed.
pub(super) fn hashed_build_files(
    root: &Path,
    config: Option<&ProjectConfig>,
) -> (BTreeMap<String, String>, FxHashSet<PathBuf>) {
    let collector = collect_build_files(root, config);
    (collector.hashes, collector.visited_files)
}

fn collect_build_files(root: &Path, config: Option<&ProjectConfig>) -> BuildFileCollector {
    let canonical_root = root
        .canonicalize()
        .map(|p| strip_verbatim_prefix(&p))
        .unwrap_or_else(|_| strip_verbatim_prefix(root));

    let is_bazel = config.and_then(|c| c.build_system.as_deref()) == Some("bazel")
        || crate::detector::has_bazel_workspace_marker(&canonical_root);
    let mut collector = BuildFileCollector::new(canonical_root, is_bazel);
    collector.expect_file(&collector.canonical_root.join(PROJECT_CONFIG_PATH));
    let root = collector.canonical_root.clone();
    collector.collect_tree(&root);
    collector.expect_file(&root.join(crate::config::CONFIG_FILE_NAME));
    if let Some(path) = crate::config::find_config_file(&root) {
        collector.expect_file(&path);
        if let Ok(settings) = crate::config::load_sync(&path) {
            if settings != crate::config::SyncSection::default() {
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
    collector
}

#[derive(Clone, Copy)]
enum InputOrigin {
    Discovered,
    ParentPom,
    AppliedScript,
}

struct BuildFileCollector {
    canonical_root: PathBuf,
    is_bazel: bool,
    hashes: BTreeMap<String, String>,
    visited_files: FxHashSet<PathBuf>,
    inputs: BuildInputs,
    visited_dirs: FxHashSet<PathBuf>,
    /// Each Gradle script scanned, with the root of the build it was read in.
    scanned_scripts: FxHashSet<(PathBuf, PathBuf)>,
    pending_build_dirs: Vec<PathBuf>,
    scanned_poms: FxHashSet<PathBuf>,
    pending_poms: Vec<PathBuf>,
    pending_gradle_scripts: Vec<(PathBuf, PathBuf)>,
    pending_settings: Vec<(PathBuf, PathBuf)>,
    /// Whether an included build's directory is walked for its build files.
    walks_trees: bool,
}

impl BuildFileCollector {
    fn new(canonical_root: PathBuf, is_bazel: bool) -> Self {
        Self {
            canonical_root,
            is_bazel,
            hashes: BTreeMap::new(),
            visited_files: FxHashSet::default(),
            inputs: BuildInputs::default(),
            visited_dirs: FxHashSet::default(),
            scanned_scripts: FxHashSet::default(),
            pending_build_dirs: Vec::new(),
            scanned_poms: FxHashSet::default(),
            pending_poms: Vec::new(),
            pending_gradle_scripts: Vec::new(),
            pending_settings: Vec::new(),
            walks_trees: true,
        }
    }

    /// Record that the collector looks at `path`, found or not.
    fn expect_file(&mut self, path: &Path) {
        self.inputs.add_file(resolved(path));
    }

    fn enqueue_build_dir(&mut self, dir: PathBuf) {
        if !self.walks_trees {
            return;
        }
        if dir.is_dir() {
            self.pending_build_dirs.push(dir);
        } else {
            self.expect_file(&dir);
        }
    }

    fn collect_tree(&mut self, build_root: &Path) {
        let Ok(canon_dir) = build_root.canonicalize().map(|p| strip_verbatim_prefix(&p)) else {
            return;
        };
        if !self.visited_dirs.insert(canon_dir.clone()) {
            return;
        }
        self.inputs.add_tree(canon_dir.clone());

        let is_bazel_tree =
            self.is_bazel || crate::detector::has_bazel_workspace_marker(&canon_dir);
        let walk = WalkDir::new(&canon_dir)
            .follow_links(false)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(|entry| {
                if entry.depth() == 0 {
                    return true;
                }
                if !entry.file_type().is_dir() {
                    return true;
                }
                let name = entry.file_name().to_string_lossy();
                let inside_buildsrc = is_inside_buildsrc(entry.path(), &canon_dir);
                !is_pruned_dir(&name, inside_buildsrc, is_bazel_tree)
                    && !crate::trust::has_vcs_root_marker(entry.path())
            });

        for entry in walk.filter_map(Result::ok) {
            if entry.file_type().is_dir() {
                continue;
            }
            let path = entry.path();
            if is_inside_buildsrc(path, &canon_dir) || is_tracked_build_file(path, &canon_dir) {
                self.record_file(path, &canon_dir);
            }
        }
    }

    fn inspect_module_dir(&mut self, dir: &Path) {
        if !dir.is_dir() {
            return;
        }
        let build_root = self.canonical_root.clone();
        for name in [
            "build.gradle",
            "build.gradle.kts",
            "pom.xml",
            "gradle.properties",
            "settings.gradle",
            "settings.gradle.kts",
            "BUILD",
            "BUILD.bazel",
            "MODULE.bazel",
            "WORKSPACE",
            "WORKSPACE.bazel",
        ] {
            let candidate = dir.join(name);
            self.expect_file(&candidate);
            if candidate.is_file() {
                self.record_file(&candidate, &build_root);
            }
        }
        let buildsrc = dir.join("buildSrc");
        if buildsrc.is_dir() {
            self.collect_buildsrc_tree(&buildsrc, &build_root);
        } else {
            self.expect_file(&buildsrc);
        }
    }

    fn collect_buildsrc_tree(&mut self, buildsrc_dir: &Path, build_root: &Path) {
        self.inputs.add_tree(resolved(buildsrc_dir));
        let walk = WalkDir::new(buildsrc_dir)
            .follow_links(false)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(|entry| {
                if entry.depth() == 0 || !entry.file_type().is_dir() {
                    return true;
                }
                let name = entry.file_name().to_string_lossy();
                !is_pruned_dir(&name, true, false)
            });
        for entry in walk.filter_map(Result::ok) {
            if !entry.file_type().is_dir() {
                self.record_file(entry.path(), build_root);
            }
        }
    }

    /// Record the semantic sync table, keeping the configuration path watched.
    fn record_sync_settings(&mut self, path: &Path, settings: &crate::config::SyncSection) {
        let canonical = resolved(path);
        self.inputs.add_file(path.to_path_buf());
        self.inputs.add_file(canonical.clone());
        if let Ok(bytes) = serde_json::to_vec(settings) {
            let digest = xxhash_rust::xxh3::xxh3_64(&bytes);
            self.hashes
                .insert(self.format_key(&canonical), format!("{digest:016x}"));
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

    /// Hash the script at `path`, which a script of the build at
    /// `build_root` applies, and queue what it leads to. Gradle evaluates an
    /// applied script in the applying build, so `$rootDir` inside it names
    /// `build_root`, whichever build's directory holds the file.
    fn record_applied(&mut self, path: &Path, build_root: &Path) {
        self.record(path, build_root, InputOrigin::AppliedScript);
    }

    fn record(&mut self, path: &Path, tree_root: &Path, origin: InputOrigin) {
        let Ok(canonical) = path.canonicalize().map(|p| strip_verbatim_prefix(&p)) else {
            return;
        };
        if !canonical.is_file() {
            return;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        // A link is an input under its own path too.
        self.inputs.add_file(path.to_path_buf());
        self.inputs.add_file(canonical.clone());
        if self.visited_files.insert(canonical.clone()) {
            let Ok(digest) = hash_file_xxh3(&canonical) else {
                return;
            };
            let key = self.format_key(&canonical);
            self.hashes.insert(key, digest);
        }
        // A parent can have any filename and may already be hashed as
        // another input. Follow its own parent once, even in a cycle.
        if matches!(origin, InputOrigin::ParentPom) || name == "pom.xml" {
            if self.scanned_poms.insert(canonical.clone()) {
                self.pending_poms.push(canonical);
            }
            return;
        }
        // One file is scanned once for each build it is read in: a script
        // two builds apply names different files by `$rootDir` in each.
        let build_root = match origin {
            InputOrigin::AppliedScript => tree_root.to_path_buf(),
            _ if is_gradle_script(name) || is_settings_gradle(name) => {
                owning_build_root(&canonical, tree_root)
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

    fn drain_worklists(&mut self) {
        loop {
            if let Some(dir) = self.pending_build_dirs.pop() {
                self.collect_tree(&dir);
                continue;
            }
            if let Some(pom) = self.pending_poms.pop() {
                self.follow_parent_pom(&pom);
                continue;
            }
            if let Some((settings_file, build_root)) = self.pending_settings.pop() {
                self.scan_settings_file(&settings_file, &build_root);
                continue;
            }
            if let Some((script_file, build_root)) = self.pending_gradle_scripts.pop() {
                self.scan_applied_scripts(&script_file, &build_root);
                continue;
            }
            break;
        }
    }

    fn follow_parent_pom(&mut self, pom_path: &Path) {
        let Ok(xml) = std::fs::read_to_string(pom_path) else {
            return;
        };
        let Ok(doc) = roxmltree::Document::parse(&xml) else {
            return;
        };
        let Some(parent_node) = doc
            .root_element()
            .children()
            .find(|n| n.has_tag_name("parent"))
        else {
            return;
        };
        let rel_path = match parent_node
            .children()
            .find(|n| n.has_tag_name("relativePath"))
        {
            Some(node) => {
                let text = node.text().unwrap_or_default().trim();
                if text.is_empty() {
                    return;
                }
                text.to_owned()
            }
            None => "../pom.xml".to_owned(),
        };
        let Some(pom_dir) = pom_path.parent() else {
            return;
        };
        let candidate = resolve_against(pom_dir, &rel_path);
        let parent_pom = if candidate.is_dir() {
            candidate.join("pom.xml")
        } else {
            candidate
        };
        self.expect_file(&parent_pom);
        if parent_pom.is_file() {
            let build_root = self.canonical_root.clone();
            self.record(&parent_pom, &build_root, InputOrigin::ParentPom);
            if let Some(parent_dir) = parent_pom.parent() {
                for mvn_cfg in [".mvn/maven.config", ".mvn/extensions.xml"] {
                    let candidate_cfg = parent_dir.join(mvn_cfg);
                    self.expect_file(&candidate_cfg);
                    if candidate_cfg.is_file() {
                        self.record_file(&candidate_cfg, &build_root);
                    }
                }
            }
        }
    }

    fn scan_settings_file(&mut self, settings_path: &Path, build_root: &Path) {
        let Ok(text) = std::fs::read_to_string(settings_path) else {
            return;
        };
        let Some(settings_dir) = settings_path.parent() else {
            return;
        };
        for included in extract_include_builds(&text) {
            if let Some(resolved) = resolve_gradle_path(&included, settings_dir, build_root, false)
            {
                self.enqueue_build_dir(resolved);
            }
        }
        for catalog in extract_version_catalogs(&text) {
            if let Some(file) = resolve_gradle_path(&catalog, settings_dir, build_root, false) {
                self.expect_file(&file);
                if file.is_file() {
                    self.record_file(&file, build_root);
                }
            }
        }
    }

    fn scan_applied_scripts(&mut self, script_path: &Path, build_root: &Path) {
        let Ok(text) = std::fs::read_to_string(script_path) else {
            return;
        };
        let Some(script_dir) = script_path.parent() else {
            return;
        };
        for (raw_path, from_root_project) in extract_apply_from(&text) {
            if let Some(file) =
                resolve_gradle_path(&raw_path, script_dir, build_root, from_root_project)
            {
                self.expect_file(&file);
                if file.is_file() {
                    self.record_applied(&file, build_root);
                }
            }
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

fn resolve_against(base: &Path, target: &str) -> PathBuf {
    let target_path = Path::new(target);
    // The filesystem resolves `..` relative to a link's destination. Leave
    // the path intact until the collector canonicalizes the input.
    base.join(target_path)
}

pub(super) fn is_pruned_dir(name: &str, inside_buildsrc: bool, is_bazel: bool) -> bool {
    if matches!(
        name,
        ".git"
            | ".gradle"
            | ".vlie"
            | ".idea"
            | ".kotlin"
            | "node_modules"
            | "bower_components"
            | "bazel-bin"
            | "bazel-out"
            | "bazel-testlogs"
            | "bazel-genfiles"
    ) {
        return true;
    }
    if is_bazel {
        return false;
    }
    if matches!(name, "target" | "out" | "build") {
        return true;
    }
    // Outside `buildSrc/`, skip `src/` so test-resource fixture builds are not
    // treated as workspace build files (explicit synced modules under `src/`
    // are still inspected via `inspect_module_dir`).
    !inside_buildsrc && name == "src"
}

pub(super) fn is_inside_buildsrc(path: &Path, build_root: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(build_root) else {
        return false;
    };
    rel.components()
        .any(|c| matches!(c, Component::Normal(seg) if seg == "buildSrc"))
}

/// The root of the Gradle build that owns the script at `script`, which
/// `$rootDir` names inside it: the nearest directory above the script, up to
/// `tree_root`, that holds a settings file or is a `buildSrc`, and
/// `tree_root` itself where none does.
fn owning_build_root(script: &Path, tree_root: &Path) -> PathBuf {
    let mut dir = script.parent();
    while let Some(current) = dir {
        if current == tree_root {
            break;
        }
        let is_build_root = current.file_name().is_some_and(|name| name == "buildSrc")
            || ["settings.gradle", "settings.gradle.kts"]
                .iter()
                .any(|settings| current.join(settings).is_file());
        if is_build_root {
            return current.to_path_buf();
        }
        dir = current.parent();
    }
    tree_root.to_path_buf()
}

fn is_settings_gradle(name: &str) -> bool {
    name == "settings.gradle" || name.starts_with("settings.gradle.")
}

fn is_gradle_script(name: &str) -> bool {
    name.ends_with(".gradle") || name.ends_with(".gradle.kts")
}

/// Whether the file at `relative`, a path inside a workspace, is by its place
/// and name an input whose digest a sync records: a build or settings script,
/// a POM, Gradle properties, a version catalog, the wrapper properties,
/// Maven's `.mvn` configuration, `.vlie.toml`, or any file of a `buildSrc` outside its
/// output directories. [`referenced_build_inputs`] finds the inputs that
/// other build files name.
pub fn is_build_input(relative: &Path) -> bool {
    if relative == Path::new(crate::config::CONFIG_FILE_NAME)
        || is_tracked_build_file(relative, Path::new(""))
    {
        return true;
    }
    let mut inside_buildsrc = false;
    let directories = relative.parent().into_iter().flat_map(Path::components);
    for directory in directories.filter_map(|part| part.as_os_str().to_str()) {
        if inside_buildsrc && is_pruned_dir(directory, true, false) {
            return false;
        }
        inside_buildsrc |= directory == "buildSrc";
    }
    inside_buildsrc
}

/// The inputs inside `root` that the Gradle scripts and POMs among
/// `build_files`, paths relative to `root`, lead to by naming them: declared
/// version catalogs, applied scripts and parent POMs, plus configured Gradle
/// init scripts. The result is relative
/// to `root` and also holds the files of `build_files` that were read. No
/// directory is walked.
pub fn referenced_build_inputs<'a>(
    root: &Path,
    build_files: impl IntoIterator<Item = &'a Path>,
) -> Vec<PathBuf> {
    let Ok(root) = root.canonicalize().map(|path| strip_verbatim_prefix(&path)) else {
        return Vec::new();
    };
    let mut collector = BuildFileCollector::new(root.clone(), false);
    collector.walks_trees = false;
    if let Ok(settings) = crate::config::load_sync_from(&root) {
        for script in settings.gradle.init_scripts {
            collector.record_file(&root.join(script), &root);
        }
    }
    for relative in build_files {
        let name = relative.file_name().and_then(|name| name.to_str());
        if name.is_some_and(|name| {
            name == "pom.xml" || is_gradle_script(name) || is_settings_gradle(name)
        }) {
            collector.record_file(&root.join(relative), &root);
        }
    }
    collector.drain_worklists();
    collector
        .visited_files
        .iter()
        .filter_map(|file| file.strip_prefix(&root).ok().map(Path::to_path_buf))
        .collect()
}

pub(super) fn is_tracked_build_file(path: &Path, build_root: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if matches!(
        name,
        "build.gradle"
            | "build.gradle.kts"
            | "pom.xml"
            | "gradle.properties"
            | "MODULE.bazel"
            | "MODULE.bazel.lock"
            | "WORKSPACE"
            | "WORKSPACE.bazel"
            | "BUILD"
            | "BUILD.bazel"
            | ".bazelrc"
            | ".bazelversion"
    ) || is_settings_gradle(name)
        || name.ends_with(".bzl")
    {
        return true;
    }

    let Ok(rel) = path.strip_prefix(build_root) else {
        return false;
    };
    let segments: Vec<&str> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(seg) => seg.to_str(),
            _ => None,
        })
        .collect();
    match segments.as_slice() {
        [.., "gradle", file] if file.ends_with(".versions.toml") => true,
        [.., "gradle", "wrapper", "gradle-wrapper.properties"] => true,
        [.., ".mvn", "maven.config" | "extensions.xml"] => true,
        _ => false,
    }
}

fn extract_include_builds(text: &str) -> Vec<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r#"\bincludeBuild\s*\(?\s*['"]([^'"]+)['"]"#)
            .expect("invariant: includeBuild regex is valid")
    });
    re.captures_iter(text)
        .filter_map(|cap| cap.get(1).map(|m| m.as_str().to_owned()))
        .collect()
}

fn extract_version_catalogs(text: &str) -> Vec<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r#"\bfrom\s*\(\s*files\s*\(\s*['"]([^'"]+)['"]"#)
            .expect("invariant: version catalog regex is valid")
    });
    re.captures_iter(text)
        .filter_map(|cap| cap.get(1).map(|m| m.as_str().to_owned()))
        .collect()
}

/// Extract `(path, from_root_project)` pairs from `apply from:` (Groovy) and
/// `apply(from = ...)` (Kotlin DSL) statements.
fn extract_apply_from(text: &str) -> Vec<(String, bool)> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(
            r#"\bapply\s*(?:\(\s*from\s*[:=]|from\s*:)\s*(rootProject\s*\.\s*file\s*\(\s*|file\s*\(\s*)?['"]([^'"]+)['"]"#,
        )
        .expect("invariant: apply-from regex is valid")
    });
    re.captures_iter(text)
        .filter_map(|cap| {
            let helper = cap.get(1).map(|m| m.as_str()).unwrap_or_default();
            let from_root = helper.starts_with("rootProject");
            let path = cap.get(2)?.as_str().to_owned();
            Some((path, from_root))
        })
        .collect()
}

fn resolve_gradle_path(
    raw: &str,
    script_dir: &Path,
    build_root: &Path,
    from_root_project: bool,
) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return None;
    }
    let (base, remainder) = if let Some(rest) = trimmed
        .strip_prefix("$rootDir/")
        .or_else(|| trimmed.strip_prefix("${rootDir}/"))
        .or_else(|| trimmed.strip_prefix("$rootProject.projectDir/"))
        .or_else(|| trimmed.strip_prefix("${rootProject.projectDir}/"))
    {
        (build_root, rest)
    } else if let Some(rest) = trimmed
        .strip_prefix("$projectDir/")
        .or_else(|| trimmed.strip_prefix("${projectDir}/"))
    {
        (script_dir, rest)
    } else if from_root_project {
        (build_root, trimmed)
    } else {
        (script_dir, trimmed)
    };
    if remainder.contains('$') {
        return None;
    }
    Some(resolve_against(base, remainder))
}

fn hash_file_xxh3(path: &Path) -> std::io::Result<String> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    let mut buffer = [0u8; HASH_BUFFER_BYTES];
    let mut hasher = xxhash_rust::xxh3::Xxh3::new();
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:016x}", hasher.digest()))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn write(root: &Path, rel: &str, content: &str) {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    #[test]
    fn collects_gradle_maven_buildsrc_included_catalogs_and_applied_scripts() {
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("workspace");
        let external_included = base.path().join("shared-build");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&external_included).unwrap();

        write(
            &root,
            "settings.gradle.kts",
            r#"
            rootProject.name = "demo"
            includeBuild("../shared-build")
            dependencyResolutionManagement {
                versionCatalogs {
                    create("custom") {
                        from(files("gradle/custom-deps.toml"))
                    }
                }
            }
            "#,
        );
        write(
            &root,
            "build.gradle.kts",
            r#"
            apply(from = "gradle/common.gradle.kts")
            apply(from = "https://example.com/remote.gradle")
            "#,
        );
        write(
            &root,
            "gradle/common.gradle.kts",
            r#"apply(from = "$rootDir/gradle/nested.gradle")"#,
        );
        write(&root, "gradle/nested.gradle", "// transitive script\n");
        write(&root, "gradle.properties", "org.gradle.jvmargs=-Xmx2g\n");
        write(&root, "gradle/libs.versions.toml", "[versions]\n");
        write(&root, "gradle/custom-deps.toml", "[libraries]\n");
        write(
            &root,
            "gradle/wrapper/gradle-wrapper.properties",
            "distributionUrl=https\\://example/gradle-8.10-bin.zip\n",
        );
        write(&root, "app/sub/build.gradle", "plugins { id 'java' }\n");
        write(
            &root,
            "buildSrc/build.gradle.kts",
            "plugins { `kotlin-dsl` }\n",
        );
        write(&root, "buildSrc/src/main/kotlin/Conv.kt", "class Conv\n");
        // Build outputs inside buildSrc must be excluded.
        write(&root, "buildSrc/build/tmp/noise.txt", "ignored\n");
        // Maven files and .mvn configs.
        write(
            &root,
            "pom.xml",
            "<project><parent><relativePath>../parent-pom.xml</relativePath></parent></project>",
        );
        write(
            base.path(),
            "parent-pom.xml",
            "<project><parent><relativePath>grandparent</relativePath></parent></project>",
        );
        write(
            base.path(),
            "grandparent/pom.xml",
            "<project><parent><relativePath>../parent-pom.xml</relativePath></parent></project>",
        );
        write(&root, ".mvn/maven.config", "-T 1C\n");
        write(&root, ".mvn/extensions.xml", "<extensions/>\n");
        // External included build files.
        write(
            &external_included,
            "settings.gradle",
            "rootProject.name = 'shared'\n",
        );
        write(
            &external_included,
            "build.gradle",
            "plugins { id 'java' }\n",
        );
        // Pruned directories must be excluded.
        write(&root, "target/pom.xml", "<project/>");
        write(&root, "build/build.gradle", "// output\n");
        write(&root, "src/test/resources/fixture/pom.xml", "<project/>");
        write(&root, "node_modules/pkg/build.gradle", "// js\n");

        let hashes = collect_build_file_hashes(&root, None);
        for expected in [
            "settings.gradle.kts",
            "build.gradle.kts",
            "gradle/common.gradle.kts",
            "gradle/nested.gradle",
            "gradle.properties",
            "gradle/libs.versions.toml",
            "gradle/custom-deps.toml",
            "gradle/wrapper/gradle-wrapper.properties",
            "app/sub/build.gradle",
            "buildSrc/build.gradle.kts",
            "buildSrc/src/main/kotlin/Conv.kt",
            "pom.xml",
            ".mvn/maven.config",
            ".mvn/extensions.xml",
        ] {
            assert!(
                hashes.contains_key(expected),
                "missing expected build file `{expected}` in {:?}",
                hashes.keys().collect::<Vec<_>>()
            );
            assert_eq!(hashes[expected].len(), 16, "expected 16-char hex xxHash3");
        }

        // External parent POM and external included build files are hashed too.
        assert!(hashes.keys().any(|k| k.ends_with("/parent-pom.xml")));
        assert!(hashes.keys().any(|k| k.ends_with("/grandparent/pom.xml")));
        assert!(
            hashes
                .keys()
                .any(|k| k.ends_with("/shared-build/settings.gradle"))
        );
        assert!(
            hashes
                .keys()
                .any(|k| k.ends_with("/shared-build/build.gradle"))
        );

        // Pruned outputs and fixture trees are excluded.
        for excluded in [
            "buildSrc/build/tmp/noise.txt",
            "target/pom.xml",
            "build/build.gradle",
            "src/test/resources/fixture/pom.xml",
            "node_modules/pkg/build.gradle",
        ] {
            assert!(
                !hashes.contains_key(excluded),
                "pruned file `{excluded}` must not be hashed"
            );
        }

        // Editing a tracked build file changes its xxHash3 digest.
        let before = hashes["build.gradle.kts"].clone();
        write(
            &root,
            "build.gradle.kts",
            "apply(from = \"gradle/common.gradle.kts\")\n// edit\n",
        );
        let after = collect_build_file_hashes(&root, None);
        assert_ne!(after["build.gradle.kts"], before);
    }

    #[cfg(unix)]
    #[test]
    fn linked_build_inputs_follow_the_filesystem_without_walking_linked_directories() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "shared/properties", "flag=true");
        symlink("shared/properties", root.join("gradle.properties")).unwrap();
        write(root, "build.gradle", "apply from: 'link/../extra.gradle'");
        fs::create_dir_all(root.join("shared/sub")).unwrap();
        symlink("shared/sub", root.join("link")).unwrap();
        write(root, "shared/extra.gradle", "// applied");
        write(root, "extra.gradle", "// unrelated");

        let hashes = collect_build_file_hashes(root, None);
        assert!(hashes.contains_key("shared/properties"), "{hashes:?}");
        assert!(hashes.contains_key("shared/extra.gradle"), "{hashes:?}");
        assert!(!hashes.contains_key("extra.gradle"), "{hashes:?}");
    }

    #[test]
    fn cyclic_apply_from_scripts_terminate_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "build.gradle", "apply from: 'a.gradle'\n");
        write(dir.path(), "a.gradle", "apply from: 'b.gradle'\n");
        write(dir.path(), "b.gradle", "apply from: 'a.gradle'\n");

        let hashes = collect_build_file_hashes(dir.path(), None);
        assert!(hashes.contains_key("build.gradle"));
        assert!(hashes.contains_key("a.gradle"));
        assert!(hashes.contains_key("b.gradle"));
    }

    #[test]
    fn unreferenced_nested_vcs_clone_is_pruned_from_outer_build_file_hashes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "settings.gradle.kts", "rootProject.name = \"app\"\n");
        write(root, "build.gradle.kts", "plugins { java }\n");

        let before = collect_build_file_hashes(root, None);

        // Clone an unreferenced Maven repository (with `.git` directory or
        // gitfile) inside the workspace: outer build-file hashes must not include it.
        write(root, "cloned-maven/.git/HEAD", "ref: refs/heads/main\n");
        write(root, "cloned-maven/pom.xml", "<project/>");
        write(root, "submodule-clone/.git", "gitdir: ../.git/modules/s\n");
        write(
            root,
            "submodule-clone/build.gradle.kts",
            "plugins { java }\n",
        );

        let after = collect_build_file_hashes(root, None);
        assert_eq!(after, before);
    }
}
