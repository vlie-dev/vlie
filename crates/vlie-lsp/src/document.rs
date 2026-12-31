// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The one resolver every document request reads its document through
//! (ADR-0458, SPC-0280).
//!
//! A request's URI names a workspace file, a library document by its
//! `vlie-lib` URI, or a library document by the path of the copy the server
//! extracted for a client that fetches no content. `locate` reads which on
//! the main loop, where the file table is, and `Document::resolve` finds the
//! document on a snapshot. A handler gets the `Document` and answers both
//! kinds; none decides by URI scheme.

use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::sync::Arc;

use gen_lsp_types::{
    DidChangeTextDocumentParams, DidCloseTextDocumentParams, DidOpenTextDocumentParams,
    TextDocumentContentChangeEvent,
};
use rustc_hash::FxHashMap;
use salsa::Durability;
use vlie_common::{FileId, Language};
use vlie_parser::LineIndex;
use vlie_salsa::{Db, SourceFile, VfsChange, VlieDatabase, apply_vfs_changes};
use vlie_service::document::SyntaxDocument;
use vlie_service::library::LibraryDocument;
use vlie_vfs::{FileLanguage, Vfs};

use crate::delivery;
use crate::guard::Update;
use crate::position::{Encoding, PositionCodec};
use crate::server::{OpenDocument, ServerState};
use crate::structure::Text;
use crate::uri;

/// Where a request's URI points, as the main loop can tell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Located {
    /// A workspace file.
    File(FileId),
    /// A library document, by its document path.
    Library(String),
    /// Nothing the server holds.
    Nothing,
}

/// Where `uri` points: a `vlie-lib` URI or a path under the extracted
/// copies' root names a library document, and any other path a workspace
/// file.
pub(crate) fn locate(state: &ServerState, uri: &gen_lsp_types::Uri) -> Located {
    if let Some(path) = uri::library_path(uri) {
        return Located::Library(path);
    }
    let Some(path) = uri::to_path(uri) else {
        return Located::Nothing;
    };
    if let Some(document) = extracted_document_path(&state.library_root, &path) {
        return Located::Library(document);
    }
    state
        .workspace
        .vfs
        .lookup(&path)
        .map_or(Located::Nothing, Located::File)
}

pub(crate) use vlie_service::library::extracted_document_path;

/// The document a request answers on.
#[derive(Clone)]
pub(crate) enum Document {
    /// A workspace file.
    Workspace(SourceFile),
    /// A library class's read-only document.
    Library(Arc<LibraryDocument>),
}

impl Document {
    /// The document `located` names on `db`, or `None` when it has none.
    pub(crate) fn resolve(db: &VlieDatabase, located: &Located) -> Option<Self> {
        match located {
            Located::File(file) => db.lookup_file(*file).map(Document::Workspace),
            Located::Library(path) => {
                vlie_service::library::library_document_at(db, path).map(Document::Library)
            }
            Located::Nothing => None,
        }
    }

    /// The workspace file, or `None` for a library document, which a
    /// request that edits or analyzes a body answers without.
    pub(crate) fn workspace(&self) -> Option<SourceFile> {
        match self {
            Document::Workspace(file) => Some(*file),
            Document::Library(_) => None,
        }
    }

    /// The document as its syntax, which the syntax-only requests read.
    pub(crate) fn syntax(&self) -> SyntaxDocument {
        match self {
            Document::Workspace(file) => SyntaxDocument::File(*file),
            Document::Library(document) => SyntaxDocument::Library(document.clone()),
        }
    }

    /// The document's text, for converting its byte ranges.
    pub(crate) fn text(&self, db: &VlieDatabase, encoding: Encoding) -> Text {
        match self {
            Document::Workspace(file) => Text::of(db, *file, encoding),
            Document::Library(document) => Text::new(document.text.clone(), encoding),
        }
    }
}

