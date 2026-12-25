// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Project model templates that sibling worktrees share, so a checkout whose
//! build files match a synced one gets its model without running its build
//! tool (REQ-6223).
//!
//! A template is a synced model with every mention of its checkout root
//! replaced by a token, kept as
//! `<cache_root>/repos/<repo group>/models/<fingerprint>.json`. A checkout
//! materializes it against its own root, and only when everything the synced
//! one had on disk, and the sync would not build again, is there too.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::config::{CompilationConfig, ProjectConfig};
use super::fingerprint::BuildFingerprint;
use super::hashes::collect_build_file_hashes;
use super::model_file::write_synced;
use super::options::SyncOptions;
use super::run::SyncLockGuard;
use crate::trust::strip_verbatim_prefix;

/// What stands for the canonical checkout root in a template.
const ROOT_TOKEN: &str = "${vlie:root}";

/// What stands for the root as the sync was given it, where a link makes it
/// differ from the canonical one.
const GIVEN_ROOT_TOKEN: &str = "${vlie:given-root}";

static TEMPLATE_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// What a template file holds for one fingerprint.
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Template {
    /// A model every checkout with this fingerprint can materialize.
    Model(Box<Reusable>),
    /// The build's model depends on where its checkout is, so each checkout
    /// syncs on its own.
    CheckoutDependent,
}

#[derive(Serialize, Deserialize)]
struct Reusable {
    /// The synced model, its checkout root replaced by tokens.
    model: Value,
    /// Source roots, archives and class directories the synced checkout had,
    /// which the materializing one must have too.
    required: Vec<String>,
    /// The `src/<set>/<language>` directories of the modules, which decide
    /// the conventional source roots a build reports.
    layout: BTreeSet<String>,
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

/// The template file of `fingerprint` for the repository that holds `root`.
fn template_path(root: &Path, options: &SyncOptions, fingerprint: BuildFingerprint) -> PathBuf {
    crate::repo_group_id(root)
        .cache_dir(&options.cache_root())
        .join("models")
        .join(format!("{}.json", fingerprint.to_hex()))
}

fn read(path: &Path) -> Option<Template> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn write(path: &Path, template: &Template) -> std::io::Result<()> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    fs::create_dir_all(parent)?;
    let seq = TEMPLATE_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".template.{}.{seq}.tmp", std::process::id()));
    let written = serde_json::to_vec(template)
        .map_err(std::io::Error::from)
        .and_then(|bytes| fs::write(&tmp, bytes))
        .and_then(|()| fs::rename(&tmp, path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

/// Store the model a sync of `root` published as the template of
/// `fingerprint`, taken before the sync's build ran. An incomplete model is
/// not stored. A template that can't be written costs only the reuse.
pub(super) fn store(
    root: &Path,
    options: &SyncOptions,
    fingerprint: BuildFingerprint,
    config: &ProjectConfig,
) {
    if !config.is_complete() {
        return;
    }
    let path = template_path(root, options, fingerprint);
    if matches!(read(&path), Some(Template::CheckoutDependent)) {
        return;
    }
    let Some(template) = template_of(root, config) else {
        return;
    };
    if let Err(error) = write(&path, &template) {
        tracing::warn!(path = %path.display(), %error, "couldn't store the model template");
    }
}

fn template_of(root: &Path, config: &ProjectConfig) -> Option<Template> {
    let roots = Roots::of(root)?;
    let mut portable = config.clone();
    // The working set is this checkout's user's, not the build's.
    portable.working_set.clear();
    let mut model = serde_json::to_value(&portable).ok()?;
    let independent = rewrite(
        &mut model,
        |text| roots.tokenize(text),
        |text| !roots.names_root(text),
    );
    if !independent || writes_outside_root(&roots, config) {
        return Some(Template::CheckoutDependent);
    }
    let required = inputs_on_disk(config)
        .filter(|path| has_content(&root.join(path)))
        .map(|path| roots.tokenize(path))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    Some(Template::Model(Box::new(Reusable {
        model,
        required,
        layout: source_layout(root, config),
    })))
}

fn compilations(config: &ProjectConfig) -> impl Iterator<Item = &CompilationConfig> {
    config.modules.iter().flat_map(|m| &m.compilations)
}

/// Whether the build writes classes or generated sources outside `root`,
/// where checkouts would share or miss them.
fn writes_outside_root(roots: &Roots, config: &ProjectConfig) -> bool {
    let generated = config
        .modules
        .iter()
        .flat_map(|m| &m.source_roots)
        .filter(|r| r.generated)
        .map(|r| r.path.as_str());
    let outputs = compilations(config).flat_map(|c| {
        c.java_output
            .iter()
            .map(String::as_str)
            .chain(c.other_outputs.iter().map(|o| o.path.as_str()))
    });
    generated.chain(outputs).any(|path| {
        let path = roots.tokenize(path);
        !(path.starts_with(ROOT_TOKEN) || path.starts_with(GIVEN_ROOT_TOKEN))
            && (Path::new(&path).is_absolute() || path.starts_with(".."))
    })
}

/// The paths the model reads that a sync leaves on disk: source roots,
/// dependency archives, the class directories of compilers Vlie doesn't
/// analyze and toolchain homes. The class directories of javac and kotlinc
/// are left out, because Vlie reads their sources instead.
fn inputs_on_disk(config: &ProjectConfig) -> impl Iterator<Item = &str> {
    let sources = config
        .modules
        .iter()
        .flat_map(|m| &m.source_roots)
        .map(|r| r.path.as_str());
    let archives = config
        .jar_pool
        .iter()
        .chain(config.modules.iter().flat_map(|m| &m.dependencies))
        .map(|d| d.path.as_str());
    let outputs = compilations(config)
        .flat_map(|c| &c.other_outputs)
        .filter(|o| !o.analyzed_from_source())
        .map(|o| o.path.as_str());
    let homes = compilations(config).filter_map(|c| c.java_home.as_deref());
    sources.chain(archives).chain(outputs).chain(homes)
}

/// Whether `path` is a file, or a directory that holds one.
fn has_content(path: &Path) -> bool {
    walkdir::WalkDir::new(path)
        .into_iter()
        .filter_map(Result::ok)
        .any(|entry| !entry.file_type().is_dir())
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
                    .filter(|c| !matches!(c, std::path::Component::CurDir))
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/"),
            )
        })
        .collect()
}

