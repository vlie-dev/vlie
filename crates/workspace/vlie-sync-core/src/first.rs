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

#[cfg(test)]
mod tests {
    use super::*;

    /// REQ-9953: each Maven, Gradle, and Bazel descriptor marks a folder as
    /// needing its first sync until a model is written.
    #[test]
    fn a_descriptor_without_a_model_needs_a_first_sync() {
        for descriptor in [
            "pom.xml",
            "build.gradle",
            "build.gradle.kts",
            "settings.gradle",
            "settings.gradle.kts",
            "MODULE.bazel",
            "WORKSPACE.bazel",
            "WORKSPACE",
        ] {
            let dir = tempfile::tempdir().unwrap();
            assert!(!needs_first_sync(dir.path()));
            std::fs::write(dir.path().join(descriptor), "").unwrap();
            assert!(needs_first_sync(dir.path()), "{descriptor}");
            std::fs::create_dir(dir.path().join(".vlie")).unwrap();
            std::fs::write(dir.path().join(model_file::PROJECT_CONFIG_PATH), "{}").unwrap();
            assert!(!needs_first_sync(dir.path()), "{descriptor}");
        }
    }
}
