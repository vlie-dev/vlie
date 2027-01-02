// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Project model templates that sibling worktrees share, so a checkout whose
//! build files match a synced one gets its model without running its build
//! tool (REQ-6223).
//!
//! A template is a synced model that names its checkout nowhere, kept as
//! `<cache_root>/repos/<repo group>/models/<fingerprint>.json`. Its path
//! fields are relative to the root, and any other mention of the root is a
//! token. A checkout materializes it against its own root, and only when
//! everything the synced one had on disk, and the sync would not build
//! again, is there too. A build whose model depends on where its checkout is
//! leaves `<fingerprint>.checkout-dependent` beside it, which nothing
//! removes, so concurrent syncs can't replace the verdict with a model.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::capture_policy;
use super::config::ProjectConfig;
use super::fingerprint::{BuildFingerprint, Inputs};
use super::model_file::write_synced;
use super::options::{BuildTool, SyncError, SyncOptions};
use super::run::SyncLockGuard;
use vlie_project_model::wrapper::BuildSystem;
use vlie_sync_inputs::hashes::{BuildDiscoverySource, DiskBuildDiscoverySource};

/// What stands for the canonical checkout root in a template.
const ROOT_TOKEN: &str = "${vlie:root}";

/// What stands for the root as the sync was given it, where a link makes it
/// differ from the canonical one.
const GIVEN_ROOT_TOKEN: &str = "${vlie:given-root}";

/// What a template file holds for one fingerprint.
#[derive(Serialize, Deserialize)]
pub struct Template {
    /// The synced model, naming its checkout root nowhere.
    pub model: Value,
    /// What the synced checkout had on disk that the materializing one must
    /// have too, by path as the model's path fields spell it.
    pub required: BTreeMap<String, PathKind>,
    /// The `src/<set>/<language>` directories of the modules, which decide
    /// the conventional source roots a build reports.
    pub layout: BTreeSet<String>,
}

/// What a required path holds.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathKind {
    /// A file, such as an archive.
    File,
    /// A directory with a file somewhere in it.
    Directory,
}

impl PathKind {
    fn holds(self, source: &dyn BuildDiscoverySource, path: &Path) -> bool {
        match self {
            Self::File => source.is_file(path),
            Self::Directory => source.has_file_under(path),
        }
    }
}

/// The two spellings of one checkout root.
pub struct Roots {
    /// Canonical spelling of the checkout root.
    pub canonical: String,
    /// Alternative spelling supplied by the caller.
    pub given: Option<String>,
}

impl Roots {
    /// Resolve the canonical and caller-supplied root spellings.
    pub fn of(root: &Path) -> Option<Self> {
        Self::of_from(&DiskBuildDiscoverySource, root)
    }

    /// Resolve both root spellings through the supplied observations.
    pub fn of_from(source: &dyn BuildDiscoverySource, root: &Path) -> Option<Self> {
        let canonical = source.canonicalize(root).ok()?;
        let spelled = |path: &Path| {
            let text = path.to_str()?.trim_end_matches(['/', '\\']);
            (!text.is_empty()).then(|| text.to_owned())
        };
        let canonical = spelled(&canonical)?;
        let given = root
            .is_absolute()
            .then(|| spelled(root))
            .flatten()
            .filter(|given| *given != canonical);
        Some(Self { canonical, given })
    }

    /// The template spelling of the path field `path`: relative to the root
    /// where it is under it, with `GIVEN_ROOT_TOKEN` ahead where it spells
    /// the root as given, and unchanged where it is elsewhere. `None` for a
    /// path that is relative in the model, which [`Self::absolute`] would
    /// not give back.
    pub fn relative(&self, path: &str) -> Option<String> {
        let under = |root: &str| {
            let rest = path.strip_prefix(root)?;
            if rest.is_empty() {
                return Some("");
            }
            rest.strip_prefix(['/', '\\'])
        };
        if let Some(rest) = under(&self.canonical) {
            return Some(if rest.is_empty() { "." } else { rest }.to_owned());
        }
        if let Some(rest) = self.given.as_deref().and_then(under) {
            let separator = if rest.is_empty() { "" } else { "/" };
            return Some(format!("{GIVEN_ROOT_TOKEN}{separator}{rest}"));
        }
        Path::new(path).is_absolute().then(|| path.to_owned())
    }

