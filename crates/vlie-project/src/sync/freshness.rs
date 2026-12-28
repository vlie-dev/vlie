// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether a published model still describes its build files (REQ-1132). The
//! verdict runs no build tool and takes no lock, so every surface can ask.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::build_inputs::{BuildInputs, resolved};
use super::config::ProjectConfig;
use super::hashes::build_files_and_inputs;
use super::model_file::PROJECT_CONFIG_PATH;

/// The build files a sync reads at the root of a build, in the order one of
/// them stands in for a changed file that no longer exists.
const ROOT_DESCRIPTORS: [&str; 8] = [
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
    "MODULE.bazel",
    "WORKSPACE.bazel",
    "WORKSPACE",
];

/// Freshness of a published model against the build files a sync reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Freshness {
    /// No build file changed since the last sync.
    Current,
    /// At least one build file changed since the last sync.
    Stale {
        /// The build files that were edited, added or removed, ordered by
        /// their recorded key, each joined to the workspace root.
        changed: Vec<PathBuf>,
    },
    /// The model records neither build-file hashes nor a sync time, so
    /// nothing says whether it is current.
    Unknown,
}

impl Freshness {
    /// The files that changed, none unless the model is stale.
    #[must_use]
    pub fn changed(&self) -> &[PathBuf] {
        match self {
            Self::Stale { changed } => changed,
            Self::Current | Self::Unknown => &[],
        }
    }
}

/// Compare the build files of `root` with what `model` records. A model
/// without hashes is stale when a build file is newer than its `synced_at`.
#[must_use]
pub fn model_freshness(root: &Path, model: &ProjectConfig) -> Freshness {
    check_model(root, Some(model)).0
}

/// [`model_freshness`] with the places a change can alter the verdict from,
/// which a watcher covers. Without a model only publishing one can.
#[must_use]
pub fn check_model(root: &Path, model: Option<&ProjectConfig>) -> (Freshness, BuildInputs) {
    let Some(model) = model else {
        let mut inputs = BuildInputs::default();
        inputs.add_file(resolved(root).join(PROJECT_CONFIG_PATH));
        return (Freshness::Unknown, inputs);
    };
    let (current, inputs) = build_files_and_inputs(root, Some(model));
    (compare(root, model, &current), inputs)
}

/// [`model_freshness`] over the hashes `current`, already read.
pub(super) fn compare(
    root: &Path,
    model: &ProjectConfig,
    current: &BTreeMap<String, String>,
) -> Freshness {
    let changed: Vec<PathBuf> = if let Some(recorded) = &model.build_files {
        let edited_or_added = current
            .iter()
            .filter(|(key, digest)| recorded.get(*key) != Some(digest))
            .map(|(key, _)| key);
        let removed = recorded.keys().filter(|key| !current.contains_key(*key));
        let mut keys: Vec<&String> = edited_or_added.chain(removed).collect();
        keys.sort_unstable();
        keys.into_iter().map(|key| root.join(key)).collect()
    } else {
        let Some(synced) = model
            .synced_at
            .as_deref()
            .and_then(|at| at.parse::<jiff::Timestamp>().ok())
            .and_then(|at| SystemTime::try_from(at).ok())
        else {
            return Freshness::Unknown;
        };
        current
            .keys()
            .map(|key| root.join(key))
            .filter(|file| {
                std::fs::metadata(file)
                    .and_then(|meta| meta.modified())
                    .is_ok_and(|modified| modified > synced)
            })
            .collect()
    };
    if changed.is_empty() {
        Freshness::Current
    } else {
        Freshness::Stale { changed }
    }
}

/// The files a stale model's diagnostic goes on: the changed build files that
/// still exist, or, when every change is a removal, the root's build
/// descriptor, else the model itself. Empty when nothing changed.
#[must_use]
pub fn stale_anchors(root: &Path, changed: &[PathBuf]) -> Vec<PathBuf> {
    if changed.is_empty() {
        return Vec::new();
    }
    let present: Vec<PathBuf> = changed.iter().filter(|f| f.is_file()).cloned().collect();
    if !present.is_empty() {
        return present;
    }
    let descriptor = ROOT_DESCRIPTORS
        .iter()
        .find(|&&name| crate::detector::exact_file_exists(root, name))
        .map(|name| root.join(name));
    vec![descriptor.unwrap_or_else(|| root.join(PROJECT_CONFIG_PATH))]
}
