// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Validating disk events against the VFS: the one rule every disk route
//! follows, the change pipeline's and the language server's alike.
//!
//! Validation captures event identities on the VFS owner, then does the
//! directory walks and file reads away from that thread when needed.
//! [`Vfs::prepare_disk_stage`] canonicalizes event paths and captures which
//! of them are held. [`DiskStagePlan::read`] walks each created directory
//! and reads admitted or already-held files the events name.
//! [`Vfs::apply_disk_stage`] then reads nothing: it expands the events to
//! the files they affect (an excluded path or a file over the size limit is
//! never interned), coalesces them to one per canonical path, drops those
//! for a file an editor overlay holds, and compares what was read with what
//! the VFS held, so an unchanged file makes no change (REQ-1094).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_common::{ContentHash, FileId, Undecodable};
use walkdir::WalkDir;

use crate::debouncer::coalesce;
use crate::reader::{DiskRead, DiskReader};
use crate::registry::FileDurability;
use crate::types::{ChangeKind, FileLanguage, RawFileEvent};
use crate::vfs::Vfs;

/// A file change that has passed content-hash validation and is ready for Salsa.
pub struct ValidatedChange {
    pub file: FileId,
    pub new_content: Arc<str>,
    pub new_hash: ContentHash,
    pub kind: ChangeKind,
    pub language: FileLanguage,
    /// Logical `/`-separated path (see [`vlie_common::logical_path`]); consumed
    /// by the workspace layer to set `SourceFile::path` on file creation.
    pub path: smol_str::SmolStr,
    pub durability: FileDurability,
    /// The byte sequences the new content's encoding couldn't map, `None`
    /// for an editor's text (REQ-8271).
    pub undecodable: Option<Arc<Undecodable>>,
}

/// What validating one batch of disk events gave.
#[derive(Default)]
pub struct DiskValidation {
    /// The changes the batch makes, at most one per file.
    pub changes: Vec<ValidatedChange>,
    /// How many events changed nothing: repeats of one path, events for a
    /// file an overlay holds, and rereads of unchanged content.
    pub deduplicated: u64,
    /// Source files or directories whose reads failed for a reason other
    /// than absence.
    pub unread: Vec<PathBuf>,
}

/// What the disk held for one batch of raw disk events, read ahead of the
/// thread that owns the [`Vfs`], which [`Vfs::apply_disk_stage`] validates
/// without reading the disk again.
pub struct DiskStage {
    /// The admission policy used for the walk and direct reads.
    reader: DiskReader,
    /// The events in arrival order, by canonical path, each created
    /// directory walked.
    events: Vec<Staged>,
    /// What reading each source file the events name gave, by canonical
    /// path.
    reads: FxHashMap<PathBuf, io::Result<DiskRead>>,
    /// The paths a later validation settled, which this stage leaves as
    /// the VFS holds them.
    settled: FxHashSet<PathBuf>,
}

/// One raw event as [`DiskStagePlan::read`] prepared it.
enum Staged {
    /// A created or modified file, or a deleted path.
    Path {
        event: RawFileEvent,
        /// Whether the path is a source file the reader admits, so the VFS
        /// takes it when it doesn't hold it yet.
        admitted: bool,
        /// Whether the VFS held this path when the stage was planned.
        held: bool,
    },
    /// A created directory with what a walk of it found.
    Rescan { dir: PathBuf, walk: Arc<Walk> },
}

/// The event-specific path identities and reader needed to prepare a disk
/// stage on any thread. Captured by the VFS owner without reading contents
/// or walking a directory.
pub struct DiskStagePlan {
    reader: DiskReader,
    events: Vec<(RawFileEvent, bool)>,
}

impl DiskStagePlan {
    /// Walk each created directory without following links or entering a
    /// pruned directory, and read each admitted or held file once.
    pub fn read(self) -> DiskStage {
        let Self { reader, events } = self;
        let mut stage = DiskStage {
            reader,
            events: Vec::with_capacity(events.len()),
            reads: FxHashMap::default(),
            settled: FxHashSet::default(),
        };
        let mut rescans: FxHashMap<PathBuf, Arc<Walk>> = FxHashMap::default();
        for (RawFileEvent { path, kind }, held) in events {
            match kind {
                ChangeKind::Created if path.is_dir() && !held => {
                    let walk = if let Some(cached) = rescans.get(&path) {
                        Arc::clone(cached)
                    } else {
                        let walk = Arc::new(source_files_under(&path, &stage.reader));
                        for file in &walk.files {
                            stage.read_once(file);
                        }
                        rescans.insert(path.clone(), Arc::clone(&walk));
                        walk
                    };
                    stage.events.push(Staged::Rescan { dir: path, walk });
                }
                ChangeKind::Created | ChangeKind::Modified if path.is_dir() => {
                    // A directory that replaced a held file must report a
                    // read failure. Ordinary modified directories require
                    // no content read.
                    if held {
                        stage.read_once(&path);
                    }
                    stage.events.push(Staged::Path {
                        admitted: false,
                        held,
                        event: RawFileEvent { path, kind },
                    });
                }
                ChangeKind::Deleted => stage.events.push(Staged::Path {
                    event: RawFileEvent { path, kind },
                    admitted: false,
                    held,
                }),
                ChangeKind::Created | ChangeKind::Modified => {
                    let admitted = admitted_source(&stage.reader, &path);
                    if admitted || held {
                        stage.read_once(&path);
                    }
                    stage.events.push(Staged::Path {
                        admitted,
                        held,
                        event: RawFileEvent { path, kind },
                    });
                }
            }
        }
        stage
    }
}

impl DiskStage {
    /// Leave every file at or under `path` as the VFS holds it when this
    /// stage is applied: a caller that validated a later event for `path`
    /// while the stage waited calls this, because what the stage read
    /// there is older than what the VFS holds now.
    pub fn leave(&mut self, path: &Path) {
        self.settled.insert(Vfs::canonical_path(path));
    }

    fn read_once(&mut self, path: &Path) {
        if !self.reads.contains_key(path) {
            self.reads
                .insert(path.to_path_buf(), self.reader.read(path));
        }
    }
}

