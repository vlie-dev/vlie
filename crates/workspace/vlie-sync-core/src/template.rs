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
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::capture_policy;
use super::config::ProjectConfig;
use super::fingerprint::{BuildFingerprint, Inputs};
use super::model_file::write_synced;
use super::options::{BuildTool, SyncError, SyncOptions};
use super::run::SyncLockGuard;
use vlie_project_model::trust::strip_verbatim_prefix;
use vlie_project_model::wrapper::BuildSystem;

/// What stands for the canonical checkout root in a template.
const ROOT_TOKEN: &str = "${vlie:root}";

/// What stands for the root as the sync was given it, where a link makes it
/// differ from the canonical one.
const GIVEN_ROOT_TOKEN: &str = "${vlie:given-root}";

/// What a template file holds for one fingerprint.
#[derive(Serialize, Deserialize)]
struct Template {
    /// The synced model, naming its checkout root nowhere.
    model: Value,
    /// What the synced checkout had on disk that the materializing one must
    /// have too, by path as the model's path fields spell it.
    required: BTreeMap<String, PathKind>,
    /// The `src/<set>/<language>` directories of the modules, which decide
    /// the conventional source roots a build reports.
    layout: BTreeSet<String>,
}

/// What a required path holds.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum PathKind {
    /// A file, such as an archive.
    File,
    /// A directory with a file somewhere in it.
    Directory,
}

impl PathKind {
    fn holds(self, path: &Path) -> bool {
        match self {
            Self::File => path.is_file(),
            Self::Directory => {
                path.is_dir()
                    && walkdir::WalkDir::new(path)
                        .into_iter()
                        .filter_map(Result::ok)
                        .any(|entry| entry.path().is_file())
            }
        }
    }
}

/// The two spellings of one checkout root.
struct Roots {
    canonical: String,
    given: Option<String>,
}

