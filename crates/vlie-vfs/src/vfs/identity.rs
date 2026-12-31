// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Canonical path interning and physical compilation-view identities.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use rustc_hash::FxHashSet;
use vlie_common::{ContentHash, FileId};

use crate::types::{FileContent, FileLanguage, FileSource, VfsEntry};

use super::Vfs;

impl Vfs {
    /// Adds a view of `file`: a second id for the same file on disk, which a
    /// file several compilations compile gets for each compilation after its
    /// first (ADR-0437).
    ///
    /// A view shares the file's path, content and overlay, and its path
    /// still interns to `file`, so [`Self::lookup`] answers the file and
    /// [`Self::ids_of`] answers the file and every view.
    pub fn add_view(&mut self, file: FileId) -> FileId {
        let file = self.file_of(file);
        let view = self.alloc_id();
        self.ensure_capacity(view);
        self.id_to_path[view.index() as usize] = self.id_to_path[file.index() as usize].clone();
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
        FileId::new(self.next_id.fetch_add(1, Ordering::Relaxed))
    }

    fn ensure_capacity(&mut self, id: FileId) {
        let index = id.index() as usize;
        if index >= self.entries.len() {
            self.entries.resize(index + 1, None);
            self.id_to_path.resize(index + 1, PathBuf::new());
        }
    }

    /// The canonical path of a file or one of its compilation views.
    pub fn file_path(&self, file: FileId) -> &Path {
        &self.id_to_path[file.index() as usize]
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

    /// Intern `path`, reusing `preferred` as its [`FileId`] when the path is
    /// not yet interned and `preferred` is unoccupied.
    pub fn intern_file_with_id(
        &mut self,
        path: impl AsRef<Path>,
        language: FileLanguage,
        preferred: Option<FileId>,
    ) -> FileId {
        let canonical = self.canonicalize(path.as_ref());
        self.intern_known_canonical(canonical, language, preferred)
    }

    /// Advance the allocator past `count` so newly allocated files never steal
    /// preferred [`FileId`]s reserved for files interned later in the same scan.
    pub fn reserve_ids_up_to(&mut self, count: u32) {
        self.next_id.fetch_max(count, Ordering::Relaxed);
    }

    /// Pre-allocate storage for `total` interned files so large bootstraps and
    /// sibling attaches avoid repeated hash-table and vector reallocations.
    pub fn reserve(&mut self, total: usize) {
        if total > self.entries.capacity() {
            self.entries.reserve_exact(total - self.entries.len());
        }
        if total > self.id_to_path.capacity() {
            self.id_to_path.reserve_exact(total - self.id_to_path.len());
        }
        if total > self.path_interner.len() {
            self.path_interner.reserve(total - self.path_interner.len());
        }
    }

    /// Intern an already-canonical path, reusing `preferred` when unoccupied.
    pub fn intern_known_canonical(
        &mut self,
        canonical: PathBuf,
        language: FileLanguage,
        preferred: Option<FileId>,
    ) -> FileId {
        if let Some(&id) = self.path_interner.get(&canonical) {
            return id;
        }

        let id = match preferred {
            Some(pref) if self.id_is_free(pref) => {
                self.reserve_ids_up_to(pref.index().saturating_add(1));
                pref
            }
            _ => self.alloc_id(),
        };
        let entry = VfsEntry::new(
            FileContent::Lazy,
            ContentHash::UNKNOWN,
            FileSource::Disk,
            language,
        );

        self.ensure_capacity(id);
        self.entries[id.index() as usize] = Some(entry);
        self.id_to_path[id.index() as usize] = canonical.clone();
        self.live_paths.insert(canonical.clone(), id);
        self.path_interner.insert(canonical, id);

        id
    }

    fn id_is_free(&self, id: FileId) -> bool {
        let index = id.index() as usize;
        !self.view_of.contains_key(&id) && self.entries.get(index).is_none_or(|slot| slot.is_none())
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