impl ServerState {
    /// Whether any id in `ids` lacks a Salsa `SourceFile` or is missing from
    /// `Workspace::files`.
    pub(crate) fn missing_from_db_or_workspace(&self, ids: &[FileId]) -> bool {
        let workspace_files = self
            .workspace
            .db
            .workspace()
            .map(|w| w.files(&self.workspace.db));
        ids.iter().any(|&id| {
            self.workspace.db.lookup_file(id).is_none()
                || workspace_files
                    .as_ref()
                    .is_some_and(|files| !files.contains(&id))
        })
    }

    /// Put every open document's editor text back into the database and ensure
    /// every view of each open document is listed in `Workspace::files`.
    pub(crate) fn reapply_open_documents(&mut self) {
        let mut documents: Vec<_> = self
            .workspace
            .vfs
            .all_files()
            .filter(|&file| self.workspace.vfs.has_overlay(file))
            .map(|file| (self.workspace.vfs.file_path(file).to_path_buf(), file))
            .collect();
        documents.sort_by(|(a, _), (b, _)| a.cmp(b));
        let mut reapplied = FxHashMap::default();
        for (path, document) in documents {
            let Some(text) = self.overlay_text(document) else {
                continue;
            };
            let language = language_of(&path);
            let file = self
                .workspace
                .vfs
                .intern_file(&path, file_language(language));
            self.workspace.vfs.set_overlay(file, text.clone());
            let ids = self.workspace.vfs.ids_of(file);
            if self.missing_from_db_or_workspace(&ids) {
                self.before_db_mutation(Update::Document);
                let change = vlie_vfs::ValidatedChange {
                    file,
                    new_hash: vlie_common::ContentHash::of(&text),
                    new_content: text,
                    kind: vlie_vfs::ChangeKind::Created,
                    language: file_language(language),
                    path: vlie_common::logical_path(self.workspace.vfs.file_path(file)),
                    durability: vlie_vfs::FileDurability::Low,
                    undecodable: None,
                };
                let summary = vlie_workspace::apply_validated_changes(
                    &mut self.workspace.db,
                    &mut self.workspace.vfs,
                    &self.workspace.layout,
                    vec![change],
                );
                for file in summary.added {
                    self.workspace.usages.track(&self.workspace.vfs, file);
                }
            } else {
                self.set_text(file, &text, Durability::LOW);
            }
            reapplied.insert(path, file);
        }
        for (open_path, entry) in &mut self.open {
            if let Some(&file) = reapplied.get(&Vfs::canonical_path(open_path)) {
                entry.file = file;
            }
        }
    }

    /// Give `file` and each of its views `text`, so every compilation that
    /// compiles the file analyzes the same text.
    pub(crate) fn set_text(&mut self, file: FileId, text: &Arc<str>, durability: Durability) {
        self.set_disk_text(file, text, None, durability);
    }

    /// [`Self::set_text`] for a `didChange` edit: uses [`Update::DocumentEdit`]
    /// so retained diagnostic reports for untouched files survive a body-only
    /// edit, and reports whether any view actually changed.
    fn set_edited_text(&mut self, file: FileId, text: &Arc<str>, durability: Durability) -> bool {
        let changes: Vec<VfsChange> = self
            .workspace
            .vfs
            .ids_of(file)
            .into_iter()
            .filter(|&id| self.workspace.db.lookup_file(id).is_some())
            .map(|id| VfsChange::modify(id, text.clone(), durability))
            .filter(|change| change.writes(&self.workspace.db))
            .collect();
        if changes.is_empty() {
            return false;
        }
        self.before_db_mutation(Update::DocumentEdit);
        apply_vfs_changes(&mut self.workspace.db, &changes);
        true
    }

    /// Capture the pre-edit [`vlie_service::diagnostics::CrossFileSurface`] of
    /// each view in `views` when the diagnostic cache holds entries, without
    /// ever holding the cache mutex across a Salsa query.
    fn capture_surfaces_for_edit(
        &self,
        views: &[FileId],
    ) -> Option<Vec<(FileId, vlie_service::diagnostics::CrossFileSurface)>> {
        let (cached, missing): (Vec<_>, Vec<_>) = {
            let cache = self.workspace.diagnostics.lock();
            if cache.is_empty() {
                return None;
            }
            let mut cached = Vec::with_capacity(views.len());
            let mut missing = Vec::new();
            for &id in views {
                if let Some(surface) = cache.surface_of(id) {
                    cached.push((id, surface.clone()));
                } else {
                    missing.push(id);
                }
            }
            (cached, missing)
        };
        let mut surfaces = cached;
        for id in missing {
            if let Some(sf) = self.workspace.db.lookup_file(id) {
                surfaces.push((
                    id,
                    vlie_service::diagnostics::file_cross_file_surface(&self.workspace.db, sf),
                ));
            }
        }
        Some(surfaces)
    }

