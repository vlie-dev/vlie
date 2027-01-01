// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Temporary source revisions of isolated analysis drafts.

use std::path::PathBuf;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use salsa::{Durability, Setter};
use smol_str::SmolStr;
use vlie_core::ContentHash;
use vlie_salsa::{
    AnalysisDraft, Db, FileId, Persisted, ReparseBase, SharedContent, SourceFile, VfsChange,
    VlieDatabase, Workspace, apply_vfs_changes,
};
use vlie_vfs::{ChangeKind, FileDurability, FileLanguage, ValidatedChange, Vfs};

use super::Inputs;
use crate::{SourceLayout, apply_validated_changes};

/// The text and path of a file in a temporary source revision.
pub enum TemporarySource {
    /// Replace the text and optionally the path of a file and its views.
    Edit {
        /// The physical file.
        file: FileId,
        /// The resulting logical path.
        path: SmolStr,
        /// The resulting text.
        text: Arc<str>,
    },
    /// Remove a file and its views from the workspace.
    Delete(FileId),
    /// Add a file at a path the database does not hold.
    Create {
        /// The absolute logical path.
        path: SmolStr,
        /// The initial text.
        text: Arc<str>,
        /// The id an earlier revision gave the path. A handle made on that
        /// revision then resolves in this one. `None` allocates a new id.
        file: Option<FileId>,
    },
}

/// Why a temporary source revision cannot be installed.
#[derive(Debug, thiserror::Error)]
pub enum TemporarySourceError {
    /// No workspace membership input is available.
    #[error("the workspace is missing")]
    MissingWorkspace,
    /// A source the change requires is absent.
    #[error("missing source {0:?}")]
    MissingSource(FileId),
    /// A create target already refers to a source held by the database.
    #[error("the create target {} already exists", .0.display())]
    OccupiedTarget(PathBuf),
    /// A temporary create supplied an invalid or reserved [`FileId`].
    #[error("invalid or reserved file id {0}")]
    InvalidFileId(FileId),
}

/// Installs edits as overlays in a draft and calls `analyze` on it. The
/// callback receives the trial database, VFS, and created compilation view IDs.
/// The draft returns to its prior inputs on normal return or unwind.
///
/// # Errors
/// Refuses a missing workspace, missing source, occupied create path, or
/// invalid or reserved file ID.
///
/// # Panics
/// Propagates an unwind from the callback after restoring the draft.
pub fn with_temporary_sources<R>(
    draft: &mut AnalysisDraft,
    vfs: &Vfs,
    layout: &SourceLayout,
    changes: &[TemporarySource],
    analyze: impl FnOnce(&VlieDatabase, &Vfs, &[FileId]) -> R,
) -> Result<R, TemporarySourceError> {
    let trial = Trial::stage_sources(draft.database_mut(), vfs, layout, changes)?;
    let created = trial.created_ids();
    Ok(analyze(trial.db, &trial.vfs, &created))
}

/// Installs proposed sources in an isolated draft for its entire remaining
/// lifetime, returning its private VFS and created compilation view IDs.
///
/// # Errors
/// As [`with_temporary_sources`]. A failed placement restores the draft.
pub fn stage_temporary_sources(
    draft: &mut AnalysisDraft,
    vfs: &Vfs,
    layout: &SourceLayout,
    changes: &[TemporarySource],
) -> Result<(Vfs, Vec<FileId>), TemporarySourceError> {
    let mut trial = Trial::stage_sources(draft.database_mut(), vfs, layout, changes)?;
    let created = trial.created_ids();
    trial.restore_on_drop = false;
    Ok((std::mem::take(&mut trial.vfs), created))
}

struct Trial<'a> {
    db: &'a mut VlieDatabase,
    vfs: Vfs,
    workspace: Workspace,
    members: Arc<[FileId]>,
    inputs: Option<Inputs>,
    saved: Vec<SavedSource>,
    created: Vec<FileId>,
    pending_deletes: FxHashSet<FileId>,
    pending_out_of_root: Vec<(FileId, FileLanguage)>,
    restore_on_drop: bool,
}

