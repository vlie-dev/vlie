// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Canonical path interning and physical compilation-view identities.

use std::ops::Bound;
use std::path::{Component, Path, PathBuf};

use vlie_core::{ContentHash, FileId, SnapshotIdentityNamespace};

use crate::types::{FileContent, FileLanguage, VfsEntry};

use super::{StoredFile, Vfs};

impl Vfs {
    /// Adds a view of `file`: a second id for the same file on disk, which a
    /// file several compilations compile gets for each compilation after its
    /// first.
    ///
    /// A view shares the file's path, content and overlay, and its path
    /// still interns to `file`, so [`Self::lookup`] answers the file and
    /// [`Self::ids_of`] answers the file and every view.
    ///
    /// # Panics
    ///
    /// Panics if `file` is not registered in this VFS or if the 31-bit
    /// [`FileId`] namespace is exhausted.
    pub fn add_view(&mut self, file: FileId) -> FileId {
        self.entries.add_view(file)
    }

    /// The file `id` is a view of, or `id` itself when it is no view.
    pub fn file_of(&self, id: FileId) -> FileId {
        self.entries.file_of(id)
    }

    /// `file` and each of its views, the file first.
    pub fn ids_of(&self, file: FileId) -> Vec<FileId> {
        self.entries.ids_of(file)
    }

    /// The canonical path of a file or one of its compilation views, or an
    /// empty path if `file` is not registered.
    pub fn file_path(&self, file: FileId) -> &Path {
        self.entries
            .entry(file)
            .map_or(Path::new(""), |stored| stored.path.as_path())
    }

    /// The physical identity of the source at a path, including aliases.
    pub fn lookup(&self, path: &Path) -> Option<FileId> {
        let canonical = self.canonicalize(path);
        self.path_interner.get(&canonical).copied()
    }