    /// Compare each view's post-edit cross-file surface against `before` and
    /// invalidate either the edited views (plus related/`J06010` dependents)
    /// or the entire diagnostic cache.
    fn finish_diagnostic_cache_edit(
        &self,
        views: &[FileId],
        before: Option<&[(FileId, vlie_service::diagnostics::CrossFileSurface)]>,
    ) {
        let Some(before) = before else {
            // The cache was empty when the edit began; clear any report a
            // concurrent workspace pull worker may have inserted before
            // `before_db_mutation(Update::DocumentEdit)` bumped the generation.
            self.workspace.diagnostics.lock().clear();
            return;
        };
        let surface_changed = before.len() != views.len()
            || before.iter().any(|(id, prior)| {
                self.workspace
                    .db
                    .lookup_file(*id)
                    .map(|sf| {
                        vlie_service::diagnostics::file_cross_file_surface(&self.workspace.db, sf)
                    })
                    .as_ref()
                    != Some(prior)
            });
        self.workspace
            .diagnostics
            .lock()
            .invalidate_after_batch(views, surface_changed);
    }

    /// [`Self::set_text`] with the text on disk and the byte sequences its
    /// encoding couldn't map, which an editor's text never has (REQ-8271).
    /// An unchanged view requires no write and passes no guard (REQ-8796).
    fn set_disk_text(
        &mut self,
        file: FileId,
        text: &Arc<str>,
        undecodable: Option<&Arc<vlie_common::Undecodable>>,
        durability: Durability,
    ) {
        let changes: Vec<VfsChange> = self
            .workspace
            .vfs
            .ids_of(file)
            .into_iter()
            .filter(|&id| self.workspace.db.lookup_file(id).is_some())
            .map(|id| {
                VfsChange::modify(id, text.clone(), durability)
                    .decoded_from_disk(undecodable.cloned())
            })
            .filter(|change| change.writes(&self.workspace.db))
            .collect();
        if changes.is_empty() {
            return;
        }
        self.before_db_mutation(Update::Document);
        apply_vfs_changes(&mut self.workspace.db, &changes);
    }

    pub(crate) fn overlay_text(&mut self, file: FileId) -> Option<Arc<str>> {
        self.workspace
            .vfs
            .has_overlay(file)
            .then(|| self.workspace.vfs.content(file))
    }

    /// The open document's file at the URI's path, if the client has it open.
    pub(crate) fn open_file(&self, uri: &gen_lsp_types::Uri) -> Option<FileId> {
        let path = uri::to_path(uri)?;
        self.open.get(&path).map(|doc| doc.file)
    }

