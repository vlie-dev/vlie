// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bridge between `vlie-vfs`'s [`vlie_vfs::DiskTextSource`] and `vlie-salsa`'s
//! [`vlie_salsa::TextLoader`], keeping `vlie-vfs` and `vlie-salsa` independent
//! (`SPC-0140`, `SPC-0150`).

use std::sync::Arc;

use salsa::Durability;
use vlie_common::{ContentHash, FileId};
use vlie_salsa::{LazyText, VfsChange, VlieDatabase, apply_vfs_changes};
use vlie_vfs::{DiskSender, DiskTextSource, LazyTextError, Vfs};

use crate::bootstrap::map_language;

/// Adapts a [`vlie_vfs::DiskTextSource`] to [`vlie_salsa::TextLoader`].
#[derive(Debug)]
pub struct DiskTextLoader {
    source: DiskTextSource,
}

impl DiskTextLoader {
    /// Wrap a VFS [`DiskTextSource`] for use inside a lazy [`vlie_salsa::SourceFile`].
    pub fn new(source: DiskTextSource) -> Self {
        Self { source }
    }
}

impl vlie_salsa::TextLoader for DiskTextLoader {
    fn load(&self, expected_hash: ContentHash) -> vlie_salsa::TextLoad {
        match self.source.load_expected(expected_hash) {
            vlie_vfs::TextLoad::Loaded {
                content,
                undecodable,
            } => vlie_salsa::TextLoad::Loaded {
                content,
                undecodable,
            },
            vlie_vfs::TextLoad::HashMismatch { actual } => {
                vlie_salsa::TextLoad::HashMismatch { actual }
            }
            vlie_vfs::TextLoad::Deleted => vlie_salsa::TextLoad::Deleted,
            vlie_vfs::TextLoad::TooLarge => vlie_salsa::TextLoad::TooLarge,
            vlie_vfs::TextLoad::Unreadable => vlie_salsa::TextLoad::Unreadable,
        }
    }
}

/// Build a [`vlie_salsa::TextLoader`] backed by `vfs`'s [`vlie_vfs::DiskReader`]
/// and live change-pipeline [`DiskSender`] for registered `file`.
///
/// # Errors
///
/// Returns [`LazyTextError::MissingFile`] when `file` is not registered in
/// `vfs`, [`LazyTextError::UnknownHash`] when `expected_hash` is
/// [`ContentHash::UNKNOWN`], or [`LazyTextError::DisconnectedPipeline`] when
/// `changes` is already disconnected.
pub fn lazy_text_loader(
    vfs: &Vfs,
    file: FileId,
    expected_hash: ContentHash,
    changes: DiskSender,
) -> Result<Arc<dyn vlie_salsa::TextLoader>, LazyTextError> {
    let source = vfs.text_source(file, expected_hash, changes)?;
    Ok(Arc::new(DiskTextLoader::new(source)))
}

/// Register `file_id` (and any secondary compilation views of it in `vfs`) in
/// `db` behind a known `expected_hash` through [`apply_vfs_changes`] without
/// reading source text from disk.
///
/// If `file_id` has an active editor overlay in `vfs`, installs the overlay
/// text eagerly at `LOW` durability instead. Otherwise, all compilation views
/// of the physical file share one [`LazyText`] slot at `MEDIUM` durability so
/// the first view that loads the file satisfies every view with one disk read.
///
/// # Errors
///
/// Returns [`LazyTextError::MissingFile`] when `file_id` is not registered in
/// `vfs`, [`LazyTextError::UnknownHash`] when `expected_hash` is
/// [`ContentHash::UNKNOWN`], or [`LazyTextError::DisconnectedPipeline`] when
/// `changes` is already disconnected (checked even when an overlay is active so
/// callers cannot wire a broken change pipeline silently).
pub fn intern_lazy_into_db(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    file_id: FileId,
    expected_hash: ContentHash,
    changes: DiskSender,
) -> Result<(), LazyTextError> {
    let loader = lazy_text_loader(vfs, file_id, expected_hash, changes)?;
    let language = map_language(vfs.language(file_id));
    let path = vlie_common::logical_path(vfs.file_path(file_id));
    let ids = vfs.ids_of(file_id);
    if vfs.has_overlay(file_id) {
        let content = vfs.content(file_id);
        let batch: Vec<VfsChange> = ids
            .into_iter()
            .map(|id| {
                VfsChange::create(id, content.clone(), language, path.clone(), Durability::LOW)
            })
            .collect();
        apply_vfs_changes(db, &batch);
        return Ok(());
    }
    let lazy = LazyText::try_new(expected_hash, loader).map_err(|_| LazyTextError::UnknownHash)?;
    let batch: Vec<VfsChange> = ids
        .into_iter()
        .map(|id| {
            VfsChange::create_lazy(id, lazy.clone(), language, path.clone(), Durability::MEDIUM)
        })
        .collect();
    apply_vfs_changes(db, &batch);
    Ok(())
}