impl Vfs {
    /// Capture canonical event paths, whether each is held and live, and the
    /// reader. Only event paths are looked up; no whole-VFS snapshot or
    /// directory walk is needed on the writer. Read the resulting plan with
    /// [`DiskStagePlan::read`] on the disk worker.
    pub fn prepare_disk_stage(&self, events: &[RawFileEvent]) -> DiskStagePlan {
        let mut canonical_cache: FxHashMap<&Path, PathBuf> = FxHashMap::default();
        let events = events
            .iter()
            .map(|event| {
                let path = canonical_cache
                    .entry(event.path.as_path())
                    .or_insert_with(|| Self::canonical_path(&event.path))
                    .clone();
                let held = self.held(&path).is_some_and(|file| !self.is_deleted(file));
                (
                    RawFileEvent {
                        path,
                        kind: event.kind,
                    },
                    held,
                )
            })
            .collect();
        DiskStagePlan {
            reader: self.disk_reader(),
            events,
        }
    }

    /// Validate a batch of raw disk `events`, in arrival order, into the
    /// changes it makes, each file's durability given by `durability`:
    /// [`Self::prepare_disk_stage`], [`DiskStagePlan::read`] and
    /// [`Self::apply_disk_stage`] for a caller that can read on the writer.
    pub fn validate_disk_events(
        &mut self,
        events: &[RawFileEvent],
        durability: impl Fn(&Path) -> FileDurability,
    ) -> DiskValidation {
        let stage = self.prepare_disk_stage(events).read();
        self.apply_disk_stage(stage, durability)
    }

    /// Validate what `stage` read into the changes its events make, each
    /// file's durability given by `durability`, without reading the disk.
    ///
    /// - A created directory, as a new tree or a rescan of a root after a
    ///   watcher error reports it, names every source file the walk found
    ///   under it: a file the VFS holds is verified as `Modified`, any
    ///   other is `Created`. When the walk completed without an error, a
    ///   admitted source file the VFS holds under the directory that the
    ///   walk didn't find is `Deleted`, so a rescan repairs a missed deletion.
    ///   A modified directory changes no file's text.
    /// - A deleted path the VFS holds no file at names every file the VFS
    ///   holds under it.
    /// - A created or modified file the VFS doesn't hold is taken only when
    ///   its language is known, the reader admits its path, and its read
    ///   found it within the size limit, so neither an excluded path nor an
    ///   oversized file is ever interned (REQ-1089, REQ-1090). A file the
    ///   VFS holds that was read over the limit leaves as a deleted one
    ///   does, and comes back as `Created` once it is read within it.
    ///
    /// The events then coalesce to one per canonical path, as
    /// [`coalesce`] collapses them, and an event for a file an editor
    /// overlay holds now, whatever it held when the stage was read, is
    /// dropped (REQ-1085), as is one for a path [`DiskStage::leave`]
    /// named. A deletion the VFS accepts marks the file deleted, so the
    /// next report of it is a repeat.
    pub fn apply_disk_stage(
        &mut self,
        stage: DiskStage,
        durability: impl Fn(&Path) -> FileDurability,
    ) -> DiskValidation {
        let DiskStage {
            reader,
            events,
            mut reads,
            settled,
        } = stage;
        let unread = events
            .iter()
            .flat_map(|event| match event {
                Staged::Rescan { walk, .. } => walk.unread.as_slice(),
                Staged::Path { .. } => &[],
            })
            .filter(|path| {
                settled.is_empty() || !path.ancestors().any(|ancestor| settled.contains(ancestor))
            })
            .cloned()
            .collect();
        let expanded = self.expand(events, &reader);
        let count = expanded.len() as u64;
        let events = coalesce(expanded);
        let mut validation = DiskValidation {
            changes: Vec::with_capacity(events.len()),
            deduplicated: count.saturating_sub(events.len() as u64),
            unread,
        };
        for event in events {
            if self.held(&event.path).is_some_and(|f| self.has_overlay(f))
                || (!settled.is_empty()
                    && event.path.ancestors().any(|path| settled.contains(path)))
            {
                validation.deduplicated += 1;
                continue;
            }
            let durability = durability(&event.path);
            let read = reads.remove(&event.path);
            match self.validate(event, read, durability) {
                Ok(Some(change)) => validation.changes.push(change),
                Ok(None) => validation.deduplicated += 1,
                Err(path) => {
                    validation.unread.push(path);
                    validation.deduplicated += 1;
                }
            }
        }
        if validation.unread.len() > 1 {
            let mut seen_unread = FxHashSet::default();
            validation
                .unread
                .retain(|path| seen_unread.insert(path.clone()));
        }
        validation
    }

    /// Each staged event as the file events it stands for, a path the VFS
    /// must not intern left out.
    fn expand(&self, events: Vec<Staged>, reader: &DiskReader) -> Vec<RawFileEvent> {
        let mut out = Vec::with_capacity(events.len());
        for staged in events {
            let (event, admitted, held_at_plan) = match staged {
                Staged::Rescan { dir, walk } => {
                    self.rescan(&dir, &walk, reader, &mut out);
                    continue;
                }
                Staged::Path {
                    event,
                    admitted,
                    held,
                } => (event, admitted, held),
            };
            let held = self.held(&event.path);
            match event.kind {
                ChangeKind::Deleted if held.is_none() => {
                    out.extend(self.known_under(&event.path).map(|path| RawFileEvent {
                        path,
                        kind: ChangeKind::Deleted,
                    }));
                }
                ChangeKind::Deleted => out.push(event),
                ChangeKind::Created | ChangeKind::Modified => {
                    if admitted || (held_at_plan && held.is_some_and(|f| !self.is_deleted(f))) {
                        out.push(event);
                    }
                }
            }
        }
        out
    }

