// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source root registry: maps file paths to source roots and durability levels.

use std::path::{Path, PathBuf};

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
    /// Sorted longest-first so the first match is the most specific root.
    roots: Vec<(PathBuf, SourceRootId, FileDurability)>,
}

impl SourceRootRegistry {
    /// Create an empty registry.
    pub fn new() -> Self {
        Self { roots: Vec::new() }
    }

    /// Register a source root with a durability classification.
    pub fn add(&mut self, path: PathBuf, id: SourceRootId, durability: FileDurability) {
        let canonical = crate::Vfs::canonical_path(&path);
        if canonical != path {
            self.roots.push((canonical, id, durability));
        }
        self.roots.push((path, id, durability));
        self.roots
            .sort_by_key(|b| std::cmp::Reverse(b.0.as_os_str().len()));
    }

    /// Determine which source root a file belongs to (longest prefix match).
    pub fn classify(&self, path: &Path) -> Option<(SourceRootId, FileDurability)> {
        self.roots
            .iter()
            .find(|(root_path, _, _)| path.starts_with(root_path))
            .map(|(_, id, dur)| (*id, *dur))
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
