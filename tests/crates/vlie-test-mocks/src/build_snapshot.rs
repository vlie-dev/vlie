// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory observations used by build-file snapshot tests.

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use parking_lot::Mutex;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_project_model::ProjectConfig;
use vlie_sync_inputs::hashes::BuildStates;
use vlie_sync_inputs::inputs::BuildSnapshotSource;

/// A source of scripted build-file reads and modification times, with no
/// filesystem access.
#[derive(Default)]
pub struct MemoryBuildSnapshotSource {
    observations: FxHashMap<PathBuf, (BuildStates, FxHashSet<PathBuf>)>,
    times: FxHashMap<PathBuf, Result<SystemTime, io::ErrorKind>>,
    modified_paths: Mutex<Vec<PathBuf>>,
}

impl MemoryBuildSnapshotSource {
    /// Replace the observed file states and canonical paths for a root.
    pub fn set_observation(
        &mut self,
        root: PathBuf,
        states: BuildStates,
        files: impl IntoIterator<Item = PathBuf>,
    ) {
        self.observations
            .insert(root, (states, files.into_iter().collect()));
    }

    /// Set a modification time or a filesystem error for a canonical path.
    pub fn set_modified(&mut self, path: PathBuf, time: Result<SystemTime, io::ErrorKind>) {
        self.times.insert(path, time);
    }

    /// Return the paths whose modification times have been requested.
    pub fn modified_paths(&self) -> Vec<PathBuf> {
        self.modified_paths.lock().clone()
    }
}

impl BuildSnapshotSource for MemoryBuildSnapshotSource {
    fn observe(
        &self,
        root: &Path,
        _config: Option<&ProjectConfig>,
    ) -> (BuildStates, FxHashSet<PathBuf>) {
        self.observations.get(root).cloned().unwrap_or_default()
    }

    fn modified(&self, path: &Path) -> io::Result<SystemTime> {
        self.modified_paths.lock().push(path.to_path_buf());
        self.times
            .get(path)
            .copied()
            .unwrap_or(Err(io::ErrorKind::NotFound))
            .map_err(io::Error::from)
    }
}
