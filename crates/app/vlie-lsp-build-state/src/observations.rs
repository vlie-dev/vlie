// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Admission of watcher reports against the build's discovered inputs.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_sync_dispatch::{
    BuildInput, BuildInputs, build_input_path, folder_holding, hash_build_input,
};

/// The root and latest input discovery of a workspace folder.
pub type FolderInputs = (PathBuf, Option<Arc<BuildInputs>>);

/// The result of admitting and reading a reported build input.
pub struct Observation {
    /// The path received from the watcher.
    pub reported: PathBuf,
    /// The canonical identity of the input.
    pub physical: PathBuf,
    /// The workspace folder that owns the input.
    pub root: PathBuf,
    /// The discovery captured when the check started.
    pub membership: Option<Arc<BuildInputs>>,
    /// The result of reading the input.
    pub outcome: Outcome,
}

/// The physical read or the reason trust refused it.
pub enum Outcome {
    /// An admitted physical input.
    Read(BuildInput),
    /// The folder was not trusted.
    Refused(String),
}

/// Select the deepest containing folder, or the first folder whose build
/// names an external input. The project crate owns physical identity and
/// the conventions of a build's input trees.
pub fn owner(roots: &[FolderInputs], reported: &Path, physical: &Path) -> Option<FolderInputs> {
    let admits =
        |inputs: &BuildInputs| inputs.contains_file(reported) || inputs.admits_file(physical);
    let containing_candidates: Vec<_> = roots
        .iter()
        .filter(|(root, inputs)| {
            inputs
                .as_deref()
                .map_or_else(|| BuildInputs::admits_root_file(root, physical), admits)
        })
        .map(|(root, _)| root.clone())
        .collect();
    if let Some(containing) = folder_holding(&containing_candidates, physical) {
        return roots.iter().find(|(root, _)| *root == containing).cloned();
    }
    roots
        .iter()
        .find(|(_, inputs)| inputs.as_deref().is_some_and(admits))
        .cloned()
}

/// Read one admitted input. Ordinary directory reports in plugin trees
/// need no warning; a known file replaced by a directory is a special input.
pub fn read_observation(
    memberships: &[FolderInputs],
    trusted: impl Fn(&Path) -> bool,
    policy: vlie_sync_dispatch::TrustPolicy,
    reported: PathBuf,
) -> Option<Observation> {
    let physical = build_input_path(&reported);
    let (root, membership) = owner(memberships, &reported, &physical)?;
    if physical.is_dir()
        && !membership.as_ref().is_some_and(|inputs| {
            inputs.contains_file(&physical) || inputs.contains_file(&reported)
        })
    {
        return None;
    }
    let outcome = if trusted(&root) {
        Outcome::Read(hash_build_input(&physical))
    } else {
        Outcome::Refused(crate::sync::refusal_message(policy, &root))
    };
    Some(Observation {
        reported,
        physical,
        root,
        membership,
        outcome,
    })
}

