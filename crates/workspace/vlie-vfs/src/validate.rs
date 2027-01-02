// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Validating disk events against the VFS: the one rule every disk route
//! follows, the change pipeline's and the language server's alike.
//!
//! Validation captures event identities on the VFS owner, then does the
//! directory walks and file reads away from that thread when needed.
//! [`Vfs::prepare_disk_stage`](crate::Vfs::prepare_disk_stage) canonicalizes event paths and captures which
//! of them are held. [`DiskStagePlan::read`] walks each created directory
//! and reads admitted or already-held files the events name.
//! [`Vfs::apply_disk_stage`](crate::Vfs::apply_disk_stage) then reads nothing: it expands the events to
//! the files they affect (an excluded path or a file over the size limit is
//! never interned), coalesces them to one per canonical path, drops those
//! for a file an editor overlay holds, and compares what was read with what
//! the VFS held, so an unchanged file makes no change (REQ-1094).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::{ContentHash, FileId, Undecodable};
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
    /// Logical `/`-separated path (see [`vlie_core::logical_path`]); consumed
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

/// Filesystem observations required to prepare a disk stage. Implementations
/// must return canonical source paths admitted by the same reader policy as
/// the plan. A complete walk certifies every admitted source beneath its root.
pub trait DiskStageSource {
    /// Whether a path currently names a directory.
    fn is_directory(&self, path: &Path) -> bool;

    /// Walk the admitted source paths below a directory.
    fn walk_sources(&self, path: &Path) -> Walk;

    /// Capture the decoded contents or read failure of one source path.
    ///
    /// # Errors
    ///
    /// Returns the original I/O error kind. Only `NotFound` and
    /// `NotADirectory` establish absence; other failures keep the existing
    /// file and report it unread. Oversized files return `DiskRead::TooLarge`.
    fn read_source(&self, path: &Path) -> io::Result<DiskRead>;
}

impl DiskStageSource for DiskReader {
    fn is_directory(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn walk_sources(&self, path: &Path) -> Walk {
        source_files_under(path, self)
    }

    fn read_source(&self, path: &Path) -> io::Result<DiskRead> {
        self.read(path)
    }
}

impl DiskStagePlan {
    /// Walk each created directory without following links or entering a
    /// pruned directory, and read each admitted or held file once.
    pub fn read(self) -> DiskStage {
        let reader = self.reader.clone();
        self.read_from(&reader)
    }

    /// Prepare a stage from a source of filesystem observations. The plan
    /// retains its admission policy and coalesces repeated read requests.
    pub fn read_from(self, source: &impl DiskStageSource) -> DiskStage {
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
                ChangeKind::Created if !held && source.is_directory(&path) => {
                    let walk = if let Some(cached) = rescans.get(&path) {
                        Arc::clone(cached)
                    } else {
                        let walk = Arc::new(source.walk_sources(&path));
                        for file in &walk.files {
                            stage.read_once(source, file);
                        }
                        rescans.insert(path.clone(), Arc::clone(&walk));
                        walk
                    };
                    stage.events.push(Staged::Rescan { dir: path, walk });
                }
                ChangeKind::Created | ChangeKind::Modified if source.is_directory(&path) => {
                    // A directory that replaced a held file must report a
                    // read failure. Ordinary modified directories require
                    // no content read.
                    if held {
                        stage.read_once(source, &path);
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
                        stage.read_once(source, &path);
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

    fn read_once(&mut self, source: &impl DiskStageSource, path: &Path) {
        if !self.reads.contains_key(path) {
            self.reads
                .insert(path.to_path_buf(), source.read_source(path));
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
            path: vlie_core::logical_path(&path),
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
            path: vlie_core::logical_path(path),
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
pub struct Walk {
    /// The admitted source files, by canonical path.
    pub files: Vec<PathBuf>,
    /// Whether every entry under the directory was read.
    pub complete: bool,
    /// Failed walks whose paths were not confirmed absent.
    pub unread: Vec<PathBuf>,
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