/// Publish the model of `root` from the template of `fingerprint`, made while
/// `_sync_lock` is held, and return it. `None`, with nothing written, when
/// there is no template or this checkout can't take it, so the caller syncs.
pub(super) fn reuse(
    _sync_lock: &SyncLockGuard,
    root: &Path,
    options: &SyncOptions,
    fingerprint: BuildFingerprint,
) -> Option<ProjectConfig> {
    let path = template_path(root, options, fingerprint);
    let Template::Model(reusable) = read(&path)? else {
        return None;
    };
    let config = materialize(root, *reusable)?;
    match write_synced(root, config) {
        Ok(config) => Some(config),
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "couldn't use the model template");
            None
        }
    }
}

fn materialize(root: &Path, reusable: Reusable) -> Option<ProjectConfig> {
    let roots = Roots::of(root)?;
    if !reusable
        .required
        .iter()
        .all(|path| has_content(&root.join(roots.expand(path))))
    {
        return None;
    }
    let mut model = reusable.model;
    rewrite(&mut model, |text| roots.expand(text), |_| true);
    let mut config: ProjectConfig = serde_json::from_value(model).ok()?;
    // The build files the model names, beyond those the fingerprint covers.
    if config.build_files.as_ref()? != &collect_build_file_hashes(root, Some(&config))
        || source_layout(root, &config) != reusable.layout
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
    fn a_root_glued_to_other_text_is_still_named() {
        let roots = roots();
        for text in ["-I/w/repo/include", "file:///w/repo/a", "/mnt/w/repo/a"] {
            assert!(roots.names_root(&roots.tokenize(text)), "{text}");
        }
    }

    /// A build that names its checkout where no token can stand for it, or
    /// writes generated sources outside it, gets no model template.
    #[test]
    fn a_checkout_dependent_model_leaves_a_marker() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for module in [
            format!(
                r#"{{"id": ":a", "source_roots": [], "compiler": {{"java_compiler_args":
                    ["-I{}/include"]}}}}"#,
                root.display()
            ),
            r#"{"id": ":a", "source_roots": [
                {"path": "/elsewhere/gen", "kind": "main", "generated": true}]}"#
                .to_owned(),
        ] {
            let config: ProjectConfig =
                serde_json::from_str(&format!(r#"{{"version": 3, "modules": [{module}]}}"#))
                    .unwrap();
            assert!(matches!(
                template_of(&root, &config),
                Some(Template::CheckoutDependent)
            ));
        }
    }
}