    /// The path field `path` of an expanded template in this checkout.
    pub fn absolute(&self, path: &str) -> String {
        if Path::new(path).is_absolute() {
            path.to_owned()
        } else if path == "." {
            self.canonical.clone()
        } else {
            format!("{}{}{path}", self.canonical, std::path::MAIN_SEPARATOR)
        }
    }

    /// `text` with each path under the root spelled with a token.
    pub fn tokenize(&self, text: &str) -> String {
        let text = replace_path(text, &self.canonical, ROOT_TOKEN);
        match &self.given {
            Some(given) => replace_path(&text, given, GIVEN_ROOT_TOKEN),
            None => text,
        }
    }

    /// `text` with each token spelled as this checkout's root.
    pub fn expand(&self, text: &str) -> String {
        text.replace(ROOT_TOKEN, &self.canonical).replace(
            GIVEN_ROOT_TOKEN,
            self.given.as_ref().unwrap_or(&self.canonical),
        )
    }

    /// Whether `text` still names the root, at any position in it.
    pub fn names_root(&self, text: &str) -> bool {
        std::iter::once(&self.canonical)
            .chain(&self.given)
            .any(|root| {
                text.match_indices(root.as_str())
                    .any(|(at, _)| ends_name(&text[at + root.len()..]))
            })
    }

