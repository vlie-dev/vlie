// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_vfs::{FileDurability, SourceRootId, SourceRootRegistry};

#[test]
fn review_source_root_lookup_keeps_first_match_and_component_boundaries() {
    let mut registry = SourceRootRegistry::new();
    registry.add(
        PathBuf::from("/project/src"),
        SourceRootId::new(1),
        FileDurability::High,
    );
    registry.add(
        PathBuf::from("/project/src"),
        SourceRootId::new(2),
        FileDurability::Low,
    );
    registry.add(
        PathBuf::from("/project"),
        SourceRootId::new(3),
        FileDurability::Medium,
    );
    assert_eq!(
        registry.classify(Path::new("/project/src/A.kt")),
        Some((SourceRootId::new(1), FileDurability::High))
    );
    assert_eq!(
        registry.classify(Path::new("/project/src-other/B.java")),
        Some((SourceRootId::new(3), FileDurability::Medium))
    );
}

#[test]
fn classify_longest_prefix() {
    let mut reg = SourceRootRegistry::new();
    reg.add(
        PathBuf::from("/project/src"),
        SourceRootId::new(0),
        FileDurability::Medium,
    );
    reg.add(
        PathBuf::from("/project/src/generated"),
        SourceRootId::new(1),
        FileDurability::High,
    );

    let (id, dur) = reg
        .classify(Path::new("/project/src/generated/Foo.java"))
        .unwrap();
    assert_eq!(id, SourceRootId::new(1));
    assert_eq!(dur, FileDurability::High);

    let (id, dur) = reg
        .classify(Path::new("/project/src/main/Foo.java"))
        .unwrap();
    assert_eq!(id, SourceRootId::new(0));
    assert_eq!(dur, FileDurability::Medium);
}

#[test]
fn classify_no_match() {
    let reg = SourceRootRegistry::new();
    assert!(reg.classify(Path::new("/unregistered/file.java")).is_none());
}

#[test]
fn source_root_itself_and_ancestor_registration_are_classified() {
    use std::path::Path;
    let mut registry = SourceRootRegistry::new();
    let root = std::path::PathBuf::from("/workspace");
    let parent = SourceRootId::new(5);
    let child = SourceRootId::new(6);
    registry.add(root.clone(), parent, FileDurability::High);
    registry.add(root.join("src"), child, FileDurability::Low);
    assert_eq!(
        registry.classify(&root),
        Some((parent, FileDurability::High))
    );
    assert_eq!(
        registry.classify(&root.join("src")),
        Some((child, FileDurability::Low))
    );
    assert_eq!(
        registry.classify(&root.join("src2/A.java")),
        Some((parent, FileDurability::High))
    );
    assert_eq!(registry.classify(Path::new("")), None);
}

#[cfg(unix)]
#[test]
fn registry_accepts_both_a_symlinked_root_and_its_canonical_spelling() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("real");
    std::fs::create_dir(&root).unwrap();
    let alias = tmp.path().join("alias");
    std::os::unix::fs::symlink(&root, &alias).unwrap();
    let mut registry = SourceRootRegistry::new();
    let id = SourceRootId::new(2);
    registry.add(alias.clone(), id, FileDurability::High);
    assert_eq!(
        registry.classify(&alias.join("A.java")),
        Some((id, FileDurability::High))
    );
    let canonical = root.canonicalize().unwrap();
    assert_eq!(
        registry.classify(&canonical.join("A.java")),
        Some((id, FileDurability::High))
    );
}

#[test]
fn empty_and_filesystem_root_registrations_respect_relative_path_boundaries() {
    let mut registry = SourceRootRegistry::new();
    let relative = SourceRootId::new(1);
    let absolute = SourceRootId::new(2);
    registry.add(PathBuf::new(), relative, FileDurability::Low);
    registry.add(PathBuf::from("/"), absolute, FileDurability::High);
    assert_eq!(
        registry.classify(Path::new("")),
        Some((relative, FileDurability::Low))
    );
    assert_eq!(
        registry.classify(Path::new("relative/A.kt")),
        Some((relative, FileDurability::Low))
    );
    assert_eq!(
        registry.classify(Path::new("/")),
        Some((absolute, FileDurability::High))
    );
    assert_eq!(
        registry.classify(Path::new("/other/A.java")),
        Some((absolute, FileDurability::High))
    );
}
