// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_project_model::BuildSystem;
use vlie_sync_core::{detect_build_system, selected_build_system};

#[test]
fn directory_named_pom_or_build_gradle_is_not_selected_as_build_system() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("pom.xml")).unwrap();
    std::fs::create_dir(dir.path().join("build.gradle")).unwrap();
    assert_eq!(detect_build_system(dir.path()), BuildSystem::Unknown);
    assert_eq!(
        selected_build_system(dir.path(), None, None),
        BuildSystem::Unknown
    );
}
