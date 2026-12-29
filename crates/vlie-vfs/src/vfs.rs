// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Virtual file system implementation.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_common::{ContentHash, FileId, Undecodable};

use crate::encoding::SourceEncoding;
use crate::exclusion::ExclusionSet;
use crate::reader::{DiskRead, DiskReader};
use crate::scanner::{KnownFile, ScanSnapshot};
use crate::types::{
    ChangeEvent, ChangeKind, FileContent, FileLanguage, FileSource, RawFileEvent, VfsEntry,
};

/// The largest file, in bytes, the VFS holds by default. A larger file is
/// almost always generated data, and holding its text costs memory on
/// every query that reads it; raising the limit admits such files.
const DEFAULT_MAX_FILE_SIZE: u64 = 16 * 1024 * 1024;

/// Outcome of removing an editor overlay and reloading the file from disk.
#[derive(Debug)]
pub enum OverlayRemoval {
    /// The file had no active overlay or no VFS entry.
    NotOpen,
    /// The overlay was removed and fresh on-disk content was loaded.
    Reloaded(ChangeEvent),
    /// The overlay was removed; the file on disk exceeds the VFS size limit.
    TooLarge,
    /// The overlay was removed; the file is confirmed absent on disk and was
    /// marked deleted in the VFS.
    Deleted,
}

#[derive(Clone)]
pub struct Vfs {
    entries: Vec<Option<VfsEntry>>,
    path_interner: FxHashMap<PathBuf, FileId>,
    id_to_path: Vec<PathBuf>,
    // A temporary revision cloned from this file table must never reuse IDs
    // that the live table can allocate later in the same database.
    next_id: Arc<AtomicU32>,
    /// Reads files with this VFS's size limit, exclusions, trusted roots
    /// and source root encodings.
    reader: DiskReader,
    overlays: FxHashMap<FileId, Arc<str>>,
    /// Each view's file: the file id its path interns to (ADR-0437).
    view_of: FxHashMap<FileId, FileId>,
    /// Each file's views, in the order they were added.
    views: FxHashMap<FileId, Vec<FileId>>,
}

