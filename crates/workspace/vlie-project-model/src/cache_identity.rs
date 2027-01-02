// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fingerprint of the model used to populate workspace indexes.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use xxhash_rust::xxh3::xxh3_64;

use crate::config::ProjectSection;
use crate::discovery::DiskWorkspaceSource;
use crate::repo_group::RepositorySource;
use crate::{
    ConventionModel, ProjectConfig, WorktreeLocation, detect_project, load_from,
    load_project_config,
};

/// What stands for the worktree's directory in a fingerprinted model. No path
/// holds a NUL, so the marker never equals a path the model names.
pub const WORKTREE_MARKER: &str = "\0";

/// Repository, JDK and configured language observations used in a fingerprint.
pub trait FingerprintSource {
    /// Repository path identity.
    fn repository(&self) -> &dyn RepositorySource;
    /// Feature version and release-file digest of a compilation JDK.
    fn jdk_identity(&self, home: &Path) -> (Option<u32>, Option<u64>);
    /// Configured language levels under the workspace.
    fn project_config(&self, root: &Path) -> ProjectSection;
}

/// Fingerprint observations from local files.
pub struct DiskFingerprintSource;

impl FingerprintSource for DiskFingerprintSource {
    fn repository(&self) -> &dyn RepositorySource {
        &DiskWorkspaceSource
    }
    fn jdk_identity(&self, home: &Path) -> (Option<u32>, Option<u64>) {
        jdk_identity(home)
    }
    fn project_config(&self, root: &Path) -> ProjectSection {
        load_from(root).unwrap_or_default().project
    }
}

/// Fingerprint the loaded model, convention roots, compilation toolchains,
/// and configured language versions independently of sync freshness and reporting metadata.
///
/// A path in the model counts relative to the worktree that holds `root`, so
/// sibling worktrees with one model have one fingerprint.
pub fn workspace_model_fingerprint(
    root: &Path,
    model: Option<&ProjectConfig>,
    conventions: Option<&ConventionModel>,
) -> u64 {
    workspace_model_fingerprint_from(&DiskFingerprintSource, root, model, conventions)
}

/// Fingerprint a model with supplied repository, JDK and configuration observations.
pub fn workspace_model_fingerprint_from(
    source: &dyn FingerprintSource,
    root: &Path,
    model: Option<&ProjectConfig>,
    conventions: Option<&ConventionModel>,
) -> u64 {
    let spellings = worktree_spellings_from(source.repository(), root);
    let incomplete_compilations: BTreeSet<(String, String)> = model
        .map(|m| m.incomplete_compilations().into_iter().collect())
        .unwrap_or_default();
    let mut model = model.cloned();
    if let Some(model) = &mut model {
        model.synced_at = None;
        model.build_files = None;
        // Keep normalized failed nested build paths (without volatile tool
        // error text) because bootstrap marks outer modules under a failed
        // nested build as classpath-incomplete.
        let nested_paths = model.failed_nested_build_paths();
        model.failed_builds = nested_paths
            .into_iter()
            .map(|path| crate::FailedBuild {
                path,
                error: String::new(),
                unresolved_only: false,
                downloads: Vec::new(),
            })
            .collect();
    }
    let mut portable = serde_json::to_value(&model).unwrap_or_default();
    relocate(&mut portable, &spellings);
    let model_bytes = serde_json::to_vec(&portable).unwrap_or_default();
    let mut conventions = conventions.cloned();
    if let Some(model) = &mut conventions {
        // The convention detector enumerates sibling modules in filesystem
        // order. Normalize their paths and order for cache identity.
        // A module outside the root, as a build includes one beside it, is
        // still at a place in the worktree.
        let below = |path: &Path| match path.strip_prefix(&model.root) {
            Ok(path) => path.to_path_buf(),
            Err(_) => relocated_path(path, &spellings),
        };
        for module in &mut model.modules {
            for source in &mut module.source_roots {
                source.path = below(&source.path);
            }
            module.path = below(&module.path);
        }
        model.root.clear();
        model
            .modules
            .sort_by(|left, right| left.path.cmp(&right.path));
    }
    let homes: BTreeSet<_> = model
        .iter()
        .flat_map(|model| &model.modules)
        .flat_map(|module| &module.compilations)
        .filter_map(|compilation| compilation.java_home.as_deref())
        .collect();
    let releases: Vec<_> = homes
        .into_iter()
        .map(|home| source.jdk_identity(Path::new(home)))
        .collect();
    let config = source.project_config(root);
    let model = xxh3_64(&model_bytes);
    xxh3_64(
        format!("{model:016x}:{incomplete_compilations:?}:{conventions:?}:{releases:?}:{config:?}")
            .as_bytes(),
    )
}

