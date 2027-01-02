// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use vlie_project_model::convention::{SourceLanguage, SourceRootEntry, SourceRootKind};
use vlie_project_model::detector::ConventionModule;
use vlie_test_mocks::MemoryWorkspaceSource;

fn workspace() -> (PathBuf, MemoryWorkspaceSource) {
    let root = std::path::absolute("virtual-conventions").unwrap();
    let source = MemoryWorkspaceSource::new(root.clone());
    (root, source)
}

#[test]
fn detect_java_source_and_test() {
    let (root, mut source) = workspace();
    source.directory(root.join("src/main/java"));
    source.directory(root.join("src/test/java"));

    let roots = ConventionModule::from_source(&source, &root).source_roots;
    assert_eq!(roots.len(), 2);
    assert!(
        roots
            .iter()
            .any(|r| r.kind == SourceRootKind::Source && r.language == Some(SourceLanguage::Java))
    );
    assert!(
        roots
            .iter()
            .any(|r| r.kind == SourceRootKind::Test && r.language == Some(SourceLanguage::Java))
    );
}

#[test]
fn detect_kotlin_source_and_test() {
    let (root, mut source) = workspace();
    source.directory(root.join("src/main/kotlin"));
    source.directory(root.join("src/test/kotlin"));

    let roots = ConventionModule::from_source(&source, &root).source_roots;
    assert_eq!(roots.len(), 2);
    assert!(roots.iter().any(
        |r| r.kind == SourceRootKind::Source && r.language == Some(SourceLanguage::Kotlin)
    ));
    assert!(
        roots
            .iter()
            .any(|r| r.kind == SourceRootKind::Test && r.language == Some(SourceLanguage::Kotlin))
    );
}

#[test]
fn detect_mixed_java_and_kotlin() {
    let (root, mut source) = workspace();
    source.directory(root.join("src/main/java"));
    source.directory(root.join("src/main/kotlin"));

    let roots = ConventionModule::from_source(&source, &root).source_roots;
    assert_eq!(roots.len(), 2);
}

#[test]
fn detect_resources() {
    let (root, mut source) = workspace();
    source.directory(root.join("src/main/resources"));
    source.directory(root.join("src/test/resources"));

    let roots = ConventionModule::from_source(&source, &root).source_roots;
    assert_eq!(roots.len(), 2);
    assert!(
        roots
            .iter()
            .any(|r| r.kind == SourceRootKind::Resource && r.language.is_none())
    );
    assert!(
        roots
            .iter()
            .any(|r| r.kind == SourceRootKind::TestResource && r.language.is_none())
    );
}

#[test]
fn detect_all_conventions() {
    let (root, mut source) = workspace();
    source.directory(root.join("src/main/java"));
    source.directory(root.join("src/main/kotlin"));
    source.directory(root.join("src/test/java"));
    source.directory(root.join("src/test/kotlin"));
    source.directory(root.join("src/main/resources"));
    source.directory(root.join("src/test/resources"));

    let roots = ConventionModule::from_source(&source, &root).source_roots;
    assert_eq!(roots.len(), 6);
}

#[test]
fn detect_nonexistent() {
    let (root, source) = workspace();

    let roots = ConventionModule::from_source(&source, &root).source_roots;
    assert!(roots.is_empty());
}

#[test]
fn source_root_entry_new() {
    let path = PathBuf::from("/foo/bar");
    let entry = SourceRootEntry::new(
        path.clone(),
        SourceRootKind::Source,
        Some(SourceLanguage::Java),
    );
    assert_eq!(entry.path, path);
    assert_eq!(entry.kind, SourceRootKind::Source);
    assert_eq!(entry.language, Some(SourceLanguage::Java));
    assert!(!entry.generated);
    assert!(entry.package_prefix.is_none());
    assert!(entry.excludes.is_empty());
}

#[test]
fn detect_only_test_source() {
    let (root, mut source) = workspace();
    source.directory(root.join("src/test/java"));
    source.directory(root.join("src/test/kotlin"));

    let roots = ConventionModule::from_source(&source, &root).source_roots;
    assert_eq!(roots.len(), 2);
    assert!(roots.iter().all(|r| r.kind == SourceRootKind::Test));
}

#[test]
fn detect_only_resources() {
    let (root, mut source) = workspace();
    source.directory(root.join("src/main/resources"));

    let roots = ConventionModule::from_source(&source, &root).source_roots;
    assert_eq!(roots.len(), 1);
    let root = &roots[0];
    assert_eq!(root.kind, SourceRootKind::Resource);
    assert!(root.language.is_none());
}

#[test]
fn source_root_paths_are_absolute() {
    let (root, mut source) = workspace();
    source.directory(root.join("src/main/java"));
    source.directory(root.join("src/main/kotlin"));

    let roots = ConventionModule::from_source(&source, &root).source_roots;
    assert!(roots.iter().all(|r| r.path.is_absolute()));
}

#[test]
fn source_root_paths_join_correctly() {
    let (root, mut source) = workspace();
    source.directory(root.join("src/test/resources"));

    let roots = ConventionModule::from_source(&source, &root).source_roots;
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].path, root.join("src/test/resources"));
}

#[test]
fn detect_java_only() {
    let (root, mut source) = workspace();
    source.directory(root.join("src/main/java"));

    let roots = ConventionModule::from_source(&source, &root).source_roots;
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].kind, SourceRootKind::Source);
    assert_eq!(roots[0].language, Some(SourceLanguage::Java));
}

#[test]
fn detect_kotlin_only() {
    let (root, mut source) = workspace();
    source.directory(root.join("src/main/kotlin"));

    let roots = ConventionModule::from_source(&source, &root).source_roots;
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].kind, SourceRootKind::Source);
    assert_eq!(roots[0].language, Some(SourceLanguage::Kotlin));
}
