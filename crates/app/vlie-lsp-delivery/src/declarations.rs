// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Saved declaration baselines and the files whose diagnostics read them.

use crate::Delivery;
use rustc_hash::{FxHashMap, FxHashSet};
use std::path::PathBuf;
use vlie_core::FileId;
use vlie_lsp_protocol::uri_mapper::OpenDocument;
use vlie_salsa::VlieDatabase;
use vlie_vfs::Vfs;

impl Delivery {
    /// Keep the declaration baseline of a newly opened push document.
    pub fn remember_opened(&mut self, db: &VlieDatabase, file: FileId) {
        self.last_active = Some(file);
        if self.mode == crate::Mode::Push
            && let Some(hash) = declaration_hash(db, file)
        {
            self.saved_declarations.insert(file, hash);
        }
    }
}

/// The other open documents a save of `file` republishes, as a save
/// decides, recording `file`'s declaration hash as the one they are
/// published against: none when the hash is the one recorded last.
pub fn republished_on_save(
    delivery: &mut Delivery,
    db: &VlieDatabase,
    vfs: &Vfs,
    open: &FxHashMap<PathBuf, OpenDocument>,
    file: FileId,
) -> FxHashSet<FileId> {
    let Some(hash) = declaration_hash(db, file) else {
        return FxHashSet::default();
    };
    if delivery.saved_declarations.insert(file, hash) == Some(hash) {
        return FxHashSet::default();
    }
    let mut republished = dependents(db, vfs, open, file);
    republished.remove(&file);
    republished
}

/// The declaration hash of the open document `file`, or `None` when the
/// database doesn't hold it.
pub(crate) fn declaration_hash(
    db: &VlieDatabase,
    file: FileId,
) -> Option<vlie_ide_invalidation::DeclarationHash> {
    let source = db.lookup_file(file)?;
    Some(vlie_ide_invalidation::file_declaration_hash(db, source))
}

/// The open documents whose diagnostics can read `file`'s declarations: a
/// document any of whose compilation views is one of `file`'s views'
/// compilations, or depends on one. A view of no compilation reads as its
/// module's `main`, or the whole workspace where the module has none, and
/// every document can read a `file` of no compilation.
fn dependents(
    db: &VlieDatabase,
    vfs: &Vfs,
    open: &FxHashMap<PathBuf, OpenDocument>,
    file: FileId,
) -> FxHashSet<FileId> {
    let saved = vfs.ids_of(file);
    open.values()
        .map(|doc| doc.file)
        .filter(|&other| {
            vfs.ids_of(other).iter().any(|&from| {
                saved
                    .iter()
                    .any(|&declaring| vlie_declaration_index::compilation_sees(db, from, declaring))
            })
        })
        .collect()
}
