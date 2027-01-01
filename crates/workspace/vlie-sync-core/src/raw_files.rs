// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Raw intermediate build-model files written before a sync publishes `.vlie/project.json`.

use std::path::{Path, PathBuf};

use crate::options::SyncError;

/// Where, under a build's root, a Gradle sync writes its raw extracted model
/// before post-processing and promotion.
pub const SYNC_OUTPUT: &str = ".vlie/sync-output.json";

/// Absolute or root-joined path of the raw sync output file under `root`.
#[must_use]
pub fn raw_output_path(root: &Path) -> PathBuf {
    vlie_core::join_path(root, Path::new(SYNC_OUTPUT))
}

/// Companion `sync-generation.json` path for Gradle's `output_path`.
#[must_use]
pub fn state_path_for(output_path: &Path) -> PathBuf {
    output_path.with_file_name("sync-generation.json")
}

/// Clear an earlier attempt's raw model and sidecar before starting another run.
///
/// # Errors
/// Returns [`SyncError::IoError`] if an existing file cannot be removed.
pub fn clear_raw_files(output_path: &Path) -> Result<(), SyncError> {
    remove_if_present(output_path)?;
    clear_generation_state(output_path)
}

/// Remove the generation state when the new outcome is empty.
///
/// # Errors
/// Returns [`SyncError::IoError`] if the sidecar cannot be removed.
pub fn clear_generation_state(output_path: &Path) -> Result<(), SyncError> {
    remove_if_present(&state_path_for(output_path))
}

fn remove_if_present(path: &Path) -> Result<(), SyncError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// Best-effort removal of `output_path` and its companion generation-state sidecar.
pub fn remove_raw_files(output_path: &Path) {
    let _ = std::fs::remove_file(output_path);
    let _ = std::fs::remove_file(state_path_for(output_path));
}

/// Filter `args` to keep only javac options and their option values, dropping
/// bare operand words that javac would interpret as source files.
#[must_use]
pub fn drop_operands(args: Vec<String>) -> Vec<String> {
    let mut kept = Vec::with_capacity(args.len());
    let mut value_next = false;
    for arg in args {
        if value_next {
            value_next = false;
            kept.push(arg);
            continue;
        }
        if arg.starts_with('-') || arg.starts_with('@') {
            value_next = vlie_core::javac_option_takes_value(&arg);
            kept.push(arg);
        }
    }
    kept
}
