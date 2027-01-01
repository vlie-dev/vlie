// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which folders were never synced (REQ-9953).

use std::path::Path;

use super::{detect_build_system, model_file};
use vlie_project_model::wrapper::BuildSystem;

/// Whether `root` holds a Maven, Gradle, or Bazel descriptor and no synced
/// model, so its dependencies are unknown until a first sync (REQ-9953). A
/// model that exists but can't be read counts as synced.
#[must_use]
pub fn needs_first_sync(root: &Path) -> bool {
    !matches!(detect_build_system(root), BuildSystem::Unknown)
        && matches!(
            root.join(model_file::PROJECT_CONFIG_PATH).try_exists(),
            Ok(false)
        )
}