/// Each way the model may spell a directory of the worktree holding `root`,
/// with what replaces it: the worktree's canonical directory, and `root` as
/// the caller wrote it where a symbolic link makes that differ.
pub fn worktree_spellings(root: &Path) -> Vec<(String, String)> {
    worktree_spellings_from(&DiskWorkspaceSource, root)
}

/// Derive the worktree spellings from repository observations.
pub fn worktree_spellings_from(
    source: &dyn RepositorySource,
    root: &Path,
) -> Vec<(String, String)> {
    let worktree = WorktreeLocation::of_from(source, root).directory;
    let mut spellings = vec![(
        worktree.to_string_lossy().into_owned(),
        WORKTREE_MARKER.to_owned(),
    )];
    if let Ok(canonical) = source.identity().canonicalize(root)
        && canonical != root
        && let Ok(below) = canonical.strip_prefix(&worktree)
    {
        let marker = Path::new(WORKTREE_MARKER).join(below);
        spellings.push((
            root.to_string_lossy().into_owned(),
            marker.to_string_lossy().trim_end_matches('/').to_owned(),
        ));
    }
    // Longest prefix first so a symlink located inside the worktree matches
    // before the shorter enclosing worktree root.
    spellings.sort_by_key(|(dir, _)| std::cmp::Reverse(dir.len()));
    spellings
}

/// `text` with each directory of `spellings` replaced by its marker.
fn relocated<'a>(text: &'a str, spellings: &[(String, String)]) -> Cow<'a, str> {
    let mut text = Cow::Borrowed(text);
    for (directory, marker) in spellings {
        if let Cow::Owned(replaced) = vlie_core::replace_root(&text, directory, marker) {
            text = Cow::Owned(replaced);
        }
    }
    text
}

/// [`relocated`] of a path. One that isn't Unicode keeps naming its checkout.
fn relocated_path(path: &Path, spellings: &[(String, String)]) -> PathBuf {
    match path.to_str().map(|text| relocated(text, spellings)) {
        Some(Cow::Owned(replaced)) => PathBuf::from(replaced),
        _ => path.to_path_buf(),
    }
}

/// Replace each directory of `spellings` in every string of `value`, which
/// holds each path as it is, before any escape.
pub fn relocate(value: &mut serde_json::Value, spellings: &[(String, String)]) {
    let mut pending = vec![value];
    while let Some(value) = pending.pop() {
        match value {
            serde_json::Value::String(text) => {
                if let Cow::Owned(replaced) = relocated(text, spellings) {
                    *text = replaced;
                }
            }
            serde_json::Value::Array(items) => pending.extend(items),
            serde_json::Value::Object(fields) => pending.extend(fields.values_mut()),
            _ => {}
        }
    }
}

/// Read the model fingerprint for callers that have not scanned the workspace.
pub fn load_workspace_model_fingerprint(root: &Path) -> u64 {
    let model = load_project_config(root).ok().flatten();
    let conventions = detect_project(root);
    workspace_model_fingerprint(root, model.as_ref(), conventions.as_ref())
}

/// Identify a JDK by feature and release-file digest.
pub fn jdk_identity(home: &Path) -> (Option<u32>, Option<u64>) {
    let feature = vlie_runtime::jdk_feature_version(home);
    let release = crate::regular_file::read(&home.join("release"))
        .ok()
        .map(|bytes| xxh3_64(&bytes));
    (feature, release)
}