impl Vfs {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            path_interner: FxHashMap::default(),
            id_to_path: Vec::new(),
            next_id: Arc::new(AtomicU32::new(0)),
            reader: DiskReader::new(DEFAULT_MAX_FILE_SIZE, ExclusionSet::default()),
            overlays: FxHashMap::default(),
            view_of: FxHashMap::default(),
            views: FxHashMap::default(),
        }
    }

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

    pub fn with_max_file_size(mut self, max_size: u64) -> Self {
        self.reader.set_max_file_size(max_size);
        self
    }

    pub fn with_exclusion_set(mut self, exclusions: ExclusionSet) -> Self {
        self.reader.set_exclusion_set(exclusions);
        self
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

    pub fn content_hash(&self, file: FileId) -> ContentHash {
        let file = self.file_of(file);
        self.entries
            .get(file.index() as usize)
            .and_then(|e| e.as_ref())
            .map(|e| e.hash)
            .unwrap_or(ContentHash::UNKNOWN)
    }

    /// On-disk content of `file`, ignoring any active editor overlay.
    pub fn disk_content(&self, file: FileId) -> Option<Arc<str>> {
        let file = self.file_of(file);
        match &self.entries.get(file.index() as usize)?.as_ref()?.content {
            FileContent::Loaded(content) => Some(Arc::clone(content)),
            FileContent::Lazy | FileContent::TooLarge | FileContent::Deleted => None,
        }
    }

    /// Modification time recorded when `file` was last read from disk.
    pub fn disk_mtime(&self, file: FileId) -> Option<std::time::SystemTime> {
        let file = self.file_of(file);
        self.entries
            .get(file.index() as usize)
            .and_then(|e| e.as_ref())
            .and_then(|e| e.disk_mtime)
    }

    /// Undecodable byte record from the last disk read of `file`, ignoring overlays.
    pub fn disk_undecodable(&self, file: FileId) -> Option<Arc<Undecodable>> {
        let file = self.file_of(file);
        self.entries
            .get(file.index() as usize)
            .and_then(|e| e.as_ref())
            .and_then(|e| e.undecodable.clone())
    }

    pub fn language(&self, file: FileId) -> FileLanguage {
        let file = self.file_of(file);
        self.entries
            .get(file.index() as usize)
            .and_then(|e| e.as_ref())
            .map(|e| e.language)
            .unwrap_or(FileLanguage::Unknown)
    }

    pub fn file_path(&self, file: FileId) -> &Path {
        &self.id_to_path[file.index() as usize]
    }

    /// Read a file for an edit that will preserve the file's disk encoding.
    pub fn read_for_edit(&self, path: &Path) -> std::io::Result<crate::EditableSource> {
        vlie_common::filesystem::check_workspace(path)?;
        let encoding = self.reader.encoding_for(&Self::canonical_path(path));
        crate::EditableSource::decode(encoding, &std::fs::read(path)?)
    }

    pub fn lookup(&self, path: &Path) -> Option<FileId> {
        let canonical = self.canonicalize(path);
        self.path_interner.get(&canonical).copied()
    }

    fn is_live_entry(&self, index: usize, entry: &VfsEntry) -> bool {
        entry.content != FileContent::Deleted
            || self.overlays.contains_key(&FileId::new(index as u32))
    }

    pub fn all_files(&self) -> impl Iterator<Item = FileId> + '_ {
        self.entries.iter().enumerate().filter_map(|(i, e)| {
            if e.as_ref().is_some_and(|entry| self.is_live_entry(i, entry)) {
                Some(FileId::new(i as u32))
            } else {
                None
            }
        })
    }

    pub fn file_count(&self) -> usize {
        self.entries
            .iter()
            .enumerate()
            .filter(|(i, e)| {
                e.as_ref()
                    .is_some_and(|entry| self.is_live_entry(*i, entry))
            })
            .count()
    }

    /// Marks `file` as deleted on disk while keeping its session-stable
    /// [`FileId`] and path mapping intact so recreating the file later
    /// reuses the same id without hash deduplication (REQ-8253).
    pub fn mark_deleted(&mut self, file: FileId) {
        let file = self.file_of(file);
        if let Some(Some(entry)) = self.entries.get_mut(file.index() as usize) {
            entry.content = FileContent::Deleted;
            entry.hash = ContentHash::UNKNOWN;
            entry.disk_mtime = None;
            entry.undecodable = None;
        }
    }

    /// Whether `file` is marked deleted and has no active editor overlay.
    pub fn is_deleted(&self, file: FileId) -> bool {
        let file = self.file_of(file);
        if self.overlays.contains_key(&file) {
            return false;
        }
        self.entries
            .get(file.index() as usize)
            .and_then(|e| e.as_ref())
            .is_some_and(|e| e.content == FileContent::Deleted)
    }

    /// Whether `file` is live and the VFS holds neither text nor a known hash
    /// for it, as after a reload from disk that failed for another reason than
    /// its absence ([`Self::remove_overlay`]), so nothing tells whether it is
    /// still there.
    pub fn is_unread(&self, file: FileId) -> bool {
        let file = self.file_of(file);
        !self.overlays.contains_key(&file)
            && self
                .entries
                .get(file.index() as usize)
                .and_then(|e| e.as_ref())
                .is_some_and(|e| e.content == FileContent::Lazy && e.hash.is_unknown())
    }

    pub fn source(&self, file: FileId) -> FileSource {
        let file = self.file_of(file);
        if self.overlays.contains_key(&file) {
            return FileSource::Overlay;
        }
        self.entries
            .get(file.index() as usize)
            .and_then(|e| e.as_ref())
            .map(|e| e.source)
            .unwrap_or(FileSource::Disk)
    }

    pub fn has_overlay(&self, file: FileId) -> bool {
        self.overlays.contains_key(&self.file_of(file))
    }

    /// Whether the VFS currently holds loaded text for `file` (either an active
    /// editor overlay or a loaded disk entry), as distinct from an unloaded
    /// `FileContent::Lazy` entry with only a known content hash.
    pub fn has_loaded_text(&self, file: FileId) -> bool {
        let file = self.file_of(file);
        self.overlays.contains_key(&file)
            || self
                .entries
                .get(file.index() as usize)
                .and_then(|e| e.as_ref())
                .is_some_and(|e| e.content.is_loaded())
    }

    pub fn content(&mut self, file: FileId) -> Arc<str> {
        let file = self.file_of(file);
        if let Some(content) = self.overlays.get(&file) {
            return content.clone();
        }

        let entry = self.entries.get_mut(file.index() as usize);
        if let Some(Some(entry)) = entry
            && let FileContent::Loaded(s) = &entry.content
        {
            return s.clone();
        }
        Arc::from("")
    }

    /// Hold `content`, an editor's text, in place of `file`'s text on disk
    /// until [`Self::remove_overlay`]: disk events for the file are ignored
    /// meanwhile (REQ-1085).
    pub fn set_overlay(&mut self, file: FileId, content: impl Into<Arc<str>>) {
        let file = self.file_of(file);
        self.overlays.insert(file, content.into());
    }

    /// Removes the editor overlay for `file` and reloads its on-disk content.
    ///
    /// Confirmed absence (`NotFound` / `NotADirectory`) marks the entry deleted
    /// and returns `Ok(OverlayRemoval::Deleted)`. Any other I/O error returns
    /// the entry to a live, unloaded state (`FileContent::Lazy`, clearing stale
    /// hash, mtime, and undecodable metadata) and is propagated so callers do
    /// not silently install stale text, delete live files, or leave a reopened
    /// path marked deleted (REQ-8799, REQ-8800).
    ///
    /// # Errors
    ///
    /// Returns the underlying I/O error when reloading from disk fails for any
    /// reason other than confirmed absence (for example, a permission error).
    pub fn remove_overlay(&mut self, file: FileId) -> std::io::Result<OverlayRemoval> {
        let file = self.file_of(file);
        if self.overlays.remove(&file).is_none() {
            return Ok(OverlayRemoval::NotOpen);
        }

        if self
            .entries
            .get(file.index() as usize)
            .and_then(|e| e.as_ref())
            .is_none()
        {
            return Ok(OverlayRemoval::NotOpen);
        }

        match self.load_file(file) {
            Ok(()) => {
                let Some(entry) = self
                    .entries
                    .get(file.index() as usize)
                    .and_then(|e| e.as_ref())
                else {
                    return Ok(OverlayRemoval::NotOpen);
                };
                match &entry.content {
                    FileContent::Loaded(s) => Ok(OverlayRemoval::Reloaded(ChangeEvent::Overlay(
                        crate::OverlayEdit::Set {
                            file,
                            content: s.clone(),
                        },
                    ))),
                    FileContent::TooLarge => Ok(OverlayRemoval::TooLarge),
                    FileContent::Lazy | FileContent::Deleted => Ok(OverlayRemoval::NotOpen),
                }
            }
            Err(e) if crate::is_confirmed_absent(e.kind()) => {
                self.mark_deleted(file);
                Ok(OverlayRemoval::Deleted)
            }
            Err(e) => {
                if let Some(Some(entry)) = self.entries.get_mut(file.index() as usize) {
                    entry.content = FileContent::Lazy;
                    entry.hash = ContentHash::UNKNOWN;
                    entry.disk_mtime = None;
                    entry.undecodable = None;
                }
                Err(e)
            }
        }
    }

    /// The disk event a change of `kind` to the known file at `path` makes,
    /// by its canonical path, or `None` for an unknown path or a file an
    /// editor overlay holds.
    ///
    /// It changes nothing in the VFS: the pipeline that validates the event
    /// applies it, so the event submitted is the one change it makes.
    pub fn notify_disk_change(&self, path: &Path, kind: ChangeKind) -> Option<ChangeEvent> {
        let canonical = self.canonicalize(path);
        let file_id = self.path_interner.get(&canonical).copied()?;
        if self.overlays.contains_key(&file_id) {
            return None;
        }
        Some(ChangeEvent::Disk(RawFileEvent {
            path: canonical,
            kind,
        }))
    }

    pub fn populate_from_walk(&mut self, files: Vec<(PathBuf, FileLanguage)>) -> Vec<FileId> {
        self.populate_from_walk_trusted(files, &FxHashSet::default())
    }

    /// Like [`Self::populate_from_walk`], but a path present in `trusted`
    /// skips the [`ExclusionSet`] check entirely — for a path an explicitly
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

    pub fn intern_file(&mut self, path: impl AsRef<Path>, language: FileLanguage) -> FileId {
        let canonical = self.canonicalize(path.as_ref());
        self.intern_canonical(canonical, language)
    }

    /// Intern `path` in a lazy unloaded state with a known `hash` and optional
    /// disk modification time without reading its bytes from disk.
    ///
    /// # Errors
    ///
    /// Returns [`crate::LazyTextError::UnknownHash`] when `hash` is
    /// [`ContentHash::UNKNOWN`].
    pub fn intern_lazy(
        &mut self,
        path: impl AsRef<Path>,
        language: FileLanguage,
        hash: ContentHash,
        mtime: Option<std::time::SystemTime>,
    ) -> Result<FileId, crate::LazyTextError> {
        if hash.is_unknown() {
            return Err(crate::LazyTextError::UnknownHash);
        }
        let canonical = self.canonicalize(path.as_ref());
        let id = self.intern_canonical(canonical, language);
        if let Some(Some(entry)) = self.entries.get_mut(id.index() as usize) {
            entry.content = FileContent::Lazy;
            entry.hash = hash;
            entry.source = FileSource::Disk;
            entry.language = language;
            entry.disk_mtime = mtime;
            entry.undecodable = None;
        }
        Ok(id)
    }

    /// Build a [`crate::DiskTextSource`] that reads and decodes `file` on
    /// demand with this VFS's current [`DiskReader`], verifies its hash against
    /// `expected_hash`, and reports mismatches or load failures through
    /// `changes`.
    ///
    /// # Errors
    ///
    /// Returns [`crate::LazyTextError::MissingFile`] when `file` is not
    /// registered in this VFS, [`crate::LazyTextError::UnknownHash`] when
    /// `expected_hash` is [`ContentHash::UNKNOWN`], or
    /// [`crate::LazyTextError::DisconnectedPipeline`] when `changes` is already
    /// disconnected.
    pub fn text_source(
        &self,
        file: FileId,
        expected_hash: ContentHash,
        changes: crate::DiskSender,
    ) -> Result<crate::DiskTextSource, crate::LazyTextError> {
        let file = self.file_of(file);
        if self
            .entries
            .get(file.index() as usize)
            .and_then(|e| e.as_ref())
            .is_none()
        {
            return Err(crate::LazyTextError::MissingFile);
        }
        let path = self.id_to_path[file.index() as usize].clone();
        crate::DiskTextSource::new(path, expected_hash, self.disk_reader(), changes)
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

    /// Every file the VFS holds, deleted ones left out, as the background
    /// scanner verifies them against the disk, with a reader that decodes
    /// as this VFS does.
    pub fn snapshot_for_scanner(&self) -> ScanSnapshot {
        let files = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                let entry = e.as_ref()?;
                if !self.is_live_entry(i, entry) {
                    return None;
                }
                let file = FileId::new(i as u32);
                Some(KnownFile {
                    file,
                    path: self.id_to_path[i].clone(),
                    mtime: entry.disk_mtime,
                    hash: entry.hash,
                    undecodable: entry.undecodable.clone(),
                    decoded_known: entry.content.is_loaded(),
                    open: self.overlays.contains_key(&file),
                })
            })
            .collect();
        ScanSnapshot {
            files,
            reader: self.disk_reader(),
        }
    }

    fn canonicalize(&self, path: &Path) -> PathBuf {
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

    pub fn load_file(&mut self, file: FileId) -> std::io::Result<()> {
        let file = self.file_of(file);
        let path = self.id_to_path[file.index() as usize].clone();
        let read = self.disk_reader().read(&path)?;
        self.install(file, read);
        Ok(())
    }

    /// A reader with this VFS's file size limit, exclusions, trusted roots
    /// and source root encodings, which reads source files on another
    /// thread, such as a background indexing job, for [`Self::install`] to
    /// take in.
    pub fn disk_reader(&self) -> DiskReader {
        self.reader.clone()
    }

    /// Decode the Java files under each root of `roots` with its encoding
    /// from now on, replacing what the root had (REQ-8254, REQ-8268).
    pub fn set_source_encodings(
        &mut self,
        roots: impl IntoIterator<Item = (PathBuf, SourceEncoding)>,
    ) {
        self.reader.set_source_encodings(roots);
    }

    /// Trust the files under each root of `roots`, which a synced build
    /// names as sources, so no exclusion keeps a disk change of one out
    /// (REQ-1089, REQ-1090), as bootstrap trusts them.
    pub fn set_trusted_roots(&mut self, roots: impl IntoIterator<Item = PathBuf>) {
        self.reader.set_trusted_roots(roots);
    }

    /// Take in what reading `file` from disk gave.
    pub fn install(&mut self, file: FileId, read: DiskRead) {
        let file = self.file_of(file);
        let Some(Some(entry)) = self.entries.get_mut(file.index() as usize) else {
            return;
        };
        match read {
            DiskRead::TooLarge => {
                entry.content = FileContent::TooLarge;
                entry.hash = ContentHash::UNKNOWN;
                entry.undecodable = None;
            }
            DiskRead::Loaded {
                content,
                hash,
                mtime,
                undecodable,
            } => {
                entry.content = FileContent::Loaded(content);
                entry.hash = hash;
                entry.disk_mtime = mtime;
                entry.undecodable = undecodable;
            }
        }
    }

    /// The byte sequences `file`'s encoding couldn't map when it was last
    /// read from disk, or `None` while an editor's text replaces it, which
    /// has no bytes (REQ-8269).
    pub fn undecodable(&self, file: FileId) -> Option<Arc<Undecodable>> {
        let file = self.file_of(file);
        if self.overlays.contains_key(&file) {
            return None;
        }
        self.entries
            .get(file.index() as usize)
            .and_then(|e| e.as_ref())
            .and_then(|e| e.undecodable.clone())
    }
}