    pub(crate) fn did_open(&mut self, params: DidOpenTextDocumentParams) {
        let document = params.text_document;
        let Some(path) = uri::to_path(&document.uri) else {
            return;
        };
        // An extracted library copy is read-only library text; as workspace
        // source its classes would clash with the classpath's.
        if extracted_document_path(&self.library_root, &path).is_some() {
            return;
        }
        let language = language_of(&path);
        let file = self
            .workspace
            .vfs
            .intern_file(&path, file_language(language));
        let already_open = self.workspace.vfs.has_overlay(file);
        let canonical = self.workspace.vfs.file_path(file).to_path_buf();
        let owned: Arc<str> = Arc::from(document.text);
        self.workspace.overlays.set(
            self.connection_id,
            canonical.clone(),
            owned.clone(),
            crate::session::overlays::Document {
                uri: document.uri.clone(),
                version: document.version,
                encoding: self.encoding,
            },
        );
        let content = self
            .workspace
            .overlays
            .selected(&canonical, self.workspace.vfs.content_hash(file))
            .unwrap_or(owned);
        self.workspace.vfs.set_overlay(file, content.clone());
        let hash = vlie_common::ContentHash::of(&content);
        let ids = self.workspace.vfs.ids_of(file);
        let mutated = if self.missing_from_db_or_workspace(&ids) {
            self.before_db_mutation(Update::Document);
            let change = vlie_vfs::ValidatedChange {
                file,
                new_content: content,
                new_hash: hash,
                kind: vlie_vfs::ChangeKind::Created,
                language: file_language(language),
                path: vlie_common::logical_path(self.workspace.vfs.file_path(file)),
                durability: vlie_vfs::FileDurability::Low,
                undecodable: None,
            };
            let summary = vlie_workspace::apply_validated_changes(
                &mut self.workspace.db,
                &mut self.workspace.vfs,
                &self.workspace.layout,
                vec![change],
            );
            for file in summary.added {
                self.workspace.usages.track(&self.workspace.vfs, file);
            }
            true
        } else {
            let changed = ids
                .into_iter()
                .filter_map(|id| self.workspace.db.lookup_file(id))
                .any(|sf| {
                    // A lazy file has no eager `raw_undecodable` record even if
                    // its disk bytes contained undecodable sequences; treat the
                    // lazy-to-loaded transition as mutated without reading disk.
                    sf.text(&self.workspace.db).is_lazy()
                        || sf.content_hash(&self.workspace.db) != hash
                        || sf.raw_undecodable(&self.workspace.db).is_some()
                });
            self.set_text(file, &content, Durability::LOW);
            changed
        };
        let newly_opened = self
            .open
            .insert(
                path,
                OpenDocument {
                    file,
                    version: document.version,
                },
            )
            .is_none();
        self.open_files_parsed();
        // Opening a document computes its diagnostics immediately (REQ-8797).
        delivery::document_opened(self, file, mutated);
        // The newly opened file is eligible for semantic usage collection.
        if (newly_opened && !already_open) || mutated {
            crate::usages::collect(self);
        }
    }

    /// Apply each change in order, each in the coordinates the ones before
    /// it left (REQ-8798). Ranged changes reach the parser as one edit
    /// (REQ-8019), which reparses only the body it falls in (REQ-9883). A
    /// batch with a whole-document change, or one that leaves the text as it
    /// was, replaces the text.
    pub(crate) fn did_change(&mut self, params: DidChangeTextDocumentParams) -> bool {
        let Some(path) = uri::to_path(&params.text_document.text_document_identifier.uri) else {
            return true;
        };
        let Some(document) = self.open.get_mut(&path) else {
            return true;
        };
        if params.text_document.version <= document.version {
            crate::window::log_error(
                &self.client,
                format!(
                    "ignored a document change for {} with version {} (current version {}); \
                     close and reopen the document to resynchronize",
                    path.display(),
                    params.text_document.version,
                    document.version
                ),
            );
            return true;
        }
        let Some(source) = self.workspace.db.lookup_file(document.file) else {
            return false;
        };
        let file = document.file;

        let effective = source.content(&self.workspace.db).clone();
        let canonical = self.workspace.vfs.file_path(file).to_path_buf();
        let original = self
            .workspace
            .overlays
            .owned(self.connection_id, &canonical)
            .unwrap_or_else(|| effective.clone());
        let Some(update) = coalesce_changes(self.encoding, &original, params.content_changes)
        else {
            crate::window::log_error(
                &self.client,
                format!(
                    "ignored a document change for {} with reversed range; \
                     close and reopen the document to resynchronize",
                    path.display()
                ),
            );
            return false;
        };
        document.version = params.text_document.version;
        let text: Arc<str> = match &update {
            ContentUpdate::Edit { range, inserted } => {
                let mut text = original.to_string();
                text.replace_range(range.start as usize..range.end as usize, inserted);
                Arc::from(text)
            }
            ContentUpdate::Replace(text) => Arc::from(text.as_str()),
        };
        self.workspace.overlays.set(
            self.connection_id,
            canonical.clone(),
            text.clone(),
            crate::session::overlays::Document {
                uri: params.text_document.text_document_identifier.uri,
                version: params.text_document.version,
                encoding: self.encoding,
            },
        );
        let selected = self
            .workspace
            .overlays
            .selected(&canonical, self.workspace.vfs.content_hash(file))
            .unwrap_or(text.clone());
        let views = self.workspace.vfs.ids_of(file);
        let before = self.capture_surfaces_for_edit(&views);
        match update {
            ContentUpdate::Edit { range, inserted }
                if original == effective && selected == text =>
            {
                self.edit_one_body(file, source, range, &inserted, &views, before.as_deref());
            }
            _ => {
                self.workspace.vfs.set_overlay(file, selected.clone());
                if self.set_edited_text(file, &selected, Durability::LOW) {
                    self.finish_diagnostic_cache_edit(&views, before.as_deref());
                }
                delivery::document_changed(self, file);
            }
        }
        true
    }