    /// The events a rescan of the directory `dir` makes: every admitted
    /// source file `walk` found under it, and a deletion of each admitted
    /// file the VFS holds under it that a complete walk didn't find. A
    /// source-only walk cannot prove absence of an excluded or non-source
    /// path that it skipped.
    fn rescan(&self, dir: &Path, walk: &Walk, reader: &DiskReader, out: &mut Vec<RawFileEvent>) {
        let found: FxHashSet<&Path> = walk.files.iter().map(PathBuf::as_path).collect();
        if walk.complete {
            out.extend(
                self.known_under(dir)
                    .filter(|path| !found.contains(path.as_path()) && admitted_source(reader, path))
                    .map(|path| RawFileEvent {
                        path,
                        kind: ChangeKind::Deleted,
                    }),
            );
        }
        for path in &walk.files {
            let known = self.held(path).is_some_and(|f| !self.is_deleted(f));
            out.push(RawFileEvent {
                path: path.clone(),
                kind: if known {
                    ChangeKind::Modified
                } else {
                    ChangeKind::Created
                },
            });
        }
    }

    /// The canonical path of every file the VFS holds, deleted ones left
    /// out, at or under `dir`.
    fn known_under<'a>(&'a self, dir: &'a Path) -> impl Iterator<Item = PathBuf> + 'a {
        self.files_at_or_under(dir)
            .map(|id| self.file_path(id))
            .map(Path::to_path_buf)
    }

    /// The change one coalesced event makes, given what the stage read at
    /// its path, or `None` for none.
    fn validate(
        &mut self,
        event: RawFileEvent,
        read: Option<io::Result<DiskRead>>,
        durability: FileDurability,
    ) -> Result<Option<ValidatedChange>, PathBuf> {
        let RawFileEvent { path, kind } = event;
        if kind == ChangeKind::Deleted {
            return Ok(self.delete(&path, durability));
        }
        // Every expanded non-deletion was read in the stage, including
        // live paths held when the stage was planned despite their extension
        // or exclusion. Never read a newer revision here.
        let Some(read) = read else { return Err(path) };
        let read = match read {
            Ok(read) => read,
            Err(error) if crate::is_confirmed_absent(error.kind()) => {
                return Ok(self.delete(&path, durability));
            }
            Err(_) => return Err(path),
        };
        if read == DiskRead::TooLarge {
            // REQ-1089: no file over the limit is interned, and one the VFS
            // holds leaves as a deleted one does.
            return Ok(self.delete(&path, durability));
        }
        let known = self.held(&path);
        let file = known.unwrap_or_else(|| {
            let language = FileLanguage::from_path(&path);
            self.intern_canonical(path.clone(), language)
        });
        let arrived = known.is_none() || self.is_deleted(file);
        let was_loaded = self.disk_content(file).is_some();
        let old_hash = self.content_hash(file);
        let old_undecodable = self.undecodable(file);
        self.install(file, read);
        // A lazy entry holds only a known hash without an authoritative
        // decoded `undecodable` record, so its first authoritative disk read
        // must always forward even when the text hash matches (e.g. an
        // encoding-only edit that fixes or alters invalid bytes).
        let unchanged = was_loaded
            && !old_hash.is_unknown()
            && old_hash == self.content_hash(file)
            && old_undecodable == self.undecodable(file);
        if !arrived && unchanged {
            return Ok(None);
        }
        Ok(Some(ValidatedChange {
            file,
            new_content: self.content(file),
            new_hash: self.content_hash(file),
            kind: if arrived {
                ChangeKind::Created
            } else {
                ChangeKind::Modified
            },
            language: self.language(file),
            path: vlie_common::logical_path(&path),
            durability,
            undecodable: self.undecodable(file),
        }))
    }

    /// Mark the file the VFS holds at `path` deleted and return the
    /// deletion, or `None` when it holds none or holds it as deleted.
    fn delete(&mut self, path: &Path, durability: FileDurability) -> Option<ValidatedChange> {
        let file = self.held(path)?;
        if self.is_deleted(file) {
            return None;
        }
        self.mark_deleted(file);
        Some(ValidatedChange {
            file,
            new_content: Arc::from(""),
            new_hash: ContentHash::UNKNOWN,
            kind: ChangeKind::Deleted,
            language: self.language(file),
            path: vlie_common::logical_path(path),
            durability,
            undecodable: None,
        })
    }
}

/// Whether the file at `path` is a Java, Kotlin or Groovy source file the
/// reader admits.
fn admitted_source(reader: &DiskReader, path: &Path) -> bool {
    FileLanguage::from_path(path) != FileLanguage::Unknown && reader.admits_file_path(path)
}

/// What walking a directory for source files found.
struct Walk {
    /// The admitted source files, by canonical path.
    files: Vec<PathBuf>,
    /// Whether every entry under the directory was read.
    complete: bool,
    /// Failed walks whose paths were not confirmed absent.
    unread: Vec<PathBuf>,
}

/// Every admitted source file under the directory `dir`, by canonical path,
/// without following symbolic links or entering a directory `reader`
/// prunes.
fn source_files_under(dir: &Path, reader: &DiskReader) -> Walk {
    let mut walk = Walk {
        files: Vec::new(),
        complete: true,
        unread: Vec::new(),
    };
    if reader.prunes(dir) {
        return walk;
    }
    let entries = WalkDir::new(dir)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| {
            entry.depth() == 0 || !entry.file_type().is_dir() || !reader.prunes(entry.path())
        });
    for entry in entries {
        match entry {
            Ok(entry) if entry.file_type().is_file() => {
                if FileLanguage::from_path(entry.path()) != FileLanguage::Unknown {
                    let path = Vfs::canonical_path(entry.path());
                    if reader.admits_file_path(&path) {
                        walk.files.push(path);
                    }
                }
            }
            Ok(_) => {}
            Err(error) => {
                walk.complete = false;
                if !error
                    .io_error()
                    .is_some_and(|error| crate::is_confirmed_absent(error.kind()))
                {
                    walk.unread
                        .push(Vfs::canonical_path(error.path().unwrap_or(dir)));
                }
            }
        }
    }
    walk
}

#[cfg(test)]
mod tests {
    use super::*;

    fn java(dir: &Path, name: &str, text: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        Vfs::canonical_path(&path)
    }

    fn event(path: &Path, kind: ChangeKind) -> RawFileEvent {
        RawFileEvent {
            path: path.to_path_buf(),
            kind,
        }
    }