    /// The live physical files at or below an already canonical path.
    /// A file lookup is exact; a directory lookup visits only its subtree.
    pub fn files_at_or_under<'a>(
        &'a self,
        canonical: &'a Path,
    ) -> impl Iterator<Item = FileId> + 'a {
        self.live_paths
            .range::<Path, _>((Bound::Included(canonical), Bound::Unbounded))
            .take_while(move |(path, _)| path.starts_with(canonical))
            .map(|(_, id)| *id)
    }

    /// Look up a file by a path already in the canonical form
    /// [`Self::canonical_path`] returns, without calling into the filesystem.
    pub fn lookup_canonical(&self, canonical: &Path) -> Option<FileId> {
        self.held(canonical)
    }

    /// The file held at `canonical`, a path already in the form
    /// [`Self::canonical_path`] gives, which [`Self::lookup`] would ask the
    /// file system for again.
    pub(crate) fn held(&self, canonical: &Path) -> Option<FileId> {
        self.path_interner.get(canonical).copied()
    }

    /// Intern a source by canonical path, retaining its stable identity.
    pub fn intern_file(&mut self, path: impl AsRef<Path>, language: FileLanguage) -> FileId {
        let canonical = self.canonicalize(path.as_ref());
        self.intern_canonical(canonical, language)
    }

    /// Intern `path`, reusing `preferred` as its [`FileId`] only when the path
    /// is not yet interned and `preferred` is valid, already within this VFS's
    /// reserved allocator namespace, and unoccupied by any file or view.
    pub fn intern_file_with_id(
        &mut self,
        path: impl AsRef<Path>,
        language: FileLanguage,
        preferred: Option<FileId>,
    ) -> FileId {
        let canonical = self.canonicalize(path.as_ref());
        self.intern_known_canonical(canonical, language, preferred)
    }

    /// Advance the allocator past a validated [`SnapshotIdentityNamespace`] so
    /// newly allocated files and compilation views never steal preferred
    /// [`FileId`]s reserved for files interned later in the same scan.
    pub fn reserve_snapshot_namespace(&mut self, namespace: &SnapshotIdentityNamespace) {
        self.entries.reserve_snapshot_namespace(namespace);
    }

    /// Pre-allocate path-interner storage for `total` files so large
    /// bootstraps and sibling attaches avoid repeated rehashing.
    pub fn reserve(&mut self, total: usize) {
        if total > self.path_interner.len() {
            self.path_interner.reserve(total - self.path_interner.len());
        }
    }

    /// Intern an already-canonical path, reusing `preferred` only when it is
    /// valid, already inside this VFS's reserved allocator namespace (via
    /// [`Self::reserve_snapshot_namespace`] or a shared clone), and unoccupied.
    /// Unvalidated or out-of-range preferred IDs never advance the allocator.
    pub fn intern_known_canonical(
        &mut self,
        canonical: PathBuf,
        language: FileLanguage,
        preferred: Option<FileId>,
    ) -> FileId {
        if let Some(&id) = self.path_interner.get(&canonical) {
            return id;
        }

        let entry = VfsEntry::new(FileContent::Lazy, ContentHash::UNKNOWN, language);
        let id = self.entries.insert(
            preferred,
            StoredFile {
                path: canonical.clone(),
                entry,
            },
        );
        self.live_paths.insert(canonical.clone(), id);
        self.path_interner.insert(canonical, id);

        id
    }

    /// [`Self::intern_file`] for a path already in the form
    /// [`Self::canonical_path`] gives.
    pub(crate) fn intern_canonical(
        &mut self,
        canonical: PathBuf,
        language: FileLanguage,
    ) -> FileId {
        self.intern_known_canonical(canonical, language, None)
    }

    /// Resolve a path using the same canonical spelling as interning.
    pub(super) fn canonicalize(&self, path: &Path) -> PathBuf {
        Self::canonical_path(path)
    }

    /// `path` in the canonical form the VFS keys files by, with its longest
    /// existing ancestor canonicalized, so a path that doesn't exist, such
    /// as a file just deleted or one about to be created, still names the
    /// file through a symlinked directory, as `/var` names `/private/var` on
    /// macOS.
    pub fn canonical_path(path: &Path) -> PathBuf {
        if let Ok(found) = path.canonicalize() {
            return found;
        }
        let (resolved, collapsed_parent) = canonicalize_longest_ancestor(path);
        if collapsed_parent {
            resolved
                .canonicalize()
                .unwrap_or_else(|_| canonicalize_longest_ancestor(&resolved).0)
        } else {
            resolved
        }
    }

    /// Resolves path components left-to-right through existing directory
    /// symlinks before folding `.` and `..` or appending missing trailing
    /// segments, keeping a final non-directory file symlink and non-existent
    /// relative paths intact so watched targets and source roots compare
    /// consistently.
    pub fn canonical_target_path(path: &Path) -> PathBuf {
        let mut resolved = PathBuf::new();
        for component in path.components() {
            match component {
                Component::Prefix(prefix) => resolved.push(prefix.as_os_str()),
                Component::RootDir => resolved.push(Component::RootDir.as_os_str()),
                Component::CurDir => {
                    if resolved.as_os_str().is_empty() && path.components().count() == 1 {
                        resolved.push(Component::CurDir.as_os_str());
                        if resolved.is_dir() {
                            resolved = Self::canonical_path(&resolved);
                        }
                    }
                }
                Component::ParentDir => {
                    if matches!(
                        resolved.components().next_back(),
                        Some(Component::Normal(_))
                    ) {
                        resolved.pop();
                    } else if !resolved.has_root() {
                        resolved.push(Component::ParentDir.as_os_str());
                        if resolved.is_dir() {
                            resolved = Self::canonical_path(&resolved);
                        }
                    }
                }
                Component::Normal(segment) => {
                    resolved.push(segment);
                    if resolved.is_dir() {
                        resolved = Self::canonical_path(&resolved);
                    }
                }
            }
        }
        if resolved.as_os_str().is_empty() && !path.as_os_str().is_empty() {
            resolved.push(".");
            if resolved.is_dir() {
                resolved = Self::canonical_path(&resolved);
            }
        }
        resolved
    }
}

/// Climb upward through `path`'s components until an existing prefix
/// canonicalizes, then lexically normalize any remaining `.` and `..` suffix
/// components onto that canonical base.
fn canonicalize_longest_ancestor(path: &Path) -> (PathBuf, bool) {
    let mut comps: Vec<Component<'_>> = path.components().collect();
    let mut tail: Vec<Component<'_>> = Vec::new();
    let mut had_parent = false;
    while let Some(comp) = comps.pop() {
        match comp {
            Component::RootDir | Component::Prefix(_) => {
                comps.push(comp);
                break;
            }
            Component::CurDir => {}
            Component::ParentDir => {
                had_parent = true;
                tail.push(comp);
            }
            Component::Normal(_) => {
                tail.push(comp);
            }
        }
        if comps.is_empty() {
            break;
        }
        let prefix: PathBuf = comps.iter().collect();
        if let Ok(found) = prefix.canonicalize() {
            return (append_normalized(found, tail.into_iter().rev()), had_parent);
        }
    }
    let base: PathBuf = comps.into_iter().collect();
    (append_normalized(base, tail.into_iter().rev()), had_parent)
}

fn append_normalized<'a>(
    mut base: PathBuf,
    components: impl IntoIterator<Item = Component<'a>>,
) -> PathBuf {
    for comp in components {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => match base.components().next_back() {
                Some(Component::Normal(_)) => {
                    base.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                None | Some(Component::ParentDir | Component::CurDir) => {
                    base.push(comp);
                }
            },
            other => base.push(other),
        }
    }
    base
}
