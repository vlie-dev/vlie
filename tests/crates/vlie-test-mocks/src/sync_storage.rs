// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory run records, build snapshots, raw artifacts and publication
//! leases for exercising the sync driver's transactional decisions.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use parking_lot::{Condvar, Mutex};
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_project_model::ProjectConfig;
use vlie_sync_core::model_file::ProjectConfigError;
use vlie_sync_core::raw_files::state_path_for;
use vlie_sync_core::run::RunRecord;
use vlie_sync_core::storage::{SyncAttemptStore, SyncLease};
use vlie_sync_core::{SyncError, SyncOptions};
use vlie_sync_inputs::hashes::BuildStates;
use vlie_sync_inputs::inputs::BuildSnapshotSource;

use crate::build_snapshot::MemoryBuildSnapshotSource;

#[derive(Default)]
struct MemoryState {
    records: FxHashMap<PathBuf, RunRecord>,
    models: FxHashMap<PathBuf, ProjectConfig>,
    raw_files: FxHashSet<PathBuf>,
    fail_record: FxHashMap<PathBuf, io::ErrorKind>,
    fail_model: FxHashMap<PathBuf, io::ErrorKind>,
    writes: Vec<(PathBuf, RunRecord)>,
    published: Vec<PathBuf>,
}

#[derive(Default)]
struct Locks {
    held: Mutex<FxHashSet<PathBuf>>,
    released: Condvar,
}

struct Lease {
    locks: Arc<Locks>,
    root: PathBuf,
}

impl SyncLease for Lease {}

impl Drop for Lease {
    fn drop(&mut self) {
        self.locks.held.lock().remove(&self.root);
        self.locks.released.notify_all();
    }
}

/// Shared substitute for the driver storage port. It preserves publication
/// working sets and lease exclusivity, and scripts filesystem observations
/// and failures without accessing disk.
pub struct MemorySyncAttemptStore {
    state: Mutex<MemoryState>,
    snapshots: Mutex<MemoryBuildSnapshotSource>,
    model_snapshots: Mutex<FxHashMap<PathBuf, (BuildStates, FxHashSet<PathBuf>)>>,
    locks: Arc<Locks>,
    instant: SystemTime,
}

impl MemorySyncAttemptStore {
    /// A storage source whose attempt-start clock is fixed.
    pub fn new(instant: SystemTime) -> Self {
        Self {
            state: Mutex::new(MemoryState::default()),
            snapshots: Mutex::new(MemoryBuildSnapshotSource::default()),
            model_snapshots: Mutex::new(FxHashMap::default()),
            locks: Arc::new(Locks::default()),
            instant,
        }
    }

    /// Replace the observed build input states and canonical file paths.
    pub fn set_observation(
        &self,
        root: PathBuf,
        states: BuildStates,
        files: impl IntoIterator<Item = PathBuf>,
    ) {
        self.snapshots.lock().set_observation(root, states, files);
    }

    /// Script the additional inputs discovered when a model names them.
    /// A snapshot with no model continues to use `set_observation`.
    pub fn set_model_observation(
        &self,
        root: PathBuf,
        states: BuildStates,
        files: impl IntoIterator<Item = PathBuf>,
    ) {
        self.model_snapshots
            .lock()
            .insert(root, (states, files.into_iter().collect()));
    }

    /// Script the modification time or metadata error of an observed file.
    pub fn set_modified(&self, path: PathBuf, time: Result<SystemTime, io::ErrorKind>) {
        self.snapshots.lock().set_modified(path, time);
    }

    /// Register a pre-existing raw output or generation sidecar.
    pub fn raw_file(&self, path: impl Into<PathBuf>) {
        self.state.lock().raw_files.insert(path.into());
    }

    /// Fail the next record publication at `root` with an I/O error.
    pub fn fail_record_write(&self, root: PathBuf, error: io::ErrorKind) {
        self.state.lock().fail_record.insert(root, error);
    }

    /// Fail the next model publication at `root` with an I/O error.
    pub fn fail_model_write(&self, root: PathBuf, error: io::ErrorKind) {
        self.state.lock().fail_model.insert(root, error);
    }

