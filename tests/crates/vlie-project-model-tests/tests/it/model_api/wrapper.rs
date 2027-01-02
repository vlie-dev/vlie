// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_project_model::wrapper::{has_gradle_wrapper_from, has_maven_wrapper_from};
use vlie_test_mocks::MemoryWorkspaceSource;

#[test]
fn check_has_gradle_wrapper() {
    let root = std::path::absolute("virtual-gradle-wrapper").unwrap();
    for name in ["gradlew", "gradlew.bat"] {
        let mut source = MemoryWorkspaceSource::new(root.clone());
        source.file(root.join(name), "");
        assert!(has_gradle_wrapper_from(&source, &root));
    }
}

#[test]
fn check_has_maven_wrapper() {
    let root = std::path::absolute("virtual-maven-wrapper").unwrap();
    for name in ["mvnw", "mvnw.cmd"] {
        let mut source = MemoryWorkspaceSource::new(root.clone());
        source.file(root.join(name), "");
        assert!(has_maven_wrapper_from(&source, &root));
    }
}

#[test]
fn has_gradle_wrapper_false_when_none_or_directory() {
    let root = std::path::absolute("virtual-gradle-wrapper").unwrap();
    let mut source = MemoryWorkspaceSource::new(root.clone());
    assert!(!has_gradle_wrapper_from(&source, &root));
    source.directory(root.join("gradlew"));
    source.special(root.join("gradlew.bat"));
    assert!(!has_gradle_wrapper_from(&source, &root));
}

#[test]
fn has_maven_wrapper_false_when_none_or_directory() {
    let root = std::path::absolute("virtual-maven-wrapper").unwrap();
    let mut source = MemoryWorkspaceSource::new(root.clone());
    assert!(!has_maven_wrapper_from(&source, &root));
    source.directory(root.join("mvnw"));
    source.special(root.join("mvnw.cmd"));
    assert!(!has_maven_wrapper_from(&source, &root));
}
