// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Outside-system operations for one model extraction and its publication.

use std::io;
use std::path::Path;
use std::time::SystemTime;

use rustc_hash::FxHashSet;
use vlie_sync_inputs::hashes::BuildStates;
use vlie_sync_inputs::inputs::{BuildSnapshotSource, DiskBuildSnapshotSource};

use crate::config::ProjectConfig;
use crate::model_file::{self, ProjectConfigError};
use crate::options::{SyncError, SyncOptions};
use crate::run::{self, RunRecord, SyncLockGuard};

/// The exclusive lease on a build's publication state. An adapter keeps
/// the root locked until the lease is dropped.
pub trait SyncLease {}

impl SyncLease for SyncLockGuard {}

/// Build snapshots, run and model publication records, and raw artifacts
/// read or written during an extraction attempt. The driver owns the retry,
/// recovery and publication decisions; the storage source performs effects.
pub trait SyncAttemptStore: BuildSnapshotSource {
    /// Clock instant at the start of an attempt.
    fn now(&self) -> SystemTime;

    /// Acquire the root's publication lease, waiting until available or
    /// cancellation of `options`.
    ///
    /// # Errors
    /// Returns a lock error or cancellation.
    fn lock(&self, root: &Path, options: &SyncOptions) -> Result<Box<dyn SyncLease>, SyncError>;

    /// The published project model at this root, when present.
    ///
    /// # Errors
    /// Returns an error for an unreadable or invalid project model.
    fn load_model(&self, root: &Path) -> Result<Option<ProjectConfig>, ProjectConfigError>;

    /// Publish the complete model atomically, retaining its working set as
    /// appropriate, and return the model actually written.
    ///
    /// # Errors
    /// Returns a validation, serialization or filesystem error.
    fn publish_model(&self, root: &Path, model: ProjectConfig) -> Result<ProjectConfig, SyncError>;

    /// Discard the published model and return its working set.
    ///
    /// # Errors
    /// Returns a filesystem error when the old model cannot be removed.
    fn discard_model(&self, root: &Path) -> Result<Vec<String>, SyncError>;

    /// The last run recorded at this root, when readable.
    fn read_record(&self, root: &Path) -> Option<RunRecord>;

    /// Atomically replace a root's last-run record.
    ///
    /// # Errors
    /// Returns an I/O error when publication of the record fails.
    fn write_record(&self, root: &Path, record: &RunRecord) -> io::Result<()>;

    /// Remove the last-run record, where possible.
    fn remove_record(&self, root: &Path);

    /// Whether a raw model artifact is present for recovery.
    fn raw_model_present(&self, path: &Path) -> bool;

    /// Remove a raw model artifact and its companion generation state.
    ///
    /// # Errors
    /// Returns a filesystem error if a non-missing artifact cannot be
    /// removed.
    fn clear_raw_model(&self, path: &Path) -> Result<(), SyncError>;

    /// Best-effort cleanup of a completed or discarded attempt's raw model.
    fn remove_raw_model(&self, path: &Path);
}

/// Production storage adapter for the local build and model filesystem.
pub struct DiskSyncAttemptStore;

impl BuildSnapshotSource for DiskSyncAttemptStore {
    fn observe(
        &self,
        root: &Path,
        config: Option<&ProjectConfig>,
    ) -> (BuildStates, FxHashSet<std::path::PathBuf>) {
        DiskBuildSnapshotSource.observe(root, config)
    }

    fn modified(&self, path: &Path) -> io::Result<SystemTime> {
        DiskBuildSnapshotSource.modified(path)
    }
}

impl SyncAttemptStore for DiskSyncAttemptStore {
    fn now(&self) -> SystemTime {
        SystemTime::now()
    }

    fn lock(&self, root: &Path, options: &SyncOptions) -> Result<Box<dyn SyncLease>, SyncError> {
        Ok(Box::new(run::await_sync_lock(root, options)?))
    }

    fn load_model(&self, root: &Path) -> Result<Option<ProjectConfig>, ProjectConfigError> {
        model_file::load_project_config(root)
    }

    fn publish_model(&self, root: &Path, model: ProjectConfig) -> Result<ProjectConfig, SyncError> {
        model_file::write_synced(root, model)
    }

    fn discard_model(&self, root: &Path) -> Result<Vec<String>, SyncError> {
        model_file::discard_project_config(root)
    }

    fn read_record(&self, root: &Path) -> Option<RunRecord> {
        run::load_run(root)
    }

    fn write_record(&self, root: &Path, record: &RunRecord) -> io::Result<()> {
        run::write_run(root, record)
    }

    fn remove_record(&self, root: &Path) {
        run::remove_run(root);
    }

    fn raw_model_present(&self, path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
    }

    fn clear_raw_model(&self, path: &Path) -> Result<(), SyncError> {
        crate::raw_files::clear_raw_files(path)
    }

    fn remove_raw_model(&self, path: &Path) {
        crate::raw_files::remove_raw_files(path);
    }
}
