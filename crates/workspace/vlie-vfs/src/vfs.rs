// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Virtual file system implementation.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicU32;

use rustc_hash::FxHashMap;
use vlie_core::{ContentHash, FileId, Undecodable};

use crate::encoding::SourceEncoding;
use crate::exclusion::ExclusionSet;
use crate::reader::{DiskRead, DiskReader};
use crate::scanner::{KnownFile, ScanSnapshot};
use crate::types::{ChangeEvent, ChangeKind, FileContent, FileLanguage, RawFileEvent, VfsEntry};

mod identity;

/// The largest file, in bytes, the VFS holds by default. A larger file is
/// almost always generated data, and holding its text costs memory on
/// every query that reads it; raising the limit admits such files.
const DEFAULT_MAX_FILE_SIZE: u64 = 16 * 1024 * 1024;

/// Outcome of removing an editor overlay and reloading the file from disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayRemoval {
    /// The file had no active overlay or no VFS entry.
    NotOpen,
    /// The overlay was removed and fresh on-disk content was loaded.
    Reloaded,
    /// The overlay was removed; the file on disk exceeds the VFS size limit.
    TooLarge,
    /// The overlay was removed; the file is confirmed absent on disk and was
    /// marked deleted in the VFS.
    Deleted,
}

#[derive(Debug, Clone)]
struct StoredFile {
    path: PathBuf,
    entry: VfsEntry,
}

#[derive(Clone)]
pub struct Vfs {
    /// Physical files keyed by their session-stable [`FileId`].
    /// Sparse storage avoids resizing dense vectors on non-contiguous IDs from
    /// views, deletions, temporary clones, or validated snapshots while
    /// keeping deterministic ascending `FileId` iteration order.
    entries: BTreeMap<FileId, StoredFile>,
    path_interner: FxHashMap<PathBuf, FileId>,
    // Ordered physical paths for prefix-bounded queries; tombstones remain
    // only in the interner until their content or overlay becomes live.
    live_paths: BTreeMap<PathBuf, FileId>,
    // A temporary revision cloned from this file table must never reuse IDs
    // that the live table can allocate later in the same database.
    next_id: Arc<AtomicU32>,
    /// Reads files with this VFS's size limit, exclusions, trusted roots
    /// and source root encodings.
    reader: DiskReader,
    overlays: FxHashMap<FileId, Arc<str>>,
    /// Each view's file: the file id its path interns to.
    view_of: FxHashMap<FileId, FileId>,
    /// Each file's views, in the order they were added.
    views: FxHashMap<FileId, Vec<FileId>>,
}

