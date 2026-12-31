// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Canonical path interning and physical compilation-view identities.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use rustc_hash::FxHashSet;
use vlie_common::{ContentHash, FileId, SnapshotIdentityNamespace};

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
        let file = self.file_of(file);
        assert!(
            self.contains_file(file),
            "invariant: add_view requires a registered file id ({file})"
        );
        let view = self.alloc_id();
        self.view_of.insert(view, file);
        self.views.entry(file).or_default().push(view);
        view
    }

    /// The file `id` is a view of, or `id` itself when it is no view.
    pub fn file_of(&self, id: FileId) -> FileId {
        self.view_of.get(&id).copied().unwrap_or(id)
    }

    /// `file` and each of its views, the file first.
    pub fn ids_of(&self, file: FileId) -> Vec<FileId> {
        let file = self.file_of(file);
        let mut ids = vec![file];
        if let Some(views) = self.views.get(&file) {
            ids.extend(views.iter().copied());
        }
        ids
    }

    fn alloc_id(&mut self) -> FileId {
        loop {
            let current = self.next_id.load(Ordering::Relaxed);
            assert!(
                current <= FileId::MAX_INDEX,
                "invariant: VFS FileId namespace exhausted (next_id={current})"
            );
            let next = current + 1;
            if self
                .next_id
                .compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
            {
                let id = FileId::new(current);
                if self.id_is_free(id) {
                    return id;
                }
            }
        }
    }

    /// The canonical path of a file or one of its compilation views, or an
    /// empty path if `file` is not registered.
    pub fn file_path(&self, file: FileId) -> &Path {
        let primary = self.file_of(file);
        self.entries
            .get(&primary)
            .map_or(Path::new(""), |stored| stored.path.as_path())
    }

    /// The physical identity of the source at a path, including aliases.
    pub fn lookup(&self, path: &Path) -> Option<FileId> {
        let canonical = self.canonicalize(path);
        self.path_interner.get(&canonical).copied()
    }

    /// The live physical files at or below an already canonical path.
    /// A file lookup is exact; a directory lookup visits only its subtree.
    pub fn files_at_or_under(&self, canonical: &Path) -> impl Iterator<Item = FileId> + '_ {
        let canonical = canonical.to_path_buf();
        self.live_paths
            .range(canonical.clone()..)
            .take_while(move |(path, _)| path.starts_with(&canonical))
            .map(|(_, id)| *id)
    }

    /// Intern the admitted sources from a filesystem walk.
    pub fn populate_from_walk(&mut self, files: Vec<(PathBuf, FileLanguage)>) -> Vec<FileId> {
        self.populate_from_walk_trusted(files, &FxHashSet::default())
    }

    /// Like [`Self::populate_from_walk`], but a path present in `trusted`
    /// skips the [`crate::ExclusionSet`] check entirely — for a path an explicitly
    /// synced project model (`.vlie/project.json`) named as a real source
    /// root itself, the generic `target/`/`build/` build-output heuristic
    /// must not override it (a real build's annotation-processor/codegen
    /// output commonly lives under exactly one of those directory names).
    pub fn populate_from_walk_trusted(
        &mut self,
        files: Vec<(PathBuf, FileLanguage)>,
        trusted: &FxHashSet<PathBuf>,
    ) -> Vec<FileId> {
        let mut ids = Vec::with_capacity(files.len());
        for (path, lang) in files {
            if !self.reader.admits(&path, trusted.contains(&path)) {
                continue;
            }
            let id = self.intern_file(path, lang);
            ids.push(id);
        }
        ids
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
        self.next_id
            .fetch_max(namespace.next_free_id(), Ordering::Relaxed);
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

        let allocated_end = self.next_id.load(Ordering::Relaxed);
        let id = match preferred {
            Some(pref)
                if pref.is_valid()
                    && pref.index() < allocated_end
                    && self.id_is_free(pref) =>
            {
                pref
            }
            _ => self.alloc_id(),
        };
        let entry = VfsEntry::new(FileContent::Lazy, ContentHash::UNKNOWN, language);

        self.entries.insert(
            id,
            StoredFile {
                path: canonical.clone(),
                entry,
            },
        );
        self.live_paths.insert(canonical.clone(), id);
        self.path_interner.insert(canonical, id);

        id
    }

    fn id_is_free(&self, id: FileId) -> bool {
        id.is_valid() && !self.view_of.contains_key(&id) && !self.entries.contains_key(&id)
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
        let mut existing = path;
        let mut rest = Vec::new();
        loop {
            if let Ok(mut found) = existing.canonicalize() {
                found.extend(rest.into_iter().rev());
                return found;
            }
            let (Some(parent), Some(name)) = (existing.parent(), existing.file_name()) else {
                return path.to_path_buf();
            };
            rest.push(name);
            existing = parent;
        }
    }
}