    #[test]
    fn review_staging_reads_held_non_source_before_application() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("source.txt");
        std::fs::write(&path, "original").unwrap();
        let mut vfs = Vfs::new();
        let file = vfs.intern_file(&path, FileLanguage::Unknown);
        vfs.load_file(file).unwrap();
        std::fs::write(&path, "staged").unwrap();
        let stage = vfs
            .prepare_disk_stage(&[event(&path, ChangeKind::Modified)])
            .read();
        std::fs::write(&path, "later").unwrap();
        let changes = vfs
            .apply_disk_stage(stage, |_| FileDurability::Medium)
            .changes;
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].new_content.as_ref(), "staged");
    }

    #[test]
    fn staging_reads_only_admitted_or_held_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let normal = java(root, "Normal.java", "class Normal {}");
        let hidden = java(root, ".git/Hidden.kt", "class Hidden");
        let excluded = java(root, ".git/Held.java", "class Held {}");
        let unrelated = java(root, "notes.txt", "not source");
        let held = java(root, "held.txt", "previous");
        let directory = root.join("directory");
        std::fs::create_dir(&directory).unwrap();
        let mut vfs = Vfs::new();
        let held_id = vfs.intern_file(&held, FileLanguage::Unknown);
        let excluded_id = vfs.intern_file(&excluded, FileLanguage::Java);
        vfs.load_file(held_id).unwrap();
        vfs.load_file(excluded_id).unwrap();
        std::fs::write(&held, "staged").unwrap();
        std::fs::write(&excluded, "class Staged {}").unwrap();
        let events: Vec<_> = [&normal, &hidden, &excluded, &unrelated, &held, &directory]
            .into_iter()
            .map(|path| event(path, ChangeKind::Modified))
            .collect();
        let stage = vfs.prepare_disk_stage(&events).read();
        assert_eq!(stage.reads.len(), 3);
        for path in [&normal, &excluded, &held] {
            assert!(
                stage.reads.contains_key(path),
                "missing staged read for {path:?}"
            );
        }
        for path in [&hidden, &unrelated] {
            assert!(
                !stage.reads.contains_key(path),
                "unadmitted read for {path:?}"
            );
        }
        std::fs::write(&held, "later").unwrap();
        let validation = vfs.apply_disk_stage(stage, |_| FileDurability::Medium);
        assert!(validation.unread.is_empty());
        assert_eq!(validation.changes.len(), 3);
        assert_eq!(vfs.content(held_id).as_ref(), "staged");
        assert_eq!(vfs.content(excluded_id).as_ref(), "class Staged {}");
        assert!(vfs.lookup(&hidden).is_none());
        assert!(vfs.lookup(&unrelated).is_none());
    }

    #[test]
    fn rescan_does_not_infer_deletion_of_unadmitted_held_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let excluded = java(root, ".git/Held.java", "class Held {}");
        let unrelated = java(root, "held.txt", "previous");
        let missing = java(root, "Gone.kt", "class Gone");
        let present = java(root, "Keep.java", "class Keep {}");
        let mut vfs = Vfs::new();
        let excluded_id = loaded(&mut vfs, &excluded);
        let unrelated_id = vfs.intern_file(&unrelated, FileLanguage::Unknown);
        vfs.load_file(unrelated_id).unwrap();
        let missing_id = vfs.intern_file(&missing, FileLanguage::Kotlin);
        vfs.load_file(missing_id).unwrap();
        let present_id = loaded(&mut vfs, &present);
        std::fs::remove_file(&missing).unwrap();
        std::fs::write(&present, "class Keep { int n; }").unwrap();
        let changes = vfs
            .validate_disk_events(&[event(root, ChangeKind::Created)], |_| {
                FileDurability::Medium
            })
            .changes;
        assert_eq!(changes.len(), 2);
        assert!(
            changes
                .iter()
                .any(|change| change.file == missing_id && change.kind == ChangeKind::Deleted)
        );
        assert!(
            changes
                .iter()
                .any(|change| change.file == present_id && change.kind == ChangeKind::Modified)
        );
        assert_eq!(vfs.content(present_id).as_ref(), "class Keep { int n; }");
        assert!(!vfs.is_deleted(excluded_id));
        assert!(!vfs.is_deleted(unrelated_id));
        // An explicit deletion of the containing directory still applies to
        // every held file, including those outside source discovery.
        std::fs::remove_dir_all(root).unwrap();
        let deleted = vfs
            .validate_disk_events(&[event(root, ChangeKind::Deleted)], |_| {
                FileDurability::Medium
            })
            .changes;
        assert_eq!(deleted.len(), 3);
        assert!(vfs.is_deleted(excluded_id));
        assert!(vfs.is_deleted(unrelated_id));
        assert!(vfs.is_deleted(present_id));
    }

    #[test]
    fn rescan_applies_captured_file_admission_without_rechecking_path_type() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut vfs = Vfs::new();

        // A file named like a built-in excluded directory (`target`) is
        // admitted as a file; once replaced by a directory, `admits_path`
        // queries the filesystem and excludes it, whereas `admits_file_path`
        // retains the captured file classification without rechecking type.
        let target_name = root.join("target");
        std::fs::write(&target_name, "not a directory").unwrap();
        assert!(vfs.disk_reader().admits_file_path(&target_name));
        std::fs::remove_file(&target_name).unwrap();
        std::fs::create_dir(&target_name).unwrap();
        assert!(vfs.disk_reader().admits_file_path(&target_name));
        assert!(!vfs.disk_reader().admits_path(&target_name));

        let path = java(root, "Gone.java", "class Gone {}");
        let file = loaded(&mut vfs, &path);
        assert!(vfs.disk_reader().admits_file_path(&path));
        std::fs::remove_file(&path).unwrap();
        let stage = vfs
            .prepare_disk_stage(&[event(root, ChangeKind::Created)])
            .read();
        // A later type change cannot determine which absent file paths this
        // earlier source-only walk had admitted.
        std::fs::create_dir(&path).unwrap();
        let validation = vfs.apply_disk_stage(stage, |_| FileDurability::Medium);
        assert!(validation.unread.is_empty());
        assert_eq!(validation.changes.len(), 1);
        assert_eq!(validation.changes[0].file, file);
        assert_eq!(validation.changes[0].kind, ChangeKind::Deleted);
    }

    #[test]
    fn staging_leaves_unadmitted_paths_interned_after_planning() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = [
            java(tmp.path(), ".git/Hidden.kt", "class Hidden"),
            java(tmp.path(), "notes.txt", "old"),
        ];
        let mut vfs = Vfs::new();
        let events: Vec<_> = paths
            .iter()
            .map(|path| event(path, ChangeKind::Modified))
            .collect();
        let plan = vfs.prepare_disk_stage(&events);
        let stage = plan.read();
        assert!(stage.reads.is_empty());
        let files: Vec<_> = paths
            .iter()
            .map(|path| {
                let file = vfs.intern_file(path, FileLanguage::from_path(path));
                std::fs::write(path, "new").unwrap();
                vfs.load_file(file).unwrap();
                file
            })
            .collect();
        let validation = vfs.apply_disk_stage(stage, |_| FileDurability::Medium);
        assert!(validation.unread.is_empty());
        assert!(validation.changes.is_empty());
        for file in files {
            assert_eq!(vfs.content(file).as_ref(), "new", "late file {file:?}");
        }
    }

    fn validate(vfs: &mut Vfs, events: impl AsRef<[RawFileEvent]>) -> Vec<(PathBuf, ChangeKind)> {
        vfs.validate_disk_events(events.as_ref(), |_| FileDurability::Medium)
            .changes
            .into_iter()
            .map(|c| (vfs.file_path(c.file).to_path_buf(), c.kind))
            .collect()
    }

    fn loaded(vfs: &mut Vfs, path: &Path) -> FileId {
        let file = vfs.intern_file(path, FileLanguage::Java);
        vfs.load_file(file).unwrap();
        file
    }

    #[cfg(unix)]
    #[test]
    fn validation_reports_unreadable_source_and_recovers_without_deletion() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let path = java(tmp.path(), "A.java", "class A {}");
        let mut vfs = Vfs::new();
        let id = loaded(&mut vfs, &path);
        std::fs::write(&path, "class A { int n; }").unwrap();
        let permissions = path.metadata().unwrap().permissions();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o0)).unwrap();
        let denied = std::fs::read(&path).is_err();
        let events = [event(&path, ChangeKind::Modified)];
        let result = vfs.validate_disk_events(&events, |_| FileDurability::Medium);
        std::fs::set_permissions(&path, permissions).unwrap();
        if denied {
            assert_eq!(result.unread, vec![path.clone()]);
            assert!(result.changes.is_empty());
            assert!(!vfs.is_deleted(id));
            assert_eq!(&*vfs.content(id), "class A {}");
        }
        let recovered = vfs.validate_disk_events(&events, |_| FileDurability::Medium);
        assert!(recovered.unread.is_empty());
        assert_eq!(vfs.lookup(&path), Some(id));
        assert_eq!(&*vfs.content(id), "class A { int n; }");
        if denied {
            assert_eq!(recovered.changes.len(), 1);
        }
        std::fs::remove_file(&path).unwrap();
        let gone = vfs.validate_disk_events(&events, |_| FileDurability::Medium);
        assert!(gone.unread.is_empty());
        assert_eq!(gone.changes[0].kind, ChangeKind::Deleted);
    }

    #[cfg(unix)]
    #[test]
    fn validation_reports_unreadable_directory_and_recovers_without_deletion() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let root = Vfs::canonical_path(tmp.path());
        let file = java(&root, "src/A.java", "class A {}");
        let dir = root.join("src");
        let mut vfs = Vfs::new();
        let id = loaded(&mut vfs, &file);
        std::fs::write(&file, "class A { int n; }").unwrap();
        let permissions = dir.metadata().unwrap().permissions();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o0)).unwrap();
        let denied = std::fs::read_dir(&dir).is_err();
        let events = [event(&root, ChangeKind::Created)];
        let result = vfs.validate_disk_events(&events, |_| FileDurability::Medium);
        std::fs::set_permissions(&dir, permissions).unwrap();
        if denied {
            assert_eq!(result.unread, [dir]);
            assert!(result.changes.is_empty());
            assert!(!vfs.is_deleted(id));
            assert_eq!(&*vfs.content(id), "class A {}");
        }
        let recovered = vfs.validate_disk_events(&events, |_| FileDurability::Medium);
        assert!(recovered.unread.is_empty());
        assert_eq!(&*vfs.content(id), "class A { int n; }");
    }

    #[test]
    fn an_incomplete_directory_stage_reports_unread_paths_without_deleting_members() {
        let tmp = tempfile::tempdir().unwrap();
        let root = Vfs::canonical_path(tmp.path());
        let file = java(&root, "unread/A.java", "class A {}");
        let unread = root.join("unread");
        let mut vfs = Vfs::new();
        let id = loaded(&mut vfs, &file);
        let stage = DiskStage {
            reader: vfs.disk_reader(),
            events: vec![Staged::Rescan {
                dir: root,
                walk: Arc::new(Walk {
                    files: Vec::new(),
                    complete: false,
                    unread: vec![unread.clone()],
                }),
            }],
            reads: FxHashMap::default(),
            settled: FxHashSet::default(),
        };
        let result = vfs.apply_disk_stage(stage, |_| FileDurability::Medium);
        assert_eq!(result.unread, [unread]);
        assert!(result.changes.is_empty());
        assert!(!vfs.is_deleted(id));
    }

    /// SPC-0140: a rescan of a directory brings every file under it into
    /// line with the disk, deletions included, and an overlay keeps its
    /// file out of it.
    #[test]
    fn a_rescan_reports_new_changed_and_missing_files() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let kept = java(root, "src/Kept.java", "class Kept {}");
        let edited = java(root, "src/Edited.java", "class Edited {}");
        let gone = java(root, "src/Gone.java", "class Gone {}");
        let open = java(root, "src/Open.java", "class Open {}");
        let mut vfs = Vfs::new();
        for path in [&kept, &edited, &gone, &open] {
            loaded(&mut vfs, path);
        }
        let open_id = vfs.lookup(&open).unwrap();
        vfs.set_overlay(open_id, "class Open { int x; }");
        std::fs::write(&edited, "class Edited { int y; }").unwrap();
        std::fs::remove_file(&gone).unwrap();
        std::fs::remove_file(&open).unwrap();
        let added = java(root, "src/Added.java", "class Added {}");

        let mut changes = validate(&mut vfs, vec![event(root, ChangeKind::Created)]);
        changes.sort_by(|a, b| a.0.cmp(&b.0));
        let mut expected = vec![
            (added, ChangeKind::Created),
            (edited, ChangeKind::Modified),
            (gone, ChangeKind::Deleted),
        ];
        expected.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(changes, expected);
        assert!(!vfs.is_deleted(open_id));
    }

    /// REQ-1085, REQ-8255: a stage reads the disk without the VFS, and the
    /// overlay an editor set between the read and its application keeps the
    /// file out of the changes, while the rest of the stage applies.
    #[test]
    fn an_overlay_set_after_the_stage_was_read_keeps_its_file() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let opened = java(root, "Opened.java", "class Opened {}");
        let saved = java(root, "Saved.java", "class Saved {}");
        let mut vfs = Vfs::new();
        let opened_id = loaded(&mut vfs, &opened);
        loaded(&mut vfs, &saved);
        std::fs::write(&opened, "class Opened { int disk; }").unwrap();
        std::fs::write(&saved, "class Saved { int disk; }").unwrap();

        let stage = vfs
            .prepare_disk_stage(&[event(root, ChangeKind::Created)])
            .read();
        vfs.set_overlay(opened_id, "class Opened { int editor; }");
        let validation = vfs.apply_disk_stage(stage, |_| FileDurability::Medium);

        let changed: Vec<&Path> = validation
            .changes
            .iter()
            .map(|c| vfs.file_path(c.file))
            .collect();
        assert_eq!(changed, [saved.as_path()]);
        assert_eq!(&*vfs.content(opened_id), "class Opened { int editor; }");
    }

    /// A stage leaves a file a later event settled while the stage waited,
    /// so its older read never replaces the newer text, nor deletes a file
    /// created since its walk.
    #[test]
    fn a_stage_leaves_what_a_later_event_settled() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let edited = java(root, "src/Edited.java", "class Edited {}");
        let other = java(root, "Other.java", "class Other {}");
        let mut vfs = Vfs::new();
        let edited_id = loaded(&mut vfs, &edited);
        loaded(&mut vfs, &other);
        std::fs::write(&edited, "class Edited { int staged; }").unwrap();
        std::fs::write(&other, "class Other { int staged; }").unwrap();
        let mut stage = vfs
            .prepare_disk_stage(&[event(root, ChangeKind::Created)])
            .read();

        std::fs::write(&edited, "class Edited { int later; }").unwrap();
        let created = java(root, "src/Created.java", "class Created {}");
        let later = validate(
            &mut vfs,
            vec![
                event(&edited, ChangeKind::Modified),
                event(&created, ChangeKind::Created),
            ],
        );
        assert_eq!(later.len(), 2);
        stage.leave(&root.join("src"));
        stage.leave(&root.join("src"));
        let staged = vfs
            .apply_disk_stage(stage, |_| FileDurability::Medium)
            .changes;

        let changed: Vec<&Path> = staged.iter().map(|c| vfs.file_path(c.file)).collect();
        assert_eq!(changed, [other.as_path()]);
        assert_eq!(&*vfs.content(edited_id), "class Edited { int later; }");
        assert!(!vfs.is_deleted(vfs.lookup(&created).unwrap()));
    }

    /// REQ-1089, REQ-1090: a rescan never interns a file under an excluded
    /// directory, and a created file there is dropped before interning.
    #[test]
    fn an_excluded_path_is_never_interned() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let hidden = java(root, ".git/Hidden.java", "class Hidden {}");
        let built = java(root, "build/classes/Built.java", "class Built {}");
        let source = java(root, "src/A.java", "class A {}");
        let mut vfs = Vfs::new();

        let changes = validate(
            &mut vfs,
            vec![
                event(root, ChangeKind::Created),
                event(&hidden, ChangeKind::Created),
                event(&built, ChangeKind::Modified),
            ],
        );
        assert_eq!(changes, vec![(source, ChangeKind::Created)]);
        assert!(vfs.lookup(&hidden).is_none());
        assert!(vfs.lookup(&built).is_none());
    }

    /// REQ-1089: a file under a built-in excluded directory is never interned,
    /// by a direct event or by a rescan of its parent directory.
    #[test]
    fn a_file_in_a_builtin_excluded_dir_is_never_interned() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let excluded = java(root, "node_modules/pkg/Draft.java", "class Draft {}");
        let compiled = java(root, "target/classes/Out.java", "class Out {}");
        let source = java(root, "src/A.java", "class A {}");
        let mut vfs = Vfs::new();

        let changes = validate(
            &mut vfs,
            vec![
                event(&excluded, ChangeKind::Created),
                event(&compiled, ChangeKind::Created),
                event(root, ChangeKind::Created),
            ],
        );
        assert_eq!(changes, vec![(source, ChangeKind::Created)]);
        assert!(vfs.lookup(&excluded).is_none());
        assert!(vfs.lookup(&compiled).is_none());
    }

    /// REQ-1089: a source over the size limit gets no id, whether a direct
    /// event or a rescan of its directory reports it.
    #[test]
    fn a_file_over_the_size_limit_is_never_interned() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let big = java(root, "Big.java", "class Big { /* past the limit */ }");
        let small = java(root, "S.java", "class S {}");
        let mut vfs = Vfs::new().with_max_file_size(16);

        let direct = validate(
            &mut vfs,
            vec![
                event(&big, ChangeKind::Created),
                event(&big, ChangeKind::Modified),
            ],
        );
        assert_eq!(direct, vec![]);
        assert!(vfs.lookup(&big).is_none(), "a direct event interned it");

        let rescanned = validate(&mut vfs, vec![event(root, ChangeKind::Created)]);
        assert_eq!(rescanned, vec![(small, ChangeKind::Created)]);
        assert!(vfs.lookup(&big).is_none(), "a rescan interned it");
    }

    /// REQ-1089, REQ-1094: a held file that grows past the size limit
    /// leaves once, as a deletion, reports nothing while it stays over the
    /// limit, and comes back under its id when it shrinks.
    #[test]
    fn a_held_file_that_outgrows_the_limit_leaves_until_it_shrinks() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let path = java(root, "G.java", "class G {}");
        let mut vfs = Vfs::new().with_max_file_size(16);
        let file = loaded(&mut vfs, &path);

        std::fs::write(&path, "class G { /* past the limit */ }").unwrap();
        let grown = validate(&mut vfs, vec![event(&path, ChangeKind::Modified)]);
        assert_eq!(grown, vec![(path.clone(), ChangeKind::Deleted)]);
        assert!(vfs.is_deleted(file));
        assert_eq!(vfs.all_files().count(), 0);

        let again = validate(
            &mut vfs,
            vec![
                event(&path, ChangeKind::Modified),
                event(root, ChangeKind::Created),
            ],
        );
        assert_eq!(again, vec![], "a file still over the limit is a touch");

        std::fs::write(&path, "class G{int x;}").unwrap();
        let shrunk = vfs.validate_disk_events(&[event(&path, ChangeKind::Modified)], |_| {
            FileDurability::Medium
        });
        assert_eq!(shrunk.changes.len(), 1);
        assert_eq!(shrunk.changes[0].file, file);
        assert_eq!(shrunk.changes[0].kind, ChangeKind::Created);
        assert_eq!(&*shrunk.changes[0].new_content, "class G{int x;}");
    }

    /// A trusted root's files arrive even where an exclusion covers them,
    /// as bootstrap indexes a synced build's generated sources.
    #[test]
    fn a_trusted_root_admits_an_excluded_path() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let generated = java(root, "out/gen/G.java", "class G {}");
        let mut vfs = Vfs::new();
        vfs.set_trusted_roots([root.join("out/gen")]);
        let changes = validate(&mut vfs, vec![event(root, ChangeKind::Created)]);
        assert_eq!(changes, vec![(generated, ChangeKind::Created)]);
    }

    /// REQ-8259, REQ-8266: a rename chain in one report, `B` to `C` and `A`
    /// to `B`, validates each destination once, with `B`'s new text.
    #[test]
    fn a_rename_chain_validates_each_path_once() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let a = java(root, "A.java", "class A {}");
        let b = java(root, "B.java", "class B {}");
        let mut vfs = Vfs::new();
        let a_id = loaded(&mut vfs, &a);
        let b_id = loaded(&mut vfs, &b);
        std::fs::rename(&b, root.join("C.java")).unwrap();
        std::fs::rename(&a, &b).unwrap();
        let c = Vfs::canonical_path(&root.join("C.java"));

        let validation = vfs.validate_disk_events(
            &[
                event(&b, ChangeKind::Deleted),
                event(&c, ChangeKind::Created),
                event(&a, ChangeKind::Deleted),
                event(&b, ChangeKind::Created),
            ],
            |_| FileDurability::Medium,
        );
        let changes: Vec<(FileId, ChangeKind, String)> = validation
            .changes
            .iter()
            .map(|c| (c.file, c.kind, c.new_content.to_string()))
            .collect();
        assert_eq!(changes.len(), 3, "{changes:?}");
        assert!(changes.contains(&(b_id, ChangeKind::Modified, "class A {}".into())));
        assert!(changes.contains(&(a_id, ChangeKind::Deleted, String::new())));
        let c_id = vfs.lookup(&c).unwrap();
        assert!(changes.contains(&(c_id, ChangeKind::Created, "class B {}".into())));
    }

    /// A lazy entry lacks an authoritative decoded `undecodable` record in the
    /// VFS, so its first disk validation forwards both directions of a
    /// same-hash encoding-only edit (clearing or altering invalid bytes).
    #[test]
    fn lazy_entry_forwards_first_authoritative_read_for_same_hash_encoding_edits() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let text = "class E { /* \u{FFFD} */ }";
        let hash = ContentHash::of(text);

        // Direction 1: invalid byte 0xFF replaced by valid UTF-8 U+FFFD
        // (same text hash, undecodable cleared from Some -> None).
        let clear_path = Vfs::canonical_path(&root.join("Clear.java"));
        std::fs::write(&clear_path, text.as_bytes()).unwrap();
        let mut vfs = Vfs::new();
        let clear_id = vfs
            .intern_lazy(&clear_path, FileLanguage::Java, hash, None)
            .unwrap();
        let cleared = vfs.validate_disk_events(&[event(&clear_path, ChangeKind::Modified)], |_| {
            FileDurability::Medium
        });
        assert_eq!(cleared.changes.len(), 1);
        assert_eq!(cleared.changes[0].file, clear_id);
        assert_eq!(cleared.changes[0].new_hash, hash);
        assert!(cleared.changes[0].undecodable.is_none());
        // Once loaded, a repeat unchanged read deduplicates normally.
        let repeat = vfs.validate_disk_events(&[event(&clear_path, ChangeKind::Modified)], |_| {
            FileDurability::Medium
        });
        assert!(repeat.changes.is_empty());

        // Direction 2: invalid byte 0xFF replaced by invalid byte 0xFE
        // (same text hash, undecodable changes to 0xFE).
        let alter_path = Vfs::canonical_path(&root.join("Alter.java"));
        std::fs::write(&alter_path, b"class E { /* \xFE */ }").unwrap();
        let alter_id = vfs
            .intern_lazy(&alter_path, FileLanguage::Java, hash, None)
            .unwrap();
        let altered = vfs.validate_disk_events(&[event(&alter_path, ChangeKind::Modified)], |_| {
            FileDurability::Medium
        });
        assert_eq!(altered.changes.len(), 1);
        assert_eq!(altered.changes[0].file, alter_id);
        assert_eq!(altered.changes[0].new_hash, hash);
        assert_eq!(
            altered.changes[0].undecodable.as_ref().unwrap().sequences[0]
                .bytes
                .as_ref(),
            &[0xFE]
        );
    }

    /// Replacing a held source file with a directory routes its `Modified`
    /// event into `DiskValidation::unread` without deleting it, and a later
    /// readable file at the same path recovers cleanly.
    #[test]
    fn held_file_replaced_by_directory_is_classified_unread_and_recovers() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let path = java(root, "Replaced.java", "class Replaced {}");
        let mut vfs = Vfs::new();
        let id = loaded(&mut vfs, &path);

        // Ordinary unheld directories are still ignored on `Modified`.
        let dir_only = vfs.validate_disk_events(&[event(root, ChangeKind::Modified)], |_| {
            FileDurability::Medium
        });
        assert!(dir_only.changes.is_empty() && dir_only.unread.is_empty());

        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        let unread = vfs.validate_disk_events(&[event(&path, ChangeKind::Modified)], |_| {
            FileDurability::Medium
        });
        assert!(unread.changes.is_empty());
        assert_eq!(unread.unread, std::slice::from_ref(&path));
        assert!(!vfs.is_deleted(id));

        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, "class Replaced { int ok; }").unwrap();
        let recovered = vfs.validate_disk_events(&[event(&path, ChangeKind::Modified)], |_| {
            FileDurability::Medium
        });
        assert!(recovered.unread.is_empty());
        assert_eq!(recovered.changes.len(), 1);
        assert_eq!(recovered.changes[0].file, id);
        assert_eq!(
            recovered.changes[0].new_content.as_ref(),
            "class Replaced { int ok; }"
        );
    }

    /// Replacing a held source file with a directory routes its `Created`
    /// event into `DiskValidation::unread` without deleting it, matching
    /// `Modified` and SPC-0140.
    #[test]
    fn created_directory_replacing_held_file_reports_unread() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let path = java(root, "Replaced.java", "class Replaced {}");
        let mut vfs = Vfs::new();
        let id = loaded(&mut vfs, &path);

        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        let unread = vfs.validate_disk_events(&[event(&path, ChangeKind::Created)], |_| {
            FileDurability::Medium
        });
        assert!(unread.changes.is_empty());
        assert_eq!(unread.unread, std::slice::from_ref(&path));
        assert!(!vfs.is_deleted(id));

        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, "class Replaced { int ok; }").unwrap();
        let recovered = vfs.validate_disk_events(&[event(&path, ChangeKind::Created)], |_| {
            FileDurability::Medium
        });
        assert!(recovered.unread.is_empty());
        assert_eq!(recovered.changes.len(), 1);
        assert_eq!(recovered.changes[0].file, id);
        assert_eq!(
            recovered.changes[0].new_content.as_ref(),
            "class Replaced { int ok; }"
        );
    }

    /// A `Created` event targeting a pruned excluded directory (`.git`,
    /// `target/classes`, `node_modules`) returns immediately without walking
    /// top-level entries or reporting unread errors.
    #[test]
    fn created_pruned_excluded_directory_is_not_walked_or_reported_unread() {
        let tmp = tempfile::tempdir().unwrap();
        let root = Vfs::canonical_path(tmp.path());
        let git_file = java(&root, ".git/Hidden.java", "class Hidden {}");
        let classes_file = java(&root, "target/classes/Out.java", "class Out {}");
        let git_dir = root.join(".git");
        let classes_dir = root.join("target/classes");

        #[cfg(unix)]
        let restore_perms = {
            use std::os::unix::fs::PermissionsExt;
            let locked = git_dir.join("locked");
            std::fs::create_dir(&locked).unwrap();
            let orig = locked.metadata().unwrap().permissions();
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
            (locked, orig)
        };

        let mut vfs = Vfs::new();
        let events = [
            event(&git_dir, ChangeKind::Created),
            event(&classes_dir, ChangeKind::Created),
        ];
        let stage = vfs.prepare_disk_stage(&events).read();
        assert!(stage.reads.is_empty());
        let validation = vfs.apply_disk_stage(stage, |_| FileDurability::Medium);

        #[cfg(unix)]
        {
            std::fs::set_permissions(&restore_perms.0, restore_perms.1).unwrap();
        }

        assert!(validation.changes.is_empty());
        assert!(validation.unread.is_empty());
        assert!(vfs.lookup(&git_file).is_none());
        assert!(vfs.lookup(&classes_file).is_none());
    }

    /// Duplicate `Created` events for the same directory in one batch share
    /// one walk and report each unread path at most once.
    #[test]
    fn duplicate_created_dir_events_deduplicate_unread() {
        let tmp = tempfile::tempdir().unwrap();
        let root = Vfs::canonical_path(tmp.path());
        let file = java(&root, "unread/A.java", "class A {}");
        let unread = root.join("unread");
        let mut vfs = Vfs::new();
        let _id = loaded(&mut vfs, &file);

        let shared_walk = Arc::new(Walk {
            files: Vec::new(),
            complete: false,
            unread: vec![unread.clone()],
        });
        let stage = DiskStage {
            reader: vfs.disk_reader(),
            events: vec![
                Staged::Rescan {
                    dir: root.clone(),
                    walk: Arc::clone(&shared_walk),
                },
                Staged::Rescan {
                    dir: root,
                    walk: shared_walk,
                },
            ],
            reads: FxHashMap::default(),
            settled: FxHashSet::default(),
        };
        let result = vfs.apply_disk_stage(stage, |_| FileDurability::Medium);
        assert_eq!(result.unread, std::slice::from_ref(&unread));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            let scan_root = Vfs::canonical_path(tmp.path());
            let orig = unread.metadata().unwrap().permissions();
            std::fs::set_permissions(&unread, std::fs::Permissions::from_mode(0o000)).unwrap();
            let denied = std::fs::read_dir(&unread).is_err();
            let events = [
                event(&scan_root, ChangeKind::Created),
                event(&scan_root, ChangeKind::Created),
            ];
            let res = vfs.validate_disk_events(&events, |_| FileDurability::Medium);
            std::fs::set_permissions(&unread, orig).unwrap();
            if denied {
                assert_eq!(res.unread, std::slice::from_ref(&unread));
            }
        }
    }
}
