// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Input selection for finite workspace reads without mutating editor state.

use salsa::{Durability, Setter};
use std::path::PathBuf;
use std::sync::Arc;
use vlie_core::ContentHash;
use vlie_lsp_protocol::text_source::TextSource;
use vlie_salsa::{Db, VfsChange, VlieDatabase, apply_vfs_changes};
use vlie_vfs::{DiskRead, Vfs, is_confirmed_absent};

use crate::overlays::Overlays;

/// Port reading the saved filesystem representation of a workspace path.
pub trait SavedFileReader: Send + Sync {
    /// Reads `path` using `reader`'s size limit, exclusions, and encodings.
    ///
    /// # Errors
    /// Propagates filesystem I/O failures from reading `path`.
    fn read_saved(
        &self,
        reader: &vlie_vfs::DiskReader,
        path: &std::path::Path,
    ) -> std::io::Result<DiskRead>;
}

/// Production [`SavedFileReader`] adapter delegating directly to [`vlie_vfs::DiskReader`].
#[derive(Copy, Clone, Debug, Default)]
pub struct DiskSavedFileReader;

impl SavedFileReader for DiskSavedFileReader {
    fn read_saved(
        &self,
        reader: &vlie_vfs::DiskReader,
        path: &std::path::Path,
    ) -> std::io::Result<DiskRead> {
        reader.read(path)
    }
}

/// Disk input that could not be read for the selected revision.
pub struct SelectionError {
    /// The open file whose saved text was asked for.
    pub path: PathBuf,
    /// Why its saved text could not be read.
    pub error: std::io::Error,
}

/// Prepare the selected text and severity values in the read revision.
///
/// # Errors
/// A disk selection fails when an overlay's saved text cannot be read.
pub fn select(
    owner: &VlieDatabase,
    workspace_vfs: &Vfs,
    overlays: &Overlays,
    source: TextSource,
    min_severity: Option<vlie_diagnostics::Severity>,
    force_private: bool,
) -> Result<SelectedWorkspace, SelectionError> {
    select_with(
        owner,
        workspace_vfs,
        overlays,
        source,
        min_severity,
        force_private,
        &DiskSavedFileReader,
    )
}

/// Prepare the selected text and severity values using `saved_reader` to load
/// saved disk contents.
///
/// # Errors
/// A disk selection fails when an overlay's saved text cannot be read.
pub fn select_with(
    owner: &VlieDatabase,
    workspace_vfs: &Vfs,
    overlays: &Overlays,
    source: TextSource,
    min_severity: Option<vlie_diagnostics::Severity>,
    force_private: bool,
    saved_reader: &dyn SavedFileReader,
) -> Result<SelectedWorkspace, SelectionError> {
    let mut vfs = workspace_vfs.clone();
    let mut unsaved = Vec::new();
    let mut changes = Vec::new();
    let mut missing = rustc_hash::FxHashSet::default();
    let disk_reader = workspace_vfs.disk_reader();
    for file in workspace_vfs.overlay_files() {
        let path = workspace_vfs.file_path(file).to_path_buf();
        let Some(input) = owner.lookup_file(file) else {
            continue;
        };
        let saved = saved_reader.read_saved(&disk_reader, &path);
        // No editor text equals a saved text that is absent, over the size
        // limit or not decodable in full, so such a text has no hash.
        let (content, undecodable, disk_hash, exists) = match saved {
            Ok(DiskRead::Loaded {
                content,
                hash,
                undecodable,
                ..
            }) => {
                let hash = if undecodable.is_none() {
                    hash
                } else {
                    ContentHash::UNKNOWN
                };
                (content, undecodable, hash, true)
            }
            Ok(DiskRead::TooLarge) => (Arc::from(""), None, ContentHash::UNKNOWN, true),
            Err(error) if is_confirmed_absent(error.kind()) => {
                (Arc::from(""), None, ContentHash::UNKNOWN, false)
            }
            Err(error) => {
                if source == TextSource::Disk {
                    return Err(SelectionError { path, error });
                }
                unsaved.push(path);
                continue;
            }
        };
        let selected = overlays
            .selected(&path, disk_hash)
            .unwrap_or_else(|| input.content(owner).clone());
        let reselected = input.content(owner) != &selected;
        if reselected {
            vfs.set_overlay(file, selected.clone());
        }
        let differs_from_disk = disk_hash != ContentHash::of(&selected);
        if differs_from_disk {
            unsaved.push(path);
        }
        for id in workspace_vfs.ids_of(file) {
            if owner.lookup_file(id).is_none() {
                continue;
            }
            if source == TextSource::Disk && (differs_from_disk || reselected) {
                changes.push(
                    VfsChange::modify(id, content.clone(), Durability::LOW)
                        .decoded_from_disk(undecodable.clone()),
                );
                if !exists {
                    missing.insert(id);
                }
            } else if reselected {
                changes.push(VfsChange::modify(id, selected.clone(), Durability::LOW));
            }
        }
    }
    let private = force_private
        || source == TextSource::Disk
        || min_severity.is_some()
        || !changes.is_empty();
    let db = if private {
        // Recreate input handles in independent storage before writing any
        // selection. Text and large immutable values are Arc-shared, but
        // the new input table and cold query cache belong to this call.
        let mut db = owner.rebuild_into(VlieDatabase::new());
        apply_vfs_changes(&mut db, &changes);
        if let Some(floor) = min_severity {
            let configs: Vec<_> = db
                .diagnostics_configs()
                .iter()
                .filter_map(|(_, config)| {
                    (config.min_severity(&db) != Some(floor)).then_some(*config)
                })
                .collect();
            for config in configs {
                config.set_min_severity(&mut db).to(Some(floor));
            }
        }
        if let Some(workspace) = db.workspace()
            && !missing.is_empty()
        {
            let files = workspace
                .files(&db)
                .iter()
                .copied()
                .filter(|id| !missing.contains(id))
                .collect();
            workspace.set_files(&mut db).to(files);
        }
        db
    } else {
        owner.clone()
    };
    Ok(SelectedWorkspace {
        db,
        vfs,
        unsaved,
        private,
    })
}

/// The owned file table and input revision prepared for one finite read.
pub struct SelectedWorkspace {
    /// The inputs of the selected revision.
    pub db: VlieDatabase,
    /// The file table, whose overlays hold the editors' chosen text.
    pub vfs: Vfs,
    /// Open files whose chosen editor text differs from the saved text, or
    /// whose saved text could not be read.
    pub unsaved: Vec<PathBuf>,
    /// Whether `db` has storage of its own, so a write to the workspace
    /// waits for no reader of it.
    pub private: bool,
}
