// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Convention discovery in an isolated, confined worker process.

use vlie_test_support as _;

#[cfg(unix)]
#[test]
fn discovery_ignores_outside_descriptors_modules_and_source_roots() {
    use std::{fs, os::unix::fs::symlink};
    use vlie_project_model::{ConventionModule, ProjectConfig, detect_project};

    let workspace = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = workspace.path().canonicalize().unwrap();
    let outside = outside.path().canonicalize().unwrap();
    fs::write(
        outside.join("build.gradle"),
        "sourceCompatibility = '8'\nkotlinOptions.languageVersion = '2.1'",
    )
    .unwrap();
    fs::create_dir_all(outside.join("src/main/java")).unwrap();
    fs::create_dir_all(outside.join("src/main/kotlin")).unwrap();
    fs::write(root.join("settings.gradle"), "").unwrap();
    fs::create_dir_all(root.join("src/main")).unwrap();
    symlink(outside.join("build.gradle"), root.join("build.gradle")).unwrap();
    symlink(&outside, root.join("module")).unwrap();
    symlink(outside.join("src/main/java"), root.join("src/main/java")).unwrap();
    symlink(
        outside.join("src/main/kotlin"),
        root.join("src/main/kotlin"),
    )
    .unwrap();

    // The filesystem policy is process-local, so this test has its own integration binary.
    vlie_runtime::filesystem::install(root.clone(), vec![]).unwrap();
    let model = detect_project(&root).unwrap();
    assert_eq!(model.modules.len(), 1);
    assert_eq!(model.modules[0].java_version, None);
    assert_eq!(model.modules[0].kotlin_version, None);
    assert!(model.modules[0].source_roots.is_empty());
    assert_eq!(
        ConventionModule::from_source(&vlie_project_model::discovery::DiskWorkspaceSource, &root)
            .java_version,
        None
    );
    assert_eq!(
        ProjectConfig::build_descriptor(&root, None),
        Some(root.join("settings.gradle"))
    );
    assert!(detect_project(&outside).is_none());
}