    /// Replace the range of an open document, reparsing only its edited body (REQ-9883).
    fn edit_one_body(
        &mut self,
        file: FileId,
        source: SourceFile,
        range: std::ops::Range<u32>,
        inserted: &str,
        views: &[FileId],
        before: Option<&[(FileId, vlie_service::diagnostics::CrossFileSurface)]>,
    ) {
        let edit = vlie_parser::TextEdit::new(
            rowan::TextRange::new(range.start.into(), range.end.into()),
            inserted,
        );
        self.before_db_mutation(Update::DocumentEdit);
        vlie_parser::queries::edit_open_document(&mut self.workspace.db, source, &edit);
        let updated = source.content(&self.workspace.db).clone();
        self.workspace.vfs.set_overlay(file, updated.clone());
        // The views reparse the whole text; only the file reparses one body.
        let view_changes: Vec<VfsChange> = views
            .iter()
            .copied()
            .skip(1)
            .filter(|&id| self.workspace.db.lookup_file(id).is_some())
            .map(|id| VfsChange::modify(id, updated.clone(), Durability::LOW))
            .collect();
        apply_vfs_changes(&mut self.workspace.db, &view_changes);
        self.finish_diagnostic_cache_edit(views, before);
        delivery::document_changed(self, file);
    }

    /// A closed document reverts to its text on disk (REQ-8799), or leaves
    /// the workspace when it no longer exists on disk.
    pub(crate) fn did_close(&mut self, params: DidCloseTextDocumentParams) {
        // A library document, extracted copies included, keeps semantic
        // tokens too, though it is never in `open`.
        self.semantic.forget(&params.text_document.uri);
        self.completions.did_close(&params.text_document.uri);
        if let Some(library) = uri::library_path(&params.text_document.uri) {
            self.library.forget(&library);
            return;
        }
        let Some(path) = uri::to_path(&params.text_document.uri) else {
            return;
        };
        let Some(document) = self.open.remove(&path) else {
            return;
        };
        let disk_path = self.workspace.vfs.file_path(document.file).to_path_buf();
        self.workspace
            .overlays
            .remove(self.connection_id, &disk_path);
        if let Some(text) = self
            .workspace
            .overlays
            .selected(&disk_path, self.workspace.vfs.content_hash(document.file))
        {
            let changed = self.workspace.vfs.content(document.file) != text;
            self.workspace.vfs.set_overlay(document.file, text.clone());
            self.set_text(document.file, &text, Durability::LOW);
            delivery::document_closed(self, document.file, params.text_document.uri);
            if changed {
                delivery::files_changed(self);
                crate::usages::collect(self);
            }
            return;
        }
        self.synced_from_disk(&disk_path);
        match self.workspace.vfs.remove_overlay(document.file) {
            Ok(vlie_vfs::OverlayRemoval::Deleted) => {
                let change = vlie_vfs::ValidatedChange {
                    file: document.file,
                    new_content: Arc::from(""),
                    new_hash: vlie_common::ContentHash::UNKNOWN,
                    kind: vlie_vfs::ChangeKind::Deleted,
                    language: self.workspace.vfs.language(document.file),
                    path: vlie_common::logical_path(self.workspace.vfs.file_path(document.file)),
                    durability: vlie_vfs::FileDurability::Medium,
                    undecodable: None,
                };
                let pending = vlie_workspace::PendingChanges::prepare(
                    &self.workspace.db,
                    &self.workspace.vfs,
                    vec![change],
                );
                if pending.writes(&self.workspace.db) {
                    self.internal_change();
                    self.before_db_mutation(Update::Document);
                    let summary = pending.apply(
                        &mut self.workspace.db,
                        &self.workspace.vfs,
                        &self.workspace.layout,
                    );
                    self.workspace
                        .usages
                        .retire(&self.workspace.db, &self.workspace.vfs, &summary);
                    delivery::files_changed(self);
                }
            }
            // A file over the size limit has no text the VFS holds, so every
            // view gets the empty text, as the scan gives such a file, and the
            // file stays in the workspace until it shrinks.
            Ok(vlie_vfs::OverlayRemoval::Reloaded(_) | vlie_vfs::OverlayRemoval::TooLarge) => {
                let on_disk = self.workspace.vfs.content(document.file);
                let undecodable = self.workspace.vfs.undecodable(document.file);
                let disk_hash = vlie_common::ContentHash::of(&on_disk);
                let views: Vec<FileId> = self
                    .workspace
                    .vfs
                    .ids_of(document.file)
                    .into_iter()
                    .filter(|&id| self.workspace.db.lookup_file(id).is_some())
                    .collect();
                let changed = views
                    .iter()
                    .filter_map(|&id| self.workspace.db.lookup_file(id))
                    .any(|sf| {
                        sf.content_hash(&self.workspace.db) != disk_hash
                            || sf.raw_undecodable(&self.workspace.db) != undecodable
                    });
                // The text on disk is a saved file's, held at MEDIUM
                // (REQ-1033), so the text an edit left at LOW is written
                // again even when it matches. The write is no document edit
                // whose debounce publishes again, so it counts as internal and
                // a publish it cancels, such as one a `didOpen` started, runs
                // again (REQ-8797).
                let raised = views
                    .iter()
                    .any(|&id| self.workspace.db.file_durability(id) < Some(Durability::MEDIUM));
                if changed || raised {
                    self.internal_change();
                }
                self.set_disk_text(
                    document.file,
                    &on_disk,
                    undecodable.as_ref(),
                    Durability::MEDIUM,
                );
                if changed {
                    delivery::files_changed(self);
                }
            }
            Ok(vlie_vfs::OverlayRemoval::NotOpen) => {}
            Err(error) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %error,
                    "failed to reload closed document from disk; keeping current database state"
                );
            }
        }
        crate::disk_sync::closed(self, document.file);
        // A sweep cancels every snapshot as a write does, and a publish a
        // `didOpen` started has no debounce to start it again, so while a job
        // or a request holds a snapshot the idle ticker sweeps instead, once
        // nothing runs (REQ-8797, REQ-9897).
        if self.workspace.db.outstanding_snapshots() == 0 {
            self.before_db_mutation(Update::Sweep);
            self.workspace.db.gc_sweep();
        }
        delivery::document_closed(self, document.file, params.text_document.uri);
        crate::usages::collect(self);
    }
}

