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
