// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether a published model still describes its build files (REQ-1132). The
//! verdict runs no build tool and takes no lock, so every surface can ask.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::build_inputs::{BuildInputs, resolved};
use super::config::{MODEL_FEATURES, ProjectConfig};
use super::hashes::{BuildStates, build_files_and_inputs};
use super::input_hash::{BuildInput, InputChange, hash_build_input};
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

/// A build input that makes a published model stale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaleInput {
    /// The input, joined to the workspace root.
    pub path: PathBuf,
    /// How it differs from what the model records, never
    /// [`InputChange::Unchanged`].
    pub change: InputChange,
}

/// Freshness of a published model against the build files a sync reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Freshness {
    /// Recorded hashes match and the model has current sync information.
    Current,
    /// Build files changed or the model lacks current sync information.
    Stale {
        /// The build inputs that differ from the recorded ones, ordered by
        /// their recorded key. The model itself anchors staleness when only
        /// its recorded information is missing.
        changed: Vec<StaleInput>,
    },
    /// No usable model exists.
    Unknown,
}

impl Freshness {
    /// Inputs contributing to staleness, empty unless the model is stale.
    #[must_use]
    pub fn changed(&self) -> &[StaleInput] {
        match self {
            Self::Stale { changed } => changed,
            Self::Current | Self::Unknown => &[],
        }
    }
}

/// Compare the build files of `root` with what `model` records. A model
/// without hashes or with an older feature level is stale, and so is one
/// beside a build file that can't be read.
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

/// [`model_freshness`] over the inputs `current`, already read.
pub(super) fn compare(root: &Path, model: &ProjectConfig, current: &BuildStates) -> Freshness {
    let changed: Vec<StaleInput> = if let Some(recorded) = &model.build_files {
        let keys: BTreeSet<&String> = recorded.keys().chain(current.keys()).collect();
        keys.into_iter()
            .filter_map(|key| {
                let path = root.join(key);
                let recorded = recorded.get(key).map(String::as_str);
                let change = match current.get(key) {
                    Some(input) => match input.change_since(recorded) {
                        InputChange::Unchanged => return None,
                        // A special file no sync recorded is not a build file.
                        InputChange::NotRegular if recorded.is_none() => return None,
                        change => change,
                    },
                    // Only a recorded key is absent from the inputs found.
                    None => why_not_found(&path),
                };
                Some(StaleInput { path, change })
            })
            .collect()
    } else {
        Vec::new()
    };
    if !changed.is_empty() {
        return Freshness::Stale { changed };
    }
    if model.model_features < MODEL_FEATURES || model.build_files.is_none() {
        return Freshness::Stale {
            changed: vec![StaleInput {
                path: root.join(PROJECT_CONFIG_PATH),
                change: InputChange::Changed,
            }],
        };
    }
    Freshness::Current
}

/// The change of a recorded input at `path` that is no longer among the
/// inputs found.
fn why_not_found(path: &Path) -> InputChange {
    match hash_build_input(path) {
        BuildInput::Missing => InputChange::Deleted,
        BuildInput::NotRegular => InputChange::NotRegular,
        BuildInput::Unreadable => InputChange::Unreadable,
        // The file is there, and what a sync takes from it is not: it is no
        // longer referred to, or its sync settings are gone.
        BuildInput::Regular(_) => InputChange::Changed,
    }
}

/// The files a stale model's diagnostic goes on: the changed build files that
/// still exist, or, when every change is a removal, the root's build
/// descriptor, else the model itself. Empty when nothing changed.
#[must_use]
pub fn stale_anchors(root: &Path, changed: &[StaleInput]) -> Vec<PathBuf> {
    if changed.is_empty() {
        return Vec::new();
    }
    let present: Vec<PathBuf> = changed
        .iter()
        .filter(|input| !matches!(input.change, InputChange::Deleted | InputChange::NotRegular))
        .map(|input| input.path.clone())
        .collect();
    if !present.is_empty() {
        return present;
    }
    let descriptor = ROOT_DESCRIPTORS
        .iter()
        .find(|&&name| crate::detector::exact_file_exists(root, name))
        .map(|name| root.join(name));
    vec![descriptor.unwrap_or_else(|| root.join(PROJECT_CONFIG_PATH))]
}