    /// Whether `path`, absolute or relative to the root, resolves inside the
    /// checkout: it has no parent component, and what exists of it lies under
    /// the root once links are followed.
    fn contains(&self, source: &dyn BuildDiscoverySource, path: &str) -> bool {
        let root = Path::new(&self.canonical);
        let full = root.join(path);
        if full.components().any(|c| c == Component::ParentDir) {
            return false;
        }
        for existing in full.ancestors() {
            match source.entry_no_follow(existing) {
                Ok(()) => {
                    return source
                        .canonicalize(existing)
                        .is_ok_and(|real| real.starts_with(root));
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(_) => return false,
            }
        }
        false
    }

    /// Whether every directory the build of `config` writes, its class
    /// outputs and generated sources, is inside the checkout.
    fn contains_writes(&self, source: &dyn BuildDiscoverySource, config: &ProjectConfig) -> bool {
        let generated = config
            .modules
            .iter()
            .flat_map(|m| &m.source_roots)
            .filter(|r| r.generated)
            .map(|r| r.path.as_str());
        let outputs = config
            .modules
            .iter()
            .flat_map(|m| &m.compilations)
            .flat_map(|c| {
                c.java_output
                    .iter()
                    .map(String::as_str)
                    .chain(c.other_outputs.iter().map(|o| o.path.as_str()))
            });
        generated
            .chain(outputs)
            .all(|path| self.contains(source, path))
    }
}

/// Whether a path name ends where `rest` begins, as before a separator of
/// paths or of the lists and options that hold them.
fn ends_name(rest: &str) -> bool {
    rest.chars().next().is_none_or(|c| {
        matches!(c, '/' | '\\' | ':' | ';' | ',' | '=' | '"' | '\'') || c.is_whitespace()
    })
}

/// `text` with `token` in place of each occurrence of `root` that begins a
/// path, alone or as the value of an option.
fn replace_path(text: &str, root: &str, token: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for (at, _) in text.match_indices(root) {
        let begins = text[..at]
            .chars()
            .next_back()
            .is_none_or(|c| matches!(c, ':' | ';' | ',' | '=' | '"' | '\'') || c.is_whitespace());
        if begins && ends_name(&text[at + root.len()..]) {
            out.push_str(&text[copied..at]);
            out.push_str(token);
            copied = at + root.len();
        }
    }
    out.push_str(&text[copied..]);
    out
}

/// Apply `edit` to every string of `value`, and return whether `keep` holds
/// for every string and key after it.
fn rewrite(value: &mut Value, edit: impl Fn(&str) -> String, keep: impl Fn(&str) -> bool) -> bool {
    let mut kept = true;
    let mut pending = vec![value];
    while let Some(value) = pending.pop() {
        match value {
            Value::String(text) => {
                *text = edit(text);
                kept &= keep(text);
            }
            Value::Array(items) => pending.extend(items),
            Value::Object(fields) => {
                for (key, field) in fields {
                    kept &= keep(key);
                    pending.push(field);
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
    kept
}

/// Atomic storage of model template files and checkout-dependent markers.
pub trait TemplateCacheSource {
    /// Whether a checkout-dependent cache marker exists.
    fn marker_present(&self, path: &Path) -> bool;
    /// Read a regular template file.
    ///
    /// # Errors
    /// Returns an I/O error when the file cannot be read.
    fn read_regular(&self, path: &Path) -> io::Result<Vec<u8>>;
    /// Atomically replace a template file.
    ///
    /// # Errors
    /// Returns an I/O error when atomic replacement fails.
    fn replace(&self, path: &Path, contents: &[u8]) -> io::Result<()>;
    /// Remove the template if present.
    fn remove(&self, path: &Path);
}

/// The filesystem-backed template cache.
pub struct DiskTemplateCache;

impl TemplateCacheSource for DiskTemplateCache {
    fn marker_present(&self, path: &Path) -> bool {
        !matches!(std::fs::symlink_metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound)
    }

    fn read_regular(&self, path: &Path) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        vlie_runtime::filesystem::open_read_no_follow(path)?.read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    fn replace(&self, path: &Path, contents: &[u8]) -> io::Result<()> {
        vlie_runtime::fs::write_atomic(path, |file| file.write_all(contents))
    }

    fn remove(&self, path: &Path) {
        let _ = std::fs::remove_file(path);
    }
}

/// Where the repository that holds `root` keeps what names `fingerprint`.
pub struct Entry {
    model: PathBuf,
    checkout_dependent: PathBuf,
}

impl Entry {
    pub fn of(root: &Path, options: &SyncOptions, fingerprint: BuildFingerprint) -> Self {
        let dir = vlie_project_model::repo_group_id(root)
            .cache_dir(&options.cache_root())
            .join("models");
        Self::at(&dir, fingerprint)
    }

    /// Locate an entry in the repository's model cache directory.
    pub fn at(dir: &Path, fingerprint: BuildFingerprint) -> Self {
        let name = fingerprint.to_hex();
        Self {
            model: dir.join(format!("{name}.json")),
            checkout_dependent: dir.join(format!("{name}.checkout-dependent")),
        }
    }

    /// The template of the fingerprint, unless its build depends on the
    /// checkout.
    pub fn read(&self) -> Option<Template> {
        self.read_from(&DiskTemplateCache)
    }

    /// Read a template through the supplied cache adapter.
    pub fn read_from(&self, source: &dyn TemplateCacheSource) -> Option<Template> {
        if source.marker_present(&self.checkout_dependent) {
            return None;
        }
        let template = serde_json::from_slice(&source.read_regular(&self.model).ok()?).ok()?;
        (!source.marker_present(&self.checkout_dependent)).then_some(template)
    }

    /// Keep `template`, or for `None` that the build depends on its checkout.
    ///
    /// # Errors
    /// Returns an I/O error when serialization or cache publication fails.
    pub fn write(&self, template: Option<&Template>) -> io::Result<()> {
        self.write_from(&DiskTemplateCache, template)
    }

    /// Publish an entry through the supplied cache adapter.
    ///
    /// # Errors
    /// Returns an I/O error when serialization or cache publication fails.
    pub fn write_from(
        &self,
        source: &dyn TemplateCacheSource,
        template: Option<&Template>,
    ) -> io::Result<()> {
        let Some(template) = template else {
            source.replace(&self.checkout_dependent, &[])?;
            source.remove(&self.model);
            return Ok(());
        };
        let contents = serde_json::to_vec(template).map_err(io::Error::from)?;
        source.replace(&self.model, &contents)
    }
}

fn build_tool(build_system: BuildSystem) -> Option<BuildTool> {
    match build_system {
        BuildSystem::Gradle => Some(BuildTool::Gradle),
        BuildSystem::Maven => Some(BuildTool::Maven),
        BuildSystem::Bazel => Some(BuildTool::Bazel),
        BuildSystem::Unknown => None,
    }
}

/// The inputs a sync of `root` begins with, to [`store`] its model under.
/// `None` costs only the reuse.
pub fn inputs(root: &Path, build_system: BuildSystem, options: &SyncOptions) -> Option<Inputs> {
    Inputs::gather(root, build_tool(build_system)?, options).ok()
}

/// Store the model a sync of `root` published as the template of `inputs`,
/// read before the sync's build ran. An incomplete model, and one whose
/// inputs changed during the sync, is not stored. A template that can't be
/// written costs only the reuse.
pub fn store(root: &Path, options: &SyncOptions, inputs: &Inputs, config: &ProjectConfig) {
    if !config.is_complete() || !inputs.held_by(root, options, config) {
        return;
    }
    let Some(roots) = Roots::of(root) else {
        return;
    };
    let template = template_of(root, &roots, config);
    let entry = Entry::of(root, options, inputs.fingerprint());
    if let Err(error) = entry.write(template.as_ref()) {
        tracing::warn!(path = %entry.model.display(), %error, "couldn't store the model template");
    }
}

/// The template of `config`, the model of `root`; `None` when the model
/// depends on where the checkout is.
pub fn template_of(root: &Path, roots: &Roots, config: &ProjectConfig) -> Option<Template> {
    template_of_from(&DiskBuildDiscoverySource, root, roots, config)
}

/// Construct a template using the supplied path, source-layout and archive observations.
pub fn template_of_from(
    source: &dyn BuildDiscoverySource,
    root: &Path,
    roots: &Roots,
    config: &ProjectConfig,
) -> Option<Template> {
    let mut portable = config.clone();
    // The working set is this checkout's user's, not the build's.
    portable.working_set.clear();
    portable.relativize_sources_from(root, |path| source.resolved(path));
    if !roots.contains_writes(source, &portable) {
        return None;
    }
    let required = required_on_disk(source, roots, &portable)
        .into_iter()
        .map(|(path, kind)| Some((roots.relative(&path)?, kind)))
        .collect::<Option<_>>()?;
    for path in portable.path_fields_mut() {
        *path = roots.relative(path)?;
    }
    let mut model = serde_json::to_value(&portable).ok()?;
    let independent = rewrite(
        &mut model,
        |text| roots.tokenize(text),
        |text| !roots.names_root(text),
    );
    independent.then(|| Template {
        model,
        required,
        layout: source_layout(source, root, config),
    })
}

/// The paths the model reads that a sync leaves on disk and `roots` has:
/// source roots, dependency archives, the class directories of compilers
/// Vlie doesn't analyze and toolchain homes. The class directories of javac
/// and kotlinc are left out, because Vlie reads their sources instead.
fn required_on_disk(
    source: &dyn BuildDiscoverySource,
    roots: &Roots,
    config: &ProjectConfig,
) -> Vec<(String, PathKind)> {
    let compilations = || config.modules.iter().flat_map(|m| &m.compilations);
    let analyzed: BTreeSet<&str> = compilations()
        .flat_map(|c| {
            c.java_output.iter().map(String::as_str).chain(
                c.other_outputs
                    .iter()
                    .filter(|o| o.analyzed_from_source())
                    .map(|o| o.path.as_str()),
            )
        })
        .collect();
    let directories = config
        .modules
        .iter()
        .flat_map(|m| &m.source_roots)
        .map(|r| r.path.as_str())
        .chain(
            compilations()
                .flat_map(|c| &c.other_outputs)
                .filter(|o| !o.analyzed_from_source())
                .map(|o| o.path.as_str()),
        )
        .chain(compilations().filter_map(|c| c.java_home.as_deref()))
        .map(|path| (path, PathKind::Directory));
    let archives = config
        .jar_pool
        .iter()
        .chain(config.modules.iter().flat_map(|m| &m.dependencies))
        .map(|d| d.path.as_str())
        .filter(|path| !analyzed.contains(path))
        .map(|path| {
            // A class directory on the classpath is listed as an archive is.
            let kind = if source.is_directory(&Path::new(&roots.canonical).join(path)) {
                PathKind::Directory
            } else {
                PathKind::File
            };
            (path, kind)
        });
    directories
        .chain(archives)
        .map(|(path, kind)| (roots.absolute(path), kind))
        .filter(|(path, kind)| kind.holds(source, Path::new(path)))
        .collect()
}

/// The `src/<set>/<language>` directories of the root and of each module,
/// relative to `root`.
fn source_layout(
    source: &dyn BuildDiscoverySource,
    root: &Path,
    config: &ProjectConfig,
) -> BTreeSet<String> {
    let subdirectories = |dir: PathBuf| {
        source
            .entries(&dir)
            .into_iter()
            .filter(|path| source.is_directory(path))
    };
    let canonical = source.canonicalize(root);
    let modules = config.modules.iter().filter_map(|m| m.path.as_deref());
    std::iter::once(".")
        .chain(modules)
        .flat_map(|module| subdirectories(root.join(module).join("src")))
        .flat_map(subdirectories)
        .filter_map(|dir| {
            let relative = dir.strip_prefix(root).ok().or_else(|| {
                let canonical = canonical.as_ref().ok()?;
                dir.strip_prefix(canonical).ok()
            })?;
            Some(
                relative
                    .components()
                    .filter(|c| !matches!(c, Component::CurDir))
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/"),
            )
        })
        .collect()
}

/// Publish the model of `root` from the template a sync of the same build
/// files stored, without running a build tool, while `_sync_lock` is held.
/// `None`, with no model written, when there is no template or this checkout
/// can't take it, so the caller syncs.
///
/// # Errors
///
/// [`SyncError::Cancelled`] and what JDK discovery gives.
pub fn reuse(
    _sync_lock: &SyncLockGuard,
    root: &Path,
    options: &SyncOptions,
    build_system: BuildSystem,
) -> Result<Option<ProjectConfig>, SyncError> {
    options.check_cancelled()?;
    let Some(tool) = build_tool(build_system) else {
        return Ok(None);
    };
    let fingerprint = Inputs::gather(root, tool, options)?.fingerprint();
    let entry = Entry::of(root, options, fingerprint);
    let Some(config) = entry.read().and_then(|t| materialize(root, t)) else {
        return Ok(None);
    };
    options.check_cancelled()?;
    // Removed first: a model must never be read with another's diagnostics.
    let published = capture_policy::forget(root)
        .map_err(SyncError::IoError)
        .and_then(|()| write_synced(root, config));
    match published {
        Ok(config) => {
            // A failure recorded here is of a build this model stands for.
            super::run::remove_run(root);
            options.report_info("Reused the project model of the same build files; no build ran.");
            Ok(Some(config))
        }
        Err(error) => {
            tracing::warn!(path = %entry.model.display(), %error, "couldn't use the model template");
            Ok(None)
        }
    }
}

/// `template` against the checkout at `root`, or `None` when the checkout
/// lacks something the model needs.
pub fn materialize(root: &Path, template: Template) -> Option<ProjectConfig> {
    materialize_from(&DiskBuildDiscoverySource, root, template, || {
        jiff::Timestamp::now().to_string()
    })
}

/// Materialize a template through supplied build observations and clock.
pub fn materialize_from(
    source: &dyn BuildDiscoverySource,
    root: &Path,
    template: Template,
    now: impl FnOnce() -> String,
) -> Option<ProjectConfig> {
    let roots = Roots::of_from(source, root)?;
    let held = template.required.iter().all(|(path, kind)| {
        let path = roots.absolute(&roots.expand(path));
        kind.holds(source, Path::new(&path))
    });
    if !held {
        return None;
    }
    let mut model = template.model;
    rewrite(&mut model, |text| roots.expand(text), |_| true);
    let mut config: ProjectConfig = serde_json::from_value(model).ok()?;
    for path in config.path_fields_mut() {
        *path = roots.absolute(path);
    }
    // The build files the model names, beyond those the fingerprint covers.
    if vlie_sync_inputs::freshness::check_model_from(source, root, Some(&config)).0
        != vlie_sync_inputs::Freshness::Current
        || source_layout(source, root, &config) != template.layout
        || !roots.contains_writes(source, &config)
    {
        return None;
    }
    if config.synced_at.is_some() {
        config.synced_at = Some(now());
    }
    Some(config)
}
