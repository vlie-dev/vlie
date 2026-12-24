// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fingerprint of the model used to populate workspace indexes.

use std::collections::BTreeSet;
use std::path::Path;

use xxhash_rust::xxh3::xxh3_64;

use crate::{ConventionModel, ProjectConfig, detect_project, load_from, load_project_config};

/// Fingerprint the loaded model, convention roots, compilation toolchains,
/// and configured language versions independently of sync freshness and reporting metadata.
pub fn workspace_model_fingerprint(
    root: &Path,
    model: Option<&ProjectConfig>,
    conventions: Option<&ConventionModel>,
) -> u64 {
    let mut model = model.cloned();
    if let Some(model) = &mut model {
        model.synced_at = None;
        model.build_files = None;
        model.failed_builds.clear();
    }
    let model_bytes = serde_json::to_vec(&model).unwrap_or_default();
    let mut conventions = conventions.cloned();
    if let Some(model) = &mut conventions {
        // The convention detector enumerates sibling modules in filesystem
        // order. Normalize their paths and order for cache identity.
        for module in &mut model.modules {
            for source in &mut module.source_roots {
                if let Ok(path) = source.path.strip_prefix(&model.root) {
                    source.path = path.to_path_buf();
                }
            }
            if let Ok(path) = module.path.strip_prefix(&model.root) {
                module.path = path.to_path_buf();
            }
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
        .map(|home| jdk_identity(Path::new(home)))
        .collect();
    let config = load_from(root).unwrap_or_default().project;
    let model = xxh3_64(&model_bytes);
    xxh3_64(format!("{model:016x}:{conventions:?}:{releases:?}:{config:?}").as_bytes())
}

/// Read the model fingerprint for callers that have not scanned the workspace.
pub fn load_workspace_model_fingerprint(root: &Path) -> u64 {
    let model = load_project_config(root).ok().flatten();
    let conventions = detect_project(root);
    workspace_model_fingerprint(root, model.as_ref(), conventions.as_ref())
}

/// Identify a JDK by feature and release-file digest.
pub fn jdk_identity(home: &Path) -> (Option<u32>, Option<u64>) {
    let feature = vlie_common::jdk_feature_version(home);
    let release = std::fs::read(home.join("release"))
        .ok()
        .map(|bytes| xxh3_64(&bytes));
    (feature, release)
}
