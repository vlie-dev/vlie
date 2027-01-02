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

#[test]
fn sync_selection_prefers_named_tool_then_recorded_supported_tool_then_descriptors() {
    use std::path::Path;
    use vlie_sync_core::selection::{detect_build_system_from, selected_build_system_from};
    use vlie_sync_core::{BuildTool, ProjectConfig};
    use vlie_test_mocks::MemoryWorkspaceSource;
    let root = Path::new("/virtual/build");
    let mut source = MemoryWorkspaceSource::new(root);
    for (tool, expected) in [
        (BuildTool::Maven, BuildSystem::Maven),
        (BuildTool::Gradle, BuildSystem::Gradle),
        (BuildTool::Bazel, BuildSystem::Bazel),
    ] {
        assert_eq!(
            selected_build_system_from(&source, root, Some(tool), None),
            expected
        );
    }
    let mut model: ProjectConfig = serde_json::from_str(r#"{"version":4,"modules":[]}"#).unwrap();
    source.file(root.join("WORKSPACE"), "");
    assert_eq!(detect_build_system_from(&source, root), BuildSystem::Bazel);
    source.file(root.join("pom.xml"), "");
    assert_eq!(detect_build_system_from(&source, root), BuildSystem::Maven);
    source.file(root.join("settings.gradle.kts"), "");
    assert_eq!(detect_build_system_from(&source, root), BuildSystem::Gradle);
    for (recorded, expected) in [
        ("maven", BuildSystem::Maven),
        ("gradle", BuildSystem::Gradle),
        ("bazel", BuildSystem::Bazel),
        ("unknown", BuildSystem::Gradle),
    ] {
        model.build_system = Some(recorded.into());
        assert_eq!(
            selected_build_system_from(&source, root, None, Some(&model)),
            expected
        );
    }
    model.build_system = Some("maven".into());
    assert_eq!(
        selected_build_system_from(&source, root, Some(BuildTool::Bazel), Some(&model)),
        BuildSystem::Bazel
    );
}

#[test]
fn sync_selection_distinguishes_wrapper_fallback_from_descriptor_detection() {
    use std::path::Path;
    use vlie_sync_core::ProjectConfig;
    use vlie_sync_core::selection::{
        build_tool_display, detect_build_system_from, selected_build_system_from,
    };
    use vlie_test_mocks::MemoryWorkspaceSource;
    let root = Path::new("/virtual/build");
    let mut source = MemoryWorkspaceSource::new(root);
    let mut model: ProjectConfig =
        serde_json::from_str(r#"{"version":4,"modules":[],"build_system":"bazel"}"#).unwrap();
    source.directory(root.join("build.gradle"));
    source.directory(root.join("pom.xml"));
    source.file(root.join("workspace"), "");
    source.case_alias(root.join("WORKSPACE"), root.join("workspace"));
    assert_eq!(
        detect_build_system_from(&source, root),
        BuildSystem::Unknown
    );
    assert_eq!(
        selected_build_system_from(&source, root, None, Some(&model)),
        BuildSystem::Unknown
    );
    source.file(root.join("mvnw.cmd"), "");
    assert_eq!(
        selected_build_system_from(&source, root, None, Some(&model)),
        BuildSystem::Maven
    );
    source.file(root.join("gradlew.bat"), "");
    assert_eq!(
        detect_build_system_from(&source, root),
        BuildSystem::Unknown
    );
    assert_eq!(
        selected_build_system_from(&source, root, None, None),
        BuildSystem::Gradle
    );
    model.build_system = Some("maven".into());
    assert_eq!(
        selected_build_system_from(&source, root, None, Some(&model)),
        BuildSystem::Maven
    );
    source.file(root.join("WORKSPACE.bazel"), "");
    assert_eq!(
        selected_build_system_from(&source, root, None, None),
        BuildSystem::Bazel
    );
    assert_eq!(
        build_tool_display(BuildSystem::Unknown, Some("maven")),
        "Maven"
    );
    assert_eq!(
        build_tool_display(BuildSystem::Unknown, Some("bazel")),
        "Bazel"
    );
    assert_eq!(build_tool_display(BuildSystem::Unknown, None), "Gradle");
    assert_eq!(
        build_tool_display(BuildSystem::Gradle, Some("bazel")),
        "Gradle"
    );
}

#[test]
fn disk_and_memory_selection_agree_on_descriptor_and_wrapper_precedence() {
    use vlie_sync_core::selection::{detect_build_system_from, selected_build_system_from};
    use vlie_test_mocks::MemoryWorkspaceSource;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut source = MemoryWorkspaceSource::new(root);
    for (file, expected_detected, expected_selected) in [
        ("mvnw", BuildSystem::Unknown, BuildSystem::Maven),
        ("WORKSPACE.bazel", BuildSystem::Bazel, BuildSystem::Bazel),
        ("pom.xml", BuildSystem::Maven, BuildSystem::Maven),
        ("build.gradle.kts", BuildSystem::Gradle, BuildSystem::Gradle),
    ] {
        std::fs::write(root.join(file), "").unwrap();
        source.file(root.join(file), "");
        assert_eq!(detect_build_system(root), expected_detected);
        assert_eq!(detect_build_system_from(&source, root), expected_detected);
        assert_eq!(selected_build_system(root, None, None), expected_selected);
        assert_eq!(
            selected_build_system_from(&source, root, None, None),
            expected_selected
        );
    }
}
