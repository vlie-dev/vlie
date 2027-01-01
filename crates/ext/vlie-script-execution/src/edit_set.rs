// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A run's staged primitives, final transaction and intermediate source projection.

use std::sync::Arc;
use vlie_core::FileId;
use vlie_ide_edit::transaction::RefactoringTransaction;
use vlie_salsa::VlieDatabase;
use crate::run::{Run, refuse};

/// One primitive's complete answer and the name used in overlap errors.
#[derive(Clone, Debug)]
pub struct Primitive {
    /// Primitive name used in overlap errors.
    pub name: String,
    /// Transaction produced by this primitive.
    pub transaction: RefactoringTransaction,
}

/// Staged operations belong to the run, including through repeated reads of
/// `ctx.edits`. Returning any other value discards them all.
#[derive(Debug, Default)]
pub(crate) struct EditSet {
    pub(crate) primitives: Vec<Primitive>,
    pub(crate) next_pass: bool,
    pub(crate) format: rustc_hash::FxHashSet<FileId>,
    pub(crate) organize: rustc_hash::FxHashSet<FileId>,
    /// Incremented after every `tx` staging call in `dry_run` / `commit` mode so
    /// stale handles are rejected and subsequent reads project staged edits.
    pub(crate) staged_version: u64,
    /// Incremented whenever any edit (`tx` or `ctx.edits`) or postprocessing
    /// selection changes, so cached staged snapshots are never served stale.
    pub(crate) content_revision: u64,
}

/// Merge the returned set and validate it before exposing any of it.
pub fn finish(run: &Run) -> starlark::Result<(RefactoringTransaction, bool)> {
    let (primitives, format, organize, next_pass) = {
        // The staged edits stay: rendering and completing the result still
        // read the staged state.
        let edits = run.edits.lock();
        (
            edits.primitives.clone(),
            edits.format.clone(),
            edits.organize.clone(),
            edits.next_pass,
        )
    };
    let tx = run
        .read_base(|db| {
            crate::merge::merge(
                run,
                db,
                primitives,
                &format,
                &organize,
                crate::merge::MergeMode::Final,
            )
        })?
        .map_err(refuse)?;
    Ok((tx, next_pass))
}

/// Project the currently staged edits onto a list of [`crate::snapshot::StagedChange`]s
/// against the base snapshot without consuming them.
pub(crate) fn preview_changes(
    run: &Run,
    db: &VlieDatabase,
) -> starlark::Result<Projection> {
    let (primitives, format, organize) = {
        let edits = run.edits.lock();
        (
            edits.primitives.clone(),
            edits.format.clone(),
            edits.organize.clone(),
        )
    };
    let tx = crate::merge::merge(
        run,
        db,
        primitives,
        &format,
        &organize,
        crate::merge::MergeMode::Preview,
    )
    .map_err(refuse)?;
    transaction_changes(db, &tx)
}

/// Effective source changes and the files whose proposed edit leaves text
/// unchanged. The latter still belong to an explicit staged check.
pub(crate) struct Projection {
    pub(crate) changes: Vec<crate::snapshot::StagedChange>,
    pub(crate) unchanged: Vec<FileId>,
}

/// Project a validated transaction onto its resulting source paths and texts.
pub(crate) fn transaction_changes(
    db: &VlieDatabase,
    tx: &RefactoringTransaction,
) -> starlark::Result<Projection> {
    let edits_by_file: rustc_hash::FxHashMap<FileId, &[vlie_ide_edit::transaction::TextEdit]> = tx
        .file_edits
        .iter()
        .map(|edit| (edit.file, edit.edits.as_slice()))
        .collect();
    let moves_by_file: rustc_hash::FxHashMap<FileId, &str> = tx
        .moves
        .iter()
        .map(|(file, name)| (*file, name.as_str()))
        .collect();
    let deletes_set: rustc_hash::FxHashSet<FileId> = tx.deletes.iter().copied().collect();
    let mut touched: rustc_hash::FxHashSet<FileId> = rustc_hash::FxHashSet::default();
    touched.extend(edits_by_file.keys().copied());
    touched.extend(moves_by_file.keys().copied());
    touched.extend(deletes_set.iter().copied());
    let mut touched: Vec<FileId> = touched.into_iter().collect();
    touched.sort_unstable();
    let mut changes = Vec::with_capacity(touched.len() + tx.creates.len());
    let mut unchanged = Vec::new();
    for file in touched {
        let source = db
            .lookup_file(file)
            .ok_or_else(|| refuse("the file is gone"))?;
        let path = vlie_core::path_from_logical(source.path(db).as_str());
        if deletes_set.contains(&file) {
            changes.push(crate::snapshot::StagedChange::Delete(path));
            continue;
        }
        let text: Arc<str> = edits_by_file.get(&file).map_or_else(
            || source.content(db).clone(),
            |edits| vlie_ide_edit::transaction::apply(source.content(db), edits).into(),
        );
        let new_path = moves_by_file
            .get(&file)
            .map_or_else(|| path.clone(), |name| path.with_file_name(name));
        if new_path == path && &text == source.content(db) {
            unchanged.push(vlie_salsa::declaring_file(db, file));
            continue;
        }
        changes.push(crate::snapshot::StagedChange::Edit {
            path,
            new_path,
            text,
        });
    }
    for (path, text) in &tx.creates {
        changes.push(crate::snapshot::StagedChange::Create {
            path: vlie_core::path_from_logical(path),
            text: Arc::from(text.as_str()),
        });
    }
    unchanged.sort_unstable();
    unchanged.dedup();
    Ok(Projection { changes, unchanged })
}

