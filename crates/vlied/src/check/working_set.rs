// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Working-set module selection for batch and scoped checks (`REQ-9907`).

use std::path::Path;

use vlie_common::FileId;
use vlie_salsa::{DiagnosticsConfig, VlieDatabase};

/// The working-set module selection for `project_dir` (`REQ-9907`).
///
/// Unrestricted when no project model is present, the model fails to load
/// (workspace load already warned), or `working_set` is empty.
pub(crate) fn working_set_of(project_dir: &Path) -> vlie_workspace::WorkingSet {
    match vlie_project::load_project_config(project_dir) {
        Ok(Some(model)) => vlie_workspace::WorkingSet::from_config(&model),
        Ok(None) => vlie_workspace::WorkingSet::unrestricted(),
        Err(error) => {
            tracing::debug!(
                project_dir = %project_dir.display(),
                error = %error,
                "could not read project model for working set; falling back to unrestricted"
            );
            vlie_workspace::WorkingSet::unrestricted()
        }
    }
}

/// Filter `files` to those whose module is admitted by `working_set`
/// (`REQ-9907`).
pub(crate) fn in_working_set_with(
    db: &VlieDatabase,
    working_set: &vlie_workspace::WorkingSet,
    files: &[FileId],
) -> Vec<FileId> {
    if working_set.is_unrestricted() {
        return files.to_vec();
    }
    let Some(assignments) = db.module_assignments() else {
        return files.to_vec();
    };
    files
        .iter()
        .copied()
        .filter(|&file| working_set.includes_module(assignments.module_of(db, file).as_deref()))
        .collect()
}

/// The files of `files` whose module is in the project model's working set
/// (`REQ-9907`).
pub(crate) fn in_working_set(
    db: &VlieDatabase,
    project_dir: &Path,
    files: &[FileId],
) -> Vec<FileId> {
    in_working_set_with(db, &working_set_of(project_dir), files)
}

/// Select the ordinary batch check's working set, including its severity shortcut.
pub(crate) fn working_set_for_check(
    db: &VlieDatabase,
    project_dir: &Path,
    files: &[FileId],
    config: DiagnosticsConfig,
) -> Vec<FileId> {
    let working_set = working_set_of(project_dir);
    crate::scope::working_set_targets(db, &working_set, files, config)
}