impl<'a> Trial<'a> {
    fn stage_sources(
        db: &'a mut VlieDatabase,
        vfs: &Vfs,
        layout: &SourceLayout,
        changes: &[TemporarySource],
    ) -> Result<Self, TemporarySourceError> {
        let workspace = db
            .workspace()
            .ok_or(TemporarySourceError::MissingWorkspace)?;
        let members = workspace.files(db).clone();
        let inputs = changes
            .iter()
            .any(|change| matches!(change, TemporarySource::Create { .. }))
            .then(|| Inputs::read(db));
        let mut trial = Self {
            db,
            vfs: vfs.clone(),
            workspace,
            members,
            inputs,
            saved: Vec::new(),
            created: Vec::new(),
            pending_deletes: FxHashSet::default(),
            pending_out_of_root: Vec::new(),
            restore_on_drop: true,
        };
        for change in changes {
            trial.stage(layout, change)?;
        }
        trial.flush_membership();
        Ok(trial)
    }

    fn created_ids(&self) -> Vec<FileId> {
        self.created
            .iter()
            .flat_map(|&id| self.vfs.ids_of(id))
            .collect()
    }

    fn flush_membership(&mut self) {
        if self.pending_deletes.is_empty() && self.pending_out_of_root.is_empty() {
            return;
        }
        let db = &mut *self.db;
        let mut files: Vec<FileId> = self
            .workspace
            .files(db)
            .iter()
            .copied()
            .filter(|id| !self.pending_deletes.contains(id))
            .collect();
        self.pending_deletes.clear();
        if !self.pending_out_of_root.is_empty() {
            let mut placed = Inputs::read(db);
            for (file, language) in self.pending_out_of_root.drain(..) {
                placed.place_beside_neighbor(&self.vfs, &files, file, language);
                files.extend(self.vfs.ids_of(file));
            }
            write_existing(db, placed);
        }
        self.workspace.set_files(db).to(files.into());
    }

    fn stage(
        &mut self,
        layout: &SourceLayout,
        change: &TemporarySource,
    ) -> Result<(), TemporarySourceError> {
        let db = &mut *self.db;
        match change {
            TemporarySource::Edit { file, path, text } => {
                self.vfs.set_overlay(*file, text.clone());
                for id in self.vfs.ids_of(*file) {
                    // The file table can retain retired compilation views.
                    if id != *file && db.lookup_file(id).is_none() {
                        continue;
                    }
                    let saved = SavedSource::read(db, id)?;
                    let source = saved.source;
                    self.saved.push(saved);
                    apply_vfs_changes(
                        db,
                        &[VfsChange::modify(id, self.vfs.content(id), Durability::LOW)],
                    );
                    if source.path(db) != path {
                        source.set_path(db).to(path.clone());
                    }
                }
            }
            TemporarySource::Delete(file) => {
                let ids = self.vfs.ids_of(*file);
                for &id in &ids {
                    if id != *file && db.lookup_file(id).is_none() {
                        continue;
                    }
                    self.saved.push(SavedSource::read(db, id)?);
                    apply_vfs_changes(db, &[VfsChange::delete(id)]);
                }
                self.pending_deletes.extend(ids);
            }
            TemporarySource::Create { path, text, file } => {
                if let Some(preferred) = *file
                    && !preferred.is_valid()
                {
                    return Err(TemporarySourceError::InvalidFileId(preferred));
                }
                let path = vlie_core::path_from_logical(path.as_str());
                let language = FileLanguage::from_path(&path);
                let file = self.vfs.intern_file_with_id(&path, language, *file);
                if self
                    .vfs
                    .ids_of(file)
                    .iter()
                    .any(|&id| db.lookup_file(id).is_some())
                {
                    return Err(TemporarySourceError::OccupiedTarget(path));
                }
                self.created.push(file);
                self.vfs.set_overlay(file, text.clone());
                let change = ValidatedChange {
                    file,
                    new_content: text.clone(),
                    new_hash: ContentHash::of(text),
                    kind: ChangeKind::Created,
                    language,
                    path: vlie_core::logical_path(self.vfs.file_path(file)),
                    durability: FileDurability::Low,
                    undecodable: None,
                };
                let summary = apply_validated_changes(db, &mut self.vfs, layout, vec![change]);
                if summary.added.is_empty() {
                    // A proposed source outside the scanned roots must still
                    // be checked. Include it for this revision alone, placed
                    // as `add_text_file` places it.
                    self.pending_out_of_root.push((file, language));
                } else {
                    for id in summary.added {
                        self.pending_deletes.remove(&id);
                    }
                }
            }
        }
        Ok(())
    }
}