impl Default for Vfs {
    fn default() -> Self {
        Self::new()
    }
}
#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn vfs_with_max_file_size() {
        let vfs = Vfs::new().with_max_file_size(1024);
        assert_eq!(vfs.disk_reader().max_file_size(), 1024);
    }

    #[test]
    fn remove_overlay_reloads_modified_disk_file() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("Saved.java");
        std::fs::write(&path, "class Saved { int before; }").unwrap();

        let mut vfs = Vfs::new();
        let id = vfs.intern_file(&path, FileLanguage::Java);
        vfs.load_file(id).unwrap();
        vfs.set_overlay(id, "class Saved { int edited; }".to_string());

        // Simulate saving or externally modifying the file on disk while open.
        std::fs::write(&path, "class Saved { int saved; }").unwrap();

        let outcome = vfs.remove_overlay(id).expect("reloaded file succeeds");
        match outcome {
            OverlayRemoval::Reloaded(ChangeEvent::Overlay(crate::OverlayEdit::Set {
                file,
                content,
            })) => {
                assert_eq!(file, id);
                assert_eq!(content.as_ref(), "class Saved { int saved; }");
                assert_eq!(
                    vfs.content_hash(id),
                    ContentHash::of("class Saved { int saved; }")
                );
            }
            other => panic!("expected Reloaded Overlay event, got {other:?}"),
        }
        assert!(!vfs.has_overlay(id));
        assert!(!vfs.is_deleted(id));
        assert_eq!(vfs.content(id).as_ref(), "class Saved { int saved; }");
        assert_eq!(
            vfs.content_hash(id),
            ContentHash::of("class Saved { int saved; }")
        );
    }

    #[test]
    fn remove_overlay_reloads_with_source_root_encoding_and_undecodable() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("Ascii.java");
        std::fs::write(&path, b"class Ascii {}").unwrap();

        let mut vfs = Vfs::new();
        vfs.set_source_encodings([(
            tmp.path().to_path_buf(),
            SourceEncoding::javac(Some("US-ASCII")),
        )]);
        let id = vfs.intern_file(&path, FileLanguage::Java);
        vfs.load_file(id).unwrap();
        assert!(vfs.undecodable(id).is_none());

        vfs.set_overlay(id, "class Ascii { int x; }".to_string());
        std::fs::write(&path, b"class Ascii { /* \xFF */ }").unwrap();

        assert!(matches!(
            vfs.remove_overlay(id).unwrap(),
            OverlayRemoval::Reloaded(_)
        ));
        assert!(vfs.undecodable(id).is_some());
        assert!(vfs.content(id).contains('\u{FFFD}'));
    }

    #[test]
    fn remove_overlay_marks_deleted_when_file_missing_on_disk() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("Gone.java");
        std::fs::write(&path, "class Gone {}").unwrap();

        let mut vfs = Vfs::new();
        let id = vfs.intern_file(&path, FileLanguage::Java);
        vfs.load_file(id).unwrap();
        vfs.set_overlay(id, "class Gone { int x; }".to_string());

        std::fs::remove_file(&path).unwrap();

        assert!(matches!(
            vfs.remove_overlay(id).unwrap(),
            OverlayRemoval::Deleted
        ));
        assert!(!vfs.has_overlay(id));
        assert!(vfs.is_deleted(id));
        assert!(vfs.content_hash(id).is_unknown());
        assert_eq!(vfs.lookup(&path), Some(id));
        assert_eq!(vfs.file_count(), 0);
        assert_eq!(vfs.all_files().count(), 0);
        assert!(vfs.snapshot_for_scanner().files.is_empty());
    }

    #[test]
    fn remove_overlay_propagates_read_error_without_marking_deleted() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("ReplacedByDir.java");
        std::fs::write(&path, "class ReplacedByDir {}").unwrap();

        let mut vfs = Vfs::new();
        let id = vfs.intern_file(&path, FileLanguage::Java);
        vfs.load_file(id).unwrap();
        vfs.set_overlay(id, "class ReplacedByDir { int edited; }".to_string());

        // Replace the file with a directory so metadata succeeds but read fails.
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();

        let err = vfs
            .remove_overlay(id)
            .expect_err("read failure must propagate to caller");
        assert_ne!(err.kind(), std::io::ErrorKind::NotFound);
        assert!(!vfs.has_overlay(id));
        assert!(!vfs.is_deleted(id));
        assert!(vfs.is_unread(id));
        assert_eq!(vfs.file_count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn remove_overlay_propagates_permission_errors_without_marking_deleted() {
        use std::os::unix::fs::PermissionsExt;

        struct RestoreMode(PathBuf, u32);
        impl Drop for RestoreMode {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(self.1));
            }
        }

        // Case 1: parent directory lacks search permission; Path::exists() is
        // false, yet the file is live and must not be marked deleted.
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("locked");
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("Secret.java");
        std::fs::write(&path, "class Secret {}").unwrap();

        let mut vfs = Vfs::new();
        let id = vfs.intern_file(&path, FileLanguage::Java);
        vfs.load_file(id).unwrap();
        vfs.set_overlay(id, "class Secret { int edited; }".to_string());

        let _dir_guard = RestoreMode(dir.clone(), 0o755);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::metadata(&path).is_err() {
            assert!(
                !path.exists(),
                "Path::exists reports false under an unreadable parent directory"
            );
            let err = vfs
                .remove_overlay(id)
                .expect_err("directory permission error must propagate");
            assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
            assert!(!vfs.is_deleted(id));
            assert_eq!(vfs.file_count(), 1);
        }
        drop(_dir_guard);

        // Case 2: file itself is unreadable; reload fails without marking deleted.
        vfs.set_overlay(id, "class Secret { int again; }".to_string());
        let _file_guard = RestoreMode(path.clone(), 0o644);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&path).is_err() {
            let err = vfs
                .remove_overlay(id)
                .expect_err("file permission error must propagate");
            assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
            assert!(!vfs.is_deleted(id));
            assert_eq!(vfs.file_count(), 1);
        }
    }

    #[test]
    fn deleted_file_keeps_id_and_recovers_on_reload_or_overlay() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("Reborn.kt");
        std::fs::write(&path, "class Reborn").unwrap();

        let mut vfs = Vfs::new();
        let id = vfs.intern_file(&path, FileLanguage::Kotlin);
        vfs.load_file(id).unwrap();

        vfs.mark_deleted(id);
        assert!(vfs.is_deleted(id));
        assert!(vfs.content_hash(id).is_unknown());
        assert_eq!(vfs.lookup(&path), Some(id));
        assert_eq!(vfs.file_count(), 0);
        assert_eq!(vfs.all_files().count(), 0);
        assert!(vfs.snapshot_for_scanner().files.is_empty());

        // An overlay revives visibility while open; removing it reloads from disk.
        vfs.set_overlay(id, "class RebornOverlay".to_string());
        assert!(!vfs.is_deleted(id));
        assert_eq!(vfs.file_count(), 1);
        assert_eq!(vfs.all_files().collect::<Vec<_>>(), vec![id]);

        assert!(matches!(
            vfs.remove_overlay(id).unwrap(),
            OverlayRemoval::Reloaded(_)
        ));
        assert!(!vfs.is_deleted(id));
        assert_eq!(vfs.content(id).as_ref(), "class Reborn");
        assert_eq!(vfs.file_count(), 1);
    }

    #[test]
    fn notify_disk_change_deleted_defers_state_mutation_to_pipeline() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("Once.java");
        std::fs::write(&path, "class Once {}").unwrap();

        let mut vfs = Vfs::new();
        let id = vfs.intern_file(&path, FileLanguage::Java);
        vfs.load_file(id).unwrap();

        let event = vfs.notify_disk_change(&path, ChangeKind::Deleted);
        assert!(matches!(
            event,
            Some(ChangeEvent::Disk(RawFileEvent {
                kind: ChangeKind::Deleted,
                ..
            }))
        ));
        assert!(
            !vfs.is_deleted(id),
            "notify_disk_change must not mark deleted before pipeline processing"
        );
    }
}