impl Vfs {
    pub fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            path_interner: FxHashMap::default(),
            live_paths: BTreeMap::new(),
            next_id: Arc::new(AtomicU32::new(0)),
            reader: DiskReader::new(DEFAULT_MAX_FILE_SIZE, ExclusionSet::new()),
            overlays: FxHashMap::default(),
            view_of: FxHashMap::default(),
            views: FxHashMap::default(),
        }
    }

    pub fn with_max_file_size(mut self, max_size: u64) -> Self {
        self.reader.set_max_file_size(max_size);
        self
    }

    /// Content hash of `file` from its last disk read, ignoring any active
    /// editor overlay. Returns [`ContentHash::UNKNOWN`] when the file is
    /// unregistered, deleted, oversized, or has not yet been read or
    /// registered with a known hash.
    pub fn content_hash(&self, file: FileId) -> ContentHash {
        let file = self.file_of(file);
        self.entries
            .get(&file)
            .map(|stored| stored.entry.hash)
            .unwrap_or(ContentHash::UNKNOWN)
    }

    /// On-disk content of `file`, ignoring any active editor overlay.
    pub fn disk_content(&self, file: FileId) -> Option<Arc<str>> {
        let file = self.file_of(file);
        match &self.entries.get(&file)?.entry.content {
            FileContent::Loaded(content) => Some(Arc::clone(content)),
            FileContent::Lazy | FileContent::TooLarge | FileContent::Deleted => None,
        }
    }

    /// Modification time recorded when `file` was last read from disk.
    pub fn disk_mtime(&self, file: FileId) -> Option<std::time::SystemTime> {
        let file = self.file_of(file);
        self.entries
            .get(&file)
            .and_then(|stored| stored.entry.disk_mtime)
    }

    /// Undecodable byte record from the last disk read of `file`, ignoring overlays.
    pub fn disk_undecodable(&self, file: FileId) -> Option<Arc<Undecodable>> {
        let file = self.file_of(file);
        self.entries
            .get(&file)
            .and_then(|stored| stored.entry.undecodable.clone())
    }

    pub fn language(&self, file: FileId) -> FileLanguage {
        let file = self.file_of(file);
        self.entries
            .get(&file)
            .map(|stored| stored.entry.language)
            .unwrap_or(FileLanguage::Unknown)
    }

    /// Read a file for an edit that will preserve the file's disk encoding.
    pub fn read_for_edit(&self, path: &Path) -> std::io::Result<crate::EditableSource> {
        use std::io::Read as _;
        let mut bytes = Vec::new();
        vlie_runtime::filesystem::open_workspace_read(path)?.read_to_end(&mut bytes)?;
        let encoding = self.reader.encoding_for(&Self::canonical_path(path));
        crate::EditableSource::decode(encoding, &bytes)
    }

    fn is_live_entry(&self, file: FileId, entry: &VfsEntry) -> bool {
        entry.content != FileContent::Deleted || self.overlays.contains_key(&file)
    }

    pub fn all_files(&self) -> impl Iterator<Item = FileId> + '_ {
        self.entries
            .iter()
            .filter_map(|(&id, stored)| self.is_live_entry(id, &stored.entry).then_some(id))
    }

    pub fn file_count(&self) -> usize {
        self.live_paths.len()
    }

    /// Marks `file` as deleted on disk while keeping its session-stable
    /// [`FileId`] and path mapping intact so recreating the file later
    /// reuses the same id without hash deduplication (REQ-8253).
    pub fn mark_deleted(&mut self, file: FileId) {
        let file = self.file_of(file);
        if let Some(stored) = self.entries.get_mut(&file) {
            stored.entry.content = FileContent::Deleted;
            stored.entry.hash = ContentHash::UNKNOWN;
            stored.entry.disk_mtime = None;
            stored.entry.undecodable = None;
            if !self.overlays.contains_key(&file) {
                self.live_paths.remove(&stored.path);
            }
        }
    }

    /// Whether `file` is marked deleted and has no active editor overlay.
    pub fn is_deleted(&self, file: FileId) -> bool {
        let file = self.file_of(file);
        if self.overlays.contains_key(&file) {
            return false;
        }
        self.entries
            .get(&file)
            .is_some_and(|stored| stored.entry.content == FileContent::Deleted)
    }

    /// Whether `file` is live and the VFS holds neither text nor a known hash
    /// for it, as after a reload from disk that failed for another reason than
    /// its absence ([`Self::remove_overlay`]), so nothing tells whether it is
    /// still there.
    pub fn is_unread(&self, file: FileId) -> bool {
        let file = self.file_of(file);
        !self.overlays.contains_key(&file)
            && self.entries.get(&file).is_some_and(|stored| {
                stored.entry.content == FileContent::Lazy && stored.entry.hash.is_unknown()
            })
    }

    pub fn has_overlay(&self, file: FileId) -> bool {
        self.overlays.contains_key(&self.file_of(file))
    }

    /// Every physical file that currently holds an active editor overlay.
    pub fn overlay_files(&self) -> impl Iterator<Item = FileId> + '_ {
        self.overlays.keys().copied()
    }

    /// Whether the VFS currently holds loaded text for `file` (either an active
    /// editor overlay or a loaded disk entry), as distinct from an unloaded
    /// `FileContent::Lazy` entry with only a known content hash.
    pub fn has_loaded_text(&self, file: FileId) -> bool {
        let file = self.file_of(file);
        self.overlays.contains_key(&file)
            || self
                .entries
                .get(&file)
                .is_some_and(|stored| stored.entry.content.is_loaded())
    }

    pub fn content(&self, file: FileId) -> Arc<str> {
        let file = self.file_of(file);
        if let Some(content) = self.overlays.get(&file) {
            return content.clone();
        }

        if let Some(stored) = self.entries.get(&file)
            && let FileContent::Loaded(s) = &stored.entry.content
        {
            return s.clone();
        }
        Arc::from("")
    }

    /// Hold `content`, an editor's text, in place of `file`'s text on disk
    /// until [`Self::remove_overlay`]: disk events for the file are ignored
    /// meanwhile (REQ-1085). Returns `false` without changing the table if
    /// the file is unregistered.
    pub fn set_overlay(&mut self, file: FileId, content: impl Into<Arc<str>>) -> bool {
        let file = self.file_of(file);
        let Some(stored) = self.entries.get(&file) else {
            return false;
        };
        let restore_path = (stored.entry.content == FileContent::Deleted
            && !self.overlays.contains_key(&file))
        .then(|| stored.path.clone());
        self.overlays.insert(file, content.into());
        if let Some(path) = restore_path {
            self.live_paths.insert(path, file);
        }
        true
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

        if !self.entries.contains_key(&file) {
            return Ok(OverlayRemoval::NotOpen);
        }

        match self.load_file(file) {
            Ok(()) => {
                let Some(stored) = self.entries.get(&file) else {
                    return Ok(OverlayRemoval::NotOpen);
                };
                match &stored.entry.content {
                    FileContent::Loaded(_) => Ok(OverlayRemoval::Reloaded),
                    FileContent::TooLarge => Ok(OverlayRemoval::TooLarge),
                    FileContent::Lazy | FileContent::Deleted => Ok(OverlayRemoval::NotOpen),
                }
            }
            Err(e) if crate::is_confirmed_absent(e.kind()) => {
                self.mark_deleted(file);
                Ok(OverlayRemoval::Deleted)
            }
            Err(e) => {
                if let Some(stored) = self.entries.get_mut(&file) {
                    stored.entry.content = FileContent::Lazy;
                    stored.entry.hash = ContentHash::UNKNOWN;
                    stored.entry.disk_mtime = None;
                    stored.entry.undecodable = None;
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
        if let Some(stored) = self.entries.get_mut(&id) {
            if stored.entry.content == FileContent::Deleted {
                self.live_paths.insert(stored.path.clone(), id);
            }
            stored.entry.content = FileContent::Lazy;
            stored.entry.hash = hash;
            stored.entry.language = language;
            stored.entry.disk_mtime = mtime;
            stored.entry.undecodable = None;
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
        let Some(stored) = self.entries.get(&file) else {
            return Err(crate::LazyTextError::MissingFile);
        };
        crate::DiskTextSource::new(
            stored.path.clone(),
            expected_hash,
            self.disk_reader(),
            changes,
        )
    }

    /// Every file the VFS holds, deleted ones left out, as the background
    /// scanner verifies them against the disk, with a reader that decodes
    /// as this VFS does.
    pub fn snapshot_for_scanner(&self) -> ScanSnapshot {
        let files = self
            .entries
            .iter()
            .filter_map(|(&file, stored)| {
                if !self.is_live_entry(file, &stored.entry) {
                    return None;
                }
                Some(KnownFile {
                    file,
                    path: stored.path.clone(),
                    mtime: stored.entry.disk_mtime,
                    hash: stored.entry.hash,
                    undecodable: stored.entry.undecodable.clone(),
                    decoded_known: stored.entry.content.is_loaded(),
                    open: self.overlays.contains_key(&file),
                })
            })
            .collect();
        ScanSnapshot {
            files,
            reader: self.disk_reader(),
        }
    }

    /// Read and install an interned file's disk content.
    ///
    /// # Errors
    /// Returns an I/O error when the identity is unknown or the disk read fails.
    pub fn load_file(&mut self, file: FileId) -> std::io::Result<()> {
        let file = self.file_of(file);
        let Some(stored) = self.entries.get(&file) else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "file id is not registered in the VFS",
            ));
        };
        let read = self.reader.read(&stored.path)?;
        self.install(file, read);
        Ok(())
    }

    fn contains_file(&self, file: FileId) -> bool {
        self.entries.contains_key(&file)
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
        let Some(stored) = self.entries.get_mut(&file) else {
            return;
        };
        // An overlaid deletion is already live in the path index.
        if stored.entry.content == FileContent::Deleted && !self.overlays.contains_key(&file) {
            self.live_paths.insert(stored.path.clone(), file);
        }
        match read {
            DiskRead::TooLarge => {
                stored.entry.content = FileContent::TooLarge;
                stored.entry.hash = ContentHash::UNKNOWN;
                stored.entry.disk_mtime = None;
                stored.entry.undecodable = None;
            }
            DiskRead::Loaded {
                content,
                hash,
                mtime,
                undecodable,
            } => {
                stored.entry.content = FileContent::Loaded(content);
                stored.entry.hash = hash;
                stored.entry.disk_mtime = mtime;
                stored.entry.undecodable = undecodable;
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
            .get(&file)
            .and_then(|stored| stored.entry.undecodable.clone())
    }
}

impl Default for Vfs {
    fn default() -> Self {
        Self::new()
    }
}
