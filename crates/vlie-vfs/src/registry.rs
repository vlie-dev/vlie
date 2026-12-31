// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source root registry: maps file paths to source roots and durability levels.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashMap;

/// Identifies a source root (a directory tree with a shared durability classification).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SourceRootId(pub u32);

impl SourceRootId {
    /// Create a new source root id from a raw index.
    pub fn new(id: u32) -> Self {
        Self(id)
    }

    /// Return the raw index value.
    pub fn index(self) -> u32 {
        self.0
    }
}

/// Durability classification for Salsa inputs. Mirrors `salsa::Durability` without
/// requiring vlie-vfs to depend on Salsa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileDurability {
    /// Editor overlay content — changes on every keystroke.
    Low,
    /// Project source files — change on save or watcher event.
    Medium,
    /// JDK stubs or dependency JARs — never change during session.
    High,
}

/// Maps file paths to source roots via longest-prefix matching.
///
/// Populated during startup from the project model. The `classify` method
/// is the sole input to durability determination in the change pipeline.
pub struct SourceRootRegistry {
    /// The first registered classification of each canonical root or alias.
    roots: FxHashMap<PathBuf, (SourceRootId, FileDurability)>,
}

impl SourceRootRegistry {
    /// Create an empty registry.
    pub fn new() -> Self {
        Self {
            roots: FxHashMap::default(),
        }
    }

    /// Register a source root with a durability classification.
    pub fn add(&mut self, path: PathBuf, id: SourceRootId, durability: FileDurability) {
        let canonical = crate::Vfs::canonical_path(&path);
        if canonical != path {
            self.roots.entry(canonical).or_insert((id, durability));
        }
        self.roots.entry(path).or_insert((id, durability));
    }

    /// Determine which source root a file belongs to (longest prefix match).
    pub fn classify(&self, path: &Path) -> Option<(SourceRootId, FileDurability)> {
        path.ancestors()
            .find_map(|ancestor| self.roots.get(ancestor).copied())
    }
}

impl Default for SourceRootRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