impl Drop for Trial<'_> {
    fn drop(&mut self) {
        if !self.restore_on_drop {
            return;
        }
        for &file in &self.created {
            for id in self.vfs.ids_of(file) {
                apply_vfs_changes(self.db, &[VfsChange::delete(id)]);
            }
        }
        for saved in self.saved.drain(..).rev() {
            saved.restore(self.db);
        }
        if self.workspace.files(self.db) != &self.members {
            self.workspace.set_files(self.db).to(self.members.clone());
        }
        if let Some(inputs) = self.inputs.take() {
            write_existing(self.db, inputs);
        }
    }
}

// SourceLayout only updates placement inputs that already exist. Restore
// those same inputs without installing any singleton the snapshot lacked.
fn write_existing(db: &mut VlieDatabase, inputs: Inputs) {
    if let Some(input) = db.language_versions()
        && input.overrides(db) != &inputs.overrides
    {
        input.set_overrides(db).to(inputs.overrides);
    }
    if let Some(input) = db.module_assignments()
        && input.by_file(db) != &inputs.modules
    {
        input.set_by_file(db).to(inputs.modules);
    }
    if let Some(input) = db.file_compilations()
        && input.by_file(db) != &inputs.compilations
    {
        input.set_by_file(db).to(inputs.compilations);
    }
    if let Some(input) = db.module_placements()
        && input.by_file(db) != &inputs.placements
    {
        input.set_by_file(db).to(inputs.placements);
    }
    if let Some(input) = db.classpath_completeness()
        && input.incomplete(db) != &inputs.incomplete
    {
        input.set_incomplete(db).to(inputs.incomplete);
    }
    if let Some(input) = db.default_build()
        && input.unbuilt(db) != &inputs.unbuilt
    {
        input.set_unbuilt(db).to(inputs.unbuilt);
    }
    if let Some(input) = db.source_paths()
        && input.files(db) != &inputs.on_source_path
    {
        input.set_files(db).to(inputs.on_source_path);
    }
}

struct SavedSource {
    source: SourceFile,
    file: FileId,
    durability: Durability,
    text: vlie_salsa::SourceText,
    hash: ContentHash,
    path: SmolStr,
    persisted: Option<Persisted>,
    reparse_base: Option<Arc<ReparseBase>>,
    shared: Option<SharedContent>,
    undecodable: Option<Arc<vlie_core::Undecodable>>,
}

impl SavedSource {
    fn read(db: &VlieDatabase, file: FileId) -> Result<Self, TemporarySourceError> {
        let source = db
            .lookup_file(file)
            .ok_or(TemporarySourceError::MissingSource(file))?;
        Ok(Self {
            source,
            file,
            durability: db.file_durability(file).unwrap_or(Durability::LOW),
            text: source.text(db).clone(),
            hash: source.content_hash(db),
            path: source.path(db).clone(),
            persisted: source.persisted(db),
            reparse_base: source.reparse_base(db),
            shared: source.shared(db),
            undecodable: source.raw_undecodable(db),
        })
    }

    fn restore(self, db: &mut VlieDatabase) {
        let Self {
            source,
            file,
            durability,
            text,
            hash,
            path,
            persisted,
            reparse_base,
            shared,
            undecodable,
        } = self;
        if db.lookup_file(file).is_none() {
            db.insert_file(file, source);
        }
        source.set_text(db).with_durability(durability).to(text);
        source
            .set_content_hash(db)
            .with_durability(durability)
            .to(hash);
        source.set_path(db).with_durability(durability).to(path);
        source
            .set_persisted(db)
            .with_durability(durability)
            .to(persisted);
        source
            .set_reparse_base(db)
            .with_durability(durability)
            .to(reparse_base);
        source.set_shared(db).with_durability(durability).to(shared);
        source
            .set_raw_undecodable(db)
            .with_durability(durability)
            .to(undecodable);
        db.set_file_durability(file, durability);
    }
}
