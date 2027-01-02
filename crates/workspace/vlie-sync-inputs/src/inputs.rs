// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A snapshot of one build root's build files, which a sync takes before
//! its build tool starts and compares before it publishes, so a model is
//! never published for files the tool didn't read (REQ-0678).

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rustc_hash::FxHashSet;

use super::hashes;
use vlie_project_model::model::ProjectConfig;

/// Filesystem observations used to take and verify a build-file snapshot.
pub trait BuildSnapshotSource {
    /// Return the states by recorded key and the canonical paths of the
    /// regular files read successfully for this snapshot.
    fn observe(
        &self,
        root: &Path,
        config: Option<&ProjectConfig>,
    ) -> (hashes::BuildStates, FxHashSet<PathBuf>);

    /// Read the last-modified time of a file whose content has been observed.
    ///
    /// # Errors
    /// Returns an I/O error when its modification time cannot be read.
    fn modified(&self, path: &Path) -> io::Result<SystemTime>;
}

/// The build-file snapshot source backed by the local filesystem.
pub struct DiskBuildSnapshotSource;

impl BuildSnapshotSource for DiskBuildSnapshotSource {
    fn observe(
        &self,
        root: &Path,
        config: Option<&ProjectConfig>,
    ) -> (hashes::BuildStates, FxHashSet<PathBuf>) {
        hashes::hashed_build_files(root, config)
    }

    fn modified(&self, path: &Path) -> io::Result<SystemTime> {
        std::fs::metadata(path).and_then(|meta| meta.modified())
    }
}

/// The build files of one build root as they were at one moment: what a
/// sync's build tool is about to read, or what the model it produced names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildFiles {
    /// Each file's digest, keyed as
    /// [`collect_build_file_hashes`](hashes::collect_build_file_hashes) keys
    /// them.
    pub hashes: BTreeMap<String, String>,
    /// Whether an input couldn't be read, so has no digest above.
    pub unreadable: bool,
    /// The canonical path of each file hashed.
    files: FxHashSet<PathBuf>,
}

impl BuildFiles {
    /// The build files of `root` now, with those the model `config` names.
    pub fn read(root: &Path, config: Option<&ProjectConfig>) -> Self {
        Self::read_from(root, config, &DiskBuildSnapshotSource)
    }

    /// Take a snapshot from the supplied source of filesystem observations.
    pub fn read_from(
        root: &Path,
        config: Option<&ProjectConfig>,
        source: &dyn BuildSnapshotSource,
    ) -> Self {
        let (states, files) = source.observe(root, config);
        Self {
            hashes: hashes::digests(&states),
            unreadable: hashes::holds_unreadable(&states),
            files,
        }
    }

    /// Whether every file of `self` that none of `snapshots` holds was last
    /// modified before `instant`. A snapshot vouches for the files it holds
    /// by their digests; a file only a new model names was in no snapshot
    /// when its build ran, so its time stands in. An equal time counts as
    /// modified since, and so does a time that can't be read, because taking
    /// a changed build file for an unchanged one keeps a stale model and the
    /// reverse only costs a build run.
    pub fn unheld_older_than<'a>(
        &self,
        snapshots: impl IntoIterator<Item = &'a BuildFiles>,
        instant: SystemTime,
    ) -> bool {
        self.unheld_older_than_from(snapshots, instant, &DiskBuildSnapshotSource)
    }

    /// Check the age of unheld files against the supplied observation source.
    pub fn unheld_older_than_from<'a>(
        &self,
        snapshots: impl IntoIterator<Item = &'a BuildFiles>,
        instant: SystemTime,
        source: &dyn BuildSnapshotSource,
    ) -> bool {
        let snapshots: Vec<&BuildFiles> = snapshots.into_iter().collect();
        self.files
            .iter()
            .filter(|file| !snapshots.iter().any(|held| held.files.contains(*file)))
            .all(|file| {
                source
                    .modified(file)
                    .is_ok_and(|modified| modified < instant)
            })
    }

    /// Whether `snapshots` together hold every file of `self`.
    pub fn held_by<'a>(&self, snapshots: impl IntoIterator<Item = &'a BuildFiles>) -> bool {
        let snapshots: Vec<&BuildFiles> = snapshots.into_iter().collect();
        self.files
            .iter()
            .all(|file| snapshots.iter().any(|held| held.files.contains(file)))
    }
}
