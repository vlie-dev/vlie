// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;
use vlie_project_model::convention::{
    SourceLanguage, SourceRootEntry, SourceRootKind, detect_source_roots,
};

fn create_dir(dir: &Path, subdir: &str) {
    fs::create_dir_all(dir.join(subdir)).unwrap();
}

#[test]
fn detect_java_source_and_test() {
    let dir = TempDir::new().unwrap();
    create_dir(dir.path(), "src/main/java");
    create_dir(dir.path(), "src/test/java");

    let roots = detect_source_roots(dir.path());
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
    let dir = TempDir::new().unwrap();
    create_dir(dir.path(), "src/main/kotlin");
    create_dir(dir.path(), "src/test/kotlin");

    let roots = detect_source_roots(dir.path());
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
    let dir = TempDir::new().unwrap();
    create_dir(dir.path(), "src/main/java");
    create_dir(dir.path(), "src/main/kotlin");

    let roots = detect_source_roots(dir.path());
    assert_eq!(roots.len(), 2);
}

#[test]
fn detect_resources() {
    let dir = TempDir::new().unwrap();
    create_dir(dir.path(), "src/main/resources");
    create_dir(dir.path(), "src/test/resources");

    let roots = detect_source_roots(dir.path());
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
    let dir = TempDir::new().unwrap();
    create_dir(dir.path(), "src/main/java");
    create_dir(dir.path(), "src/main/kotlin");
    create_dir(dir.path(), "src/test/java");
    create_dir(dir.path(), "src/test/kotlin");
    create_dir(dir.path(), "src/main/resources");
    create_dir(dir.path(), "src/test/resources");

    let roots = detect_source_roots(dir.path());
    assert_eq!(roots.len(), 6);
}

#[test]
fn detect_nonexistent() {
    let dir = TempDir::new().unwrap();

    let roots = detect_source_roots(dir.path());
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
    let dir = TempDir::new().unwrap();
    create_dir(dir.path(), "src/test/java");
    create_dir(dir.path(), "src/test/kotlin");

    let roots = detect_source_roots(dir.path());
    assert_eq!(roots.len(), 2);
    assert!(roots.iter().all(|r| r.kind == SourceRootKind::Test));
}

#[test]
fn detect_only_resources() {
    let dir = TempDir::new().unwrap();
    create_dir(dir.path(), "src/main/resources");

    let roots = detect_source_roots(dir.path());
    assert_eq!(roots.len(), 1);
    let root = &roots[0];
    assert_eq!(root.kind, SourceRootKind::Resource);
    assert!(root.language.is_none());
}

#[test]
fn source_root_paths_are_absolute() {
    let dir = TempDir::new().unwrap();
    create_dir(dir.path(), "src/main/java");
    create_dir(dir.path(), "src/main/kotlin");

    let roots = detect_source_roots(dir.path());
    assert!(roots.iter().all(|r| r.path.is_absolute()));
}

#[test]
fn source_root_paths_join_correctly() {
    let dir = TempDir::new().unwrap();
    create_dir(dir.path(), "src/test/resources");

    let roots = detect_source_roots(dir.path());
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].path, dir.path().join("src/test/resources"));
}

#[test]
fn detect_java_only() {
    let dir = TempDir::new().unwrap();
    create_dir(dir.path(), "src/main/java");

    let roots = detect_source_roots(dir.path());
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].kind, SourceRootKind::Source);
    assert_eq!(roots[0].language, Some(SourceLanguage::Java));
}

#[test]
fn detect_kotlin_only() {
    let dir = TempDir::new().unwrap();
    create_dir(dir.path(), "src/main/kotlin");

    let roots = detect_source_roots(dir.path());
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].kind, SourceRootKind::Source);
    assert_eq!(roots[0].language, Some(SourceLanguage::Kotlin));
}
