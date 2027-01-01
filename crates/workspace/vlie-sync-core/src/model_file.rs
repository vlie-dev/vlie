// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reading, validating, and atomically publishing `.vlie/project.json` with [`SyncError`] mapping.

use std::path::Path;

use vlie_project_model::model::ProjectConfig;
use vlie_project_model::model_file::{
    ModelWriteError, discard_project_config_raw, write_project_config_raw, write_synced_raw,
};

pub use vlie_project_model::model_file::{
    ModelError, PROJECT_CONFIG_PATH, ProjectConfigError, load_project_config,
    load_project_config_with, read_model_at, read_model_with_scope,
};

use crate::options::SyncError;

fn map_write_error(error: ModelWriteError) -> SyncError {
    match error {
        ModelWriteError::Io(io) => SyncError::IoError(io),
        ModelWriteError::Serialize(msg) => SyncError::WriteError(msg),
        ModelWriteError::Invalid(violation) => SyncError::InvalidModel(violation),
    }
}

/// Write `config` to `.vlie/project.json` under `root`.
///
/// # Errors
///
/// [`SyncError::IoError`] when the directory or the file can't be written,
/// [`SyncError::WriteError`] when the model doesn't serialize, and
/// [`SyncError::InvalidModel`] when it breaks a rule [`load_project_config`]
/// enforces, in which case nothing is written.
pub fn write_project_config(root: &Path, config: &ProjectConfig) -> Result<(), SyncError> {
    write_project_config_raw(root, config).map_err(map_write_error)
}

/// Write the model a sync built to `.vlie/project.json` under `root` and return
/// it as written (preserving any existing working set).
///
/// # Errors
///
/// Returns the same errors as [`write_project_config`].
pub fn write_synced(root: &Path, config: ProjectConfig) -> Result<ProjectConfig, SyncError> {
    write_synced_raw(root, config).map_err(map_write_error)
}

/// Remove the model an earlier sync left under `root` and return the working set it named.
///
/// # Errors
///
/// [`SyncError::IoError`] when the model is present and cannot be removed.
pub fn discard_project_config(root: &Path) -> Result<Vec<String>, SyncError> {
    discard_project_config_raw(root).map_err(map_write_error)
}