impl Roots {
    fn of(root: &Path) -> Option<Self> {
        let canonical = root
            .canonicalize()
            .map(|p| strip_verbatim_prefix(&p))
            .ok()?;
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
    /// where it is under it, with [`GIVEN_ROOT_TOKEN`] ahead where it spells
    /// the root as given, and unchanged where it is elsewhere. `None` for a
    /// path that is relative in the model, which [`Self::absolute`] would
    /// not give back.
    fn relative(&self, path: &str) -> Option<String> {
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
    fn absolute(&self, path: &str) -> String {
        if Path::new(path).is_absolute() {
            path.to_owned()
        } else if path == "." {
            self.canonical.clone()
        } else {
            format!("{}{}{path}", self.canonical, std::path::MAIN_SEPARATOR)
        }
    }

    /// `text` with each path under the root spelled with a token.
    fn tokenize(&self, text: &str) -> String {
        let text = replace_path(text, &self.canonical, ROOT_TOKEN);
        match &self.given {
            Some(given) => replace_path(&text, given, GIVEN_ROOT_TOKEN),
            None => text,
        }
    }

    /// `text` with each token spelled as this checkout's root.
    fn expand(&self, text: &str) -> String {
        text.replace(ROOT_TOKEN, &self.canonical).replace(
            GIVEN_ROOT_TOKEN,
            self.given.as_ref().unwrap_or(&self.canonical),
        )
    }

    /// Whether `text` still names the root, at any position in it.
    fn names_root(&self, text: &str) -> bool {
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
    fn contains(&self, path: &str) -> bool {
        let root = Path::new(&self.canonical);
        let full = root.join(path);
        if full.components().any(|c| c == Component::ParentDir) {
            return false;
        }
        full.ancestors()
            .find(|ancestor| ancestor.symlink_metadata().is_ok())
            .is_some_and(|existing| {
                existing
                    .canonicalize()
                    .is_ok_and(|real| strip_verbatim_prefix(&real).starts_with(root))
            })
    }

    /// Whether every directory the build of `config` writes, its class
    /// outputs and generated sources, is inside the checkout.
    fn contains_writes(&self, config: &ProjectConfig) -> bool {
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
        generated.chain(outputs).all(|path| self.contains(path))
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

/// Where the repository that holds `root` keeps what names `fingerprint`.
struct Entry {
    model: PathBuf,
    checkout_dependent: PathBuf,
}

impl Entry {
    fn of(root: &Path, options: &SyncOptions, fingerprint: BuildFingerprint) -> Self {
        let dir = vlie_project_model::repo_group_id(root)
            .cache_dir(&options.cache_root())
            .join("models");
        let name = fingerprint.to_hex();
        Self {
            model: dir.join(format!("{name}.json")),
            checkout_dependent: dir.join(format!("{name}.checkout-dependent")),
        }
    }

    /// The template of the fingerprint, unless its build depends on the
    /// checkout.
    fn read(&self) -> Option<Template> {
        if self.checkout_dependent.exists() {
            return None;
        }
        serde_json::from_slice(&fs::read(&self.model).ok()?).ok()
    }

    /// Keep `template`, or for `None` that the build depends on its checkout.
    fn write(&self, template: Option<&Template>) -> std::io::Result<()> {
        let Some(template) = template else {
            vlie_runtime::fs::write_atomic(&self.checkout_dependent, |_| {
                Ok::<(), std::io::Error>(())
            })?;
            let _ = fs::remove_file(&self.model);
            return Ok(());
        };
        vlie_runtime::fs::write_atomic(&self.model, |file| {
            serde_json::to_writer(file, template).map_err(std::io::Error::from)
        })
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
fn template_of(root: &Path, roots: &Roots, config: &ProjectConfig) -> Option<Template> {
    let mut portable = config.clone();
    // The working set is this checkout's user's, not the build's.
    portable.working_set.clear();
    portable.relativize_sources(root);
    if !roots.contains_writes(&portable) {
        return None;
    }
    let required = required_on_disk(roots, &portable)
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
        layout: source_layout(root, config),
    })
}

/// The paths the model reads that a sync leaves on disk and `roots` has:
/// source roots, dependency archives, the class directories of compilers
/// Vlie doesn't analyze and toolchain homes. The class directories of javac
/// and kotlinc are left out, because Vlie reads their sources instead.
fn required_on_disk(roots: &Roots, config: &ProjectConfig) -> Vec<(String, PathKind)> {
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
            let kind = if Path::new(&roots.canonical).join(path).is_dir() {
                PathKind::Directory
            } else {
                PathKind::File
            };
            (path, kind)
        });
    directories
        .chain(archives)
        .map(|(path, kind)| (roots.absolute(path), kind))
        .filter(|(path, kind)| kind.holds(Path::new(path)))
        .collect()
}

/// The `src/<set>/<language>` directories of the root and of each module,
/// relative to `root`.
fn source_layout(root: &Path, config: &ProjectConfig) -> BTreeSet<String> {
    let subdirectories = |dir: PathBuf| {
        fs::read_dir(dir)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
    };
    let canonical = root.canonicalize().map(|p| strip_verbatim_prefix(&p));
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
fn materialize(root: &Path, template: Template) -> Option<ProjectConfig> {
    let roots = Roots::of(root)?;
    let held = template.required.iter().all(|(path, kind)| {
        let path = roots.absolute(&roots.expand(path));
        kind.holds(Path::new(&path))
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
    if vlie_sync_inputs::model_freshness(root, &config) != vlie_sync_inputs::Freshness::Current
        || source_layout(root, &config) != template.layout
        || !roots.contains_writes(&config)
    {
        return None;
    }
    if config.synced_at.is_some() {
        config.synced_at = Some(jiff::Timestamp::now().to_string());
    }
    Some(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roots() -> Roots {
        Roots {
            canonical: "/w/repo".into(),
            given: Some("/link/repo".into()),
        }
    }

    #[test]
    fn a_path_under_the_root_takes_a_token_wherever_an_option_holds_it() {
        let roots = roots();
        for (text, expected) in [
            ("/w/repo", "${vlie:root}"),
            ("/w/repo/target", "${vlie:root}/target"),
            ("-Xplugin=/w/repo/a.jar", "-Xplugin=${vlie:root}/a.jar"),
            (
                "/w/repo/a.jar:/link/repo/b.jar",
                "${vlie:root}/a.jar:${vlie:given-root}/b.jar",
            ),
            ("/w/repo-2/a.jar", "/w/repo-2/a.jar"),
            ("/mnt/w/repo.bak", "/mnt/w/repo.bak"),
        ] {
            let tokenized = roots.tokenize(text);
            assert_eq!(tokenized, expected);
            assert_eq!(roots.expand(&tokenized), text);
            assert!(!roots.names_root(&tokenized), "{tokenized}");
        }
    }

    #[test]
    fn a_path_field_under_the_root_is_relative() {
        let roots = roots();
        for (path, stored) in [
            ("/w/repo", "."),
            ("/w/repo/build/classes", "build/classes"),
            ("/link/repo/a.jar", "${vlie:given-root}/a.jar"),
            ("/w/repo-2/a.jar", "/w/repo-2/a.jar"),
        ] {
            let relative = roots.relative(path);
            assert_eq!(relative.as_deref(), Some(stored));
            assert_eq!(roots.absolute(&roots.expand(stored)), path);
        }
        assert_eq!(roots.relative("relative/a.jar"), None);
    }

    #[test]
    fn a_root_glued_to_other_text_is_still_named() {
        let roots = roots();
        for text in ["-I/w/repo/include", "file:///w/repo/a", "/mnt/w/repo/a"] {
            assert!(roots.names_root(&roots.tokenize(text)), "{text}");
        }
    }

    fn config(module: &str) -> ProjectConfig {
        serde_json::from_str(&format!(r#"{{"version": 3, "modules": [{module}]}}"#))
            .expect("the fixture is a model")
    }

    fn output(path: &str) -> ProjectConfig {
        config(&format!(
            r#"{{"id": ":a", "source_roots": [], "compilations": [
                {{"name": "main", "source_roots": [], "scopes": [], "java_output": "{path}"}}]}}"#
        ))
    }

    /// A build that names its checkout where nothing can stand for it, or
    /// writes outside it, gets no model template: outside by name, through a
    /// parent component or through a link.
    #[cfg(unix)]
    #[test]
    fn a_checkout_dependent_model_has_no_template() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let base = dir.path().canonicalize().expect("it resolves");
        let root = base.join("root");
        fs::create_dir_all(root.join("build")).expect("the directory is created");
        fs::create_dir_all(base.join("elsewhere")).expect("the directory is created");
        std::os::unix::fs::symlink(base.join("elsewhere"), root.join("linked"))
            .expect("the link is made");
        std::os::unix::fs::symlink(base.join("nowhere"), root.join("dangling"))
            .expect("the link is made");
        let roots = Roots::of(&root).expect("the root resolves");
        let at = |rel: &str| format!("{}/{rel}", root.display());

        assert!(template_of(&root, &roots, &output(&at("build/classes"))).is_some());
        for model in [
            config(&format!(
                r#"{{"id": ":a", "source_roots": [], "compiler":
                    {{"java_compiler_args": ["-I{}"]}}}}"#,
                at("include")
            )),
            config(
                r#"{"id": ":a", "source_roots": [
                    {"path": "/elsewhere/gen", "kind": "main", "generated": true}]}"#,
            ),
            config(
                r#"{"id": ":a", "source_roots": [
                    {"path": "linked/gen", "kind": "main", "generated": true}]}"#,
            ),
            output(&at("../elsewhere/classes")),
            output(&at("build/../../elsewhere")),
            output(&at("linked/classes")),
            output(&at("dangling")),
        ] {
            assert!(
                template_of(&root, &roots, &model).is_none(),
                "{:?}",
                model.modules
            );
        }
    }

    #[test]
    fn an_old_feature_level_cannot_materialize_a_template() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let roots = Roots::of(root).unwrap();
        let mut model: ProjectConfig = serde_json::from_value(serde_json::json!({
            "version": super::super::PROJECT_CONFIG_VERSION,
            "model_features": super::super::MODEL_FEATURES,
            "modules": [],
            "build_files": {},
        }))
        .unwrap();
        let template = template_of(root, &roots, &model).unwrap();
        assert!(materialize(root, template).is_some());
        model.model_features -= 1;
        let template = template_of(root, &roots, &model).unwrap();
        assert!(materialize(root, template).is_none());
    }

    /// Syncs of sibling worktrees write one entry under their own locks: a
    /// checkout-dependent verdict stays, in whatever order they write.
    #[test]
    fn a_checkout_dependent_verdict_outlives_concurrent_templates() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let options = SyncOptions::new(dir.path().to_path_buf()).with_cache_root(dir.path().into());
        let fingerprint = Inputs::gather(dir.path(), BuildTool::Gradle, &options)
            .expect("discovery ends")
            .fingerprint();
        let entry = Entry::of(dir.path(), &options, fingerprint);
        let template = || Template {
            model: serde_json::json!({"version": 3, "modules": []}),
            required: BTreeMap::new(),
            layout: BTreeSet::new(),
        };
        entry
            .write(Some(&template()))
            .expect("the template is kept");
        assert!(entry.read().is_some());
        std::thread::scope(|scope| {
            for writer in 0..8 {
                let (entry, template) = (&entry, &template);
                scope.spawn(move || {
                    for round in 0..50 {
                        let dependent = writer == 0 && round == 10;
                        let template = (!dependent).then(template);
                        entry.write(template.as_ref()).expect("the write succeeds");
                    }
                });
            }
        });
        assert!(entry.read().is_none());
    }
}