/// The bytes a batch of ranged changes replaced: `start..old_end` of the
/// text before the batch became `start..new_end` of the text after it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct ChangedSpan {
    start: usize,
    old_end: usize,
    new_end: usize,
}

impl ChangedSpan {
    /// The span after `replaced`, a range of the text this span leads to,
    /// takes `inserted` bytes.
    fn then(span: Option<Self>, replaced: std::ops::Range<usize>, inserted: usize) -> Self {
        let Some(span) = span else {
            return ChangedSpan {
                start: replaced.start,
                old_end: replaced.end,
                new_end: replaced.start + inserted,
            };
        };
        // Text past `new_end` is the original's, moved, so reaching into it
        // widens the original range by as many bytes.
        let end = span.new_end.max(replaced.end);
        ChangedSpan {
            start: span.start.min(replaced.start),
            old_end: span.old_end + (end - span.new_end),
            new_end: end - replaced.len() + inserted,
        }
    }
}

/// How the changes of one notification reach the database.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ContentUpdate {
    /// One edit of the original text, with no unchanged character at either
    /// end of the range it replaces.
    Edit {
        range: std::ops::Range<u32>,
        inserted: String,
    },
    /// The whole text: for a batch with a whole-document change, one that
    /// leaves the text as it was, and an empty one.
    Replace(String),
}

