// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Admission of watcher reports against the build's discovered inputs.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_sync_dispatch::{BuildInput, BuildInputs, build_input_path, hash_build_input};

/// The root and latest input discovery of a workspace folder.
pub type FolderInputs = (PathBuf, Option<Arc<BuildInputs>>);

/// Port reading filesystem identity, VCS/Bazel boundaries, and content hashes
/// for build-input observations.
pub trait ObservationReader: Send + Sync {
    /// Resolves `path` to its canonical physical identity.
    fn resolve_path(&self, path: &Path) -> PathBuf;

    /// Whether `path` currently names a directory.
    fn is_directory(&self, path: &Path) -> bool;

    /// Whether `directory` marks the root of a nested VCS repository.
    fn has_vcs_marker(&self, directory: &Path) -> bool;

    /// Whether the resolved `root` is configured or marked as a Bazel build.
    fn is_bazel_root(&self, root: &Path) -> bool;

    /// Reads and hashes the build input at `physical`.
    fn read_input(&self, physical: &Path) -> BuildInput;
}

/// Production [`ObservationReader`] adapter reading build inputs on disk.
#[derive(Copy, Clone, Debug, Default)]
pub struct DiskObservationReader;

impl ObservationReader for DiskObservationReader {
    fn resolve_path(&self, path: &Path) -> PathBuf {
        build_input_path(path)
    }

    fn is_directory(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn has_vcs_marker(&self, directory: &Path) -> bool {
        vlie_sync_dispatch::trust::has_vcs_root_marker(directory)
    }

    fn is_bazel_root(&self, root: &Path) -> bool {
        vlie_sync_dispatch::detector::has_bazel_workspace_marker(root)
            || vlie_sync_dispatch::load_project_config(root)
                .ok()
                .flatten()
                .is_some_and(|model| model.build_system.as_deref() == Some("bazel"))
    }

    fn read_input(&self, physical: &Path) -> BuildInput {
        hash_build_input(physical)
    }
}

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
fn owner(
    roots: &[FolderInputs],
    reported: &Path,
    physical: &Path,
    reader: &dyn ObservationReader,
) -> Option<FolderInputs> {
    let admits = |inputs: &BuildInputs| {
        inputs.contains_file(reported)
            || inputs.admits_file_with(physical, |dir| reader.has_vcs_marker(dir))
    };
    let containing_candidates: Vec<_> = roots
        .iter()
        .filter(|(root, inputs)| {
            inputs.as_deref().map_or_else(
                || {
                    let resolved_root = reader.resolve_path(root);
                    BuildInputs::admits_root_file_with(
                        &resolved_root,
                        reader.is_bazel_root(&resolved_root),
                        physical,
                        |dir| reader.has_vcs_marker(dir),
                    )
                },
                admits,
            )
        })
        .map(|(root, _)| root.clone())
        .collect();
    if let Some(containing) =
        BuildInputs::folder_holding_with(&containing_candidates, physical, |root| {
            reader.resolve_path(root)
        })
    {
        return roots.iter().find(|(root, _)| *root == containing).cloned();
    }
    roots
        .iter()
        .find(|(_, inputs)| inputs.as_deref().is_some_and(admits))
        .cloned()
}

/// Read one admitted input through [`DiskObservationReader`].
pub fn read_observation(
    memberships: &[FolderInputs],
    trusted: impl Fn(&Path) -> bool,
    policy: vlie_sync_dispatch::TrustPolicy,
    reported: PathBuf,
) -> Option<Observation> {
    read_observation_with(
        memberships,
        trusted,
        policy,
        reported,
        &DiskObservationReader,
    )
}

/// Read one admitted input through `reader`. Ordinary directory reports in
/// plugin trees need no warning; a known file replaced by a directory is a
/// special input.
pub fn read_observation_with(
    memberships: &[FolderInputs],
    trusted: impl Fn(&Path) -> bool,
    policy: vlie_sync_dispatch::TrustPolicy,
    reported: PathBuf,
    reader: &dyn ObservationReader,
) -> Option<Observation> {
    let physical = reader.resolve_path(&reported);
    let (root, membership) = owner(memberships, &reported, &physical, reader)?;
    if reader.is_directory(&physical)
        && !membership.as_ref().is_some_and(|inputs| {
            inputs.contains_file(&physical) || inputs.contains_file(&reported)
        })
    {
        return None;
    }
    let outcome = if trusted(&root) {
        Outcome::Read(reader.read_input(&physical))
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