    /// Every successful record write, in publication order.
    pub fn record_writes(&self) -> Vec<(PathBuf, RunRecord)> {
        self.state.lock().writes.clone()
    }

    /// Roots where models have been published, in publication order.
    pub fn model_publications(&self) -> Vec<PathBuf> {
        self.state.lock().published.clone()
    }

    /// Whether a root's publication lease is held.
    pub fn is_locked(&self, root: &Path) -> bool {
        self.locks.held.lock().contains(root)
    }

    /// Paths whose metadata was examined by snapshot verification.
    pub fn modified_paths(&self) -> Vec<PathBuf> {
        self.snapshots.lock().modified_paths()
    }
}

impl BuildSnapshotSource for MemorySyncAttemptStore {
    fn observe(
        &self,
        root: &Path,
        config: Option<&ProjectConfig>,
    ) -> (BuildStates, FxHashSet<PathBuf>) {
        if config.is_some()
            && let Some(observation) = self.model_snapshots.lock().get(root)
        {
            return observation.clone();
        }
        self.snapshots.lock().observe(root, config)
    }

    fn modified(&self, path: &Path) -> io::Result<SystemTime> {
        self.snapshots.lock().modified(path)
    }
}

impl SyncAttemptStore for MemorySyncAttemptStore {
    fn now(&self) -> SystemTime {
        self.instant
    }

    fn lock(&self, root: &Path, options: &SyncOptions) -> Result<Box<dyn SyncLease>, SyncError> {
        let mut held = self.locks.held.lock();
        loop {
            options.check_cancelled()?;
            if held.insert(root.to_path_buf()) {
                return Ok(Box::new(Lease {
                    locks: Arc::clone(&self.locks),
                    root: root.to_path_buf(),
                }));
            }
            self.locks
                .released
                .wait_for(&mut held, Duration::from_millis(20));
        }
    }

    fn load_model(&self, root: &Path) -> Result<Option<ProjectConfig>, ProjectConfigError> {
        Ok(self.state.lock().models.get(root).cloned())
    }

    fn publish_model(
        &self,
        root: &Path,
        mut model: ProjectConfig,
    ) -> Result<ProjectConfig, SyncError> {
        let mut state = self.state.lock();
        if let Some(error) = state.fail_model.remove(root) {
            return Err(SyncError::IoError(error.into()));
        }
        if model.working_set.is_empty()
            && let Some(previous) = state.models.get(root)
        {
            model.working_set.clone_from(&previous.working_set);
        }
        vlie_project_model::refinement::validate(&model)?;
        state.models.insert(root.to_path_buf(), model.clone());
        state.published.push(root.to_path_buf());
        Ok(model)
    }

    fn discard_model(&self, root: &Path) -> Result<Vec<String>, SyncError> {
        Ok(self
            .state
            .lock()
            .models
            .remove(root)
            .map_or_else(Vec::new, |model| model.working_set))
    }

    fn read_record(&self, root: &Path) -> Option<RunRecord> {
        self.state.lock().records.get(root).cloned()
    }

    fn write_record(&self, root: &Path, record: &RunRecord) -> io::Result<()> {
        let mut state = self.state.lock();
        if let Some(error) = state.fail_record.remove(root) {
            return Err(error.into());
        }
        state.records.insert(root.to_path_buf(), record.clone());
        state.writes.push((root.to_path_buf(), record.clone()));
        Ok(())
    }

    fn remove_record(&self, root: &Path) {
        self.state.lock().records.remove(root);
    }

    fn raw_model_present(&self, path: &Path) -> bool {
        self.state.lock().raw_files.contains(path)
    }

    fn clear_raw_model(&self, path: &Path) -> Result<(), SyncError> {
        self.remove_raw_model(path);
        Ok(())
    }

    fn remove_raw_model(&self, path: &Path) {
        let mut state = self.state.lock();
        state.raw_files.remove(path);
        state.raw_files.remove(&state_path_for(path));
    }
}