/// Apply `changes` to `original` in order, each one's positions read in
/// `encoding` against the text the earlier ones left (REQ-8798), and reduce
/// them to one update (REQ-8019).
fn coalesce_changes(
    encoding: Encoding,
    original: &str,
    mut changes: Vec<TextDocumentContentChangeEvent>,
) -> Option<ContentUpdate> {
    let byte_range = |text: &str, range: gen_lsp_types::Range| {
        if (range.start.line, range.start.character) > (range.end.line, range.end.character) {
            return None;
        }
        let lines = LineIndex::new(text);
        let range = PositionCodec::new(encoding, text, &lines).text_range(range);
        Some(range.start as usize..range.end as usize)
    };
    // A keystroke is one ranged change, which needs no copy of the text.
    if let [TextDocumentContentChangeEvent::TextDocumentContentChangePartial(change)] =
        changes.as_mut_slice()
    {
        let range = byte_range(original, change.range)?;
        let inserted = std::mem::take(&mut change.text);
        return Some(
            trimmed_edit(original, range, inserted)
                .unwrap_or_else(|| ContentUpdate::Replace(original.to_owned())),
        );
    }
    let mut text = original.to_owned();
    let mut span = None;
    let mut replaced_whole = false;
    for change in changes {
        match change {
            TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(whole) => {
                text = whole.text;
                replaced_whole = true;
            }
            TextDocumentContentChangeEvent::TextDocumentContentChangePartial(partial) => {
                let range = byte_range(&text, partial.range)?;
                text.replace_range(range.clone(), &partial.text);
                // A whole-document change leaves no edit of `original` to
                // track, and its text may be shorter than the span.
                if !replaced_whole {
                    span = Some(ChangedSpan::then(span, range, partial.text.len()));
                }
            }
        }
    }
    Some(
        span.filter(|_| !replaced_whole)
            .and_then(|span| {
                let inserted = text[span.start..span.new_end].to_owned();
                trimmed_edit(original, span.start..span.old_end, inserted)
            })
            .unwrap_or(ContentUpdate::Replace(text)),
    )
}

/// The edit that replaces `range` of `original` with `inserted`, without the
/// characters both share at its start and end, or `None` when nothing is left.
/// An unchanged character outside a body would otherwise keep the edit from
/// reparsing that body alone.
fn trimmed_edit(
    original: &str,
    range: std::ops::Range<usize>,
    mut inserted: String,
) -> Option<ContentUpdate> {
    let replaced = &original[range.clone()];
    let shared = |pair: &(char, char)| pair.0 == pair.1;
    let prefix: usize = replaced
        .chars()
        .zip(inserted.chars())
        .take_while(shared)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let suffix: usize = replaced[prefix..]
        .chars()
        .rev()
        .zip(inserted[prefix..].chars().rev())
        .take_while(shared)
        .map(|(c, _)| c.len_utf8())
        .sum();
    inserted.truncate(inserted.len() - suffix);
    inserted.drain(..prefix);
    let range = (range.start + prefix) as u32..(range.end - suffix) as u32;
    (!range.is_empty() || !inserted.is_empty()).then_some(ContentUpdate::Edit { range, inserted })
}

pub(crate) fn language_of(path: &Path) -> Language {
    match path.extension().and_then(|e| e.to_str()) {
        Some("java") => Language::Java,
        Some("kt") => Language::Kotlin,
        Some("kts") => Language::KotlinScript,
        _ => Language::Unknown,
    }
}

pub(crate) fn file_language(language: Language) -> FileLanguage {
    match language {
        Language::Java => FileLanguage::Java,
        Language::Kotlin => FileLanguage::Kotlin,
        Language::KotlinScript => FileLanguage::KotlinScript,
        _ => FileLanguage::Unknown,
    }
}

#[cfg(test)]
mod tests;
