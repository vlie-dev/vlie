// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Asking a store which values it holds, and the handles files read them
//! through (ADR-0452, REQ-9895).

use std::sync::Arc;

use rustc_hash::FxHashMap;
use salsa::Setter;
use vlie_salsa::{Db, Persisted, SourceFile};
use vlie_store::{Keying, Table};

use super::{CheckoutStore, StoreEntry, StoredIndex};

/// Attach lazy memory-mapped store handles to each of `files` whose current
/// content has at least one entry among `indexes` in `store`, probing all
/// files in one LMDB read transaction without deserializing any payload.
/// Returns how many files had at least one matching entry.
///
/// This is [`probe`] then [`attach`]; a caller that must not wait on the
/// store where it holds the database probes elsewhere and attaches here.
pub fn load(
    db: &mut dyn Db,
    store: &Arc<CheckoutStore>,
    files: &[SourceFile],
    indexes: &[&dyn StoredIndex],
) -> usize {
    let probed = probe(db, store, files, indexes);
    attach(db, store, files, &probed)
}

/// Which of a set of indexes a store holds for each file it was asked
/// about, as the [`Table::bit`] mask of every table with an entry.
#[derive(Clone, Debug, Default)]
pub struct Presence(FxHashMap<StoreEntry, u16>);

impl Presence {
    /// Whether the probe found a usable handle different from the file's current one.
    pub fn needs_attach(&self, db: &dyn Db, file: SourceFile) -> bool {
        let entry = StoreEntry::of(db, file);
        self.0.get(&entry).is_some_and(|&mask| {
            !file.persisted(db).is_some_and(|handle| {
                handle.content_hash == entry.content_hash
                    && (handle.tables_mask & mask) == mask
                    && !handle.reader.is_corrupt()
            })
        })
    }
}

/// Which tables of `indexes` hold a value for each of `entries`, probed in
/// one read transaction per key layout, without decoding any value.
pub fn present_masks(
    store: &CheckoutStore,
    entries: &[StoreEntry],
    indexes: &[&dyn StoredIndex],
) -> Vec<u16> {
    let mut masks = vec![0u16; entries.len()];
    for keying in [Keying::Content, Keying::Path] {
        let tables: Vec<Table> = indexes
            .iter()
            .map(|index| index.table())
            .filter(|table| table.keying() == keying)
            .collect();
        let Some(&first) = tables.first() else {
            continue;
        };
        // Every table of one layout keys a file alike.
        let keys: Vec<Vec<u8>> = entries
            .iter()
            .map(|entry| store.key(entry, first))
            .collect();
        for (mask, found) in masks.iter_mut().zip(store.present_masks(&keys, &tables)) {
            *mask |= found;
        }
    }
    masks
}

/// Probe `store` for `entries`, touching no database, so a worker can probe
/// before the files' inputs exist. Entries of unknown content are skipped.
pub fn probe_paths(
    store: &CheckoutStore,
    entries: &[StoreEntry],
    indexes: &[&dyn StoredIndex],
) -> Presence {
    let entries: Vec<StoreEntry> = entries
        .iter()
        .filter(|entry| !entry.content_hash.is_unknown())
        .cloned()
        .collect();
    let masks = present_masks(store, &entries, indexes);
    Presence(
        entries
            .into_iter()
            .zip(masks)
            .filter(|(_, mask)| *mask != 0)
            .collect(),
    )
}

/// Probe `store` for the current content of each of `files`.
pub fn probe(
    db: &dyn Db,
    store: &CheckoutStore,
    files: &[SourceFile],
    indexes: &[&dyn StoredIndex],
) -> Presence {
    let entries: Vec<_> = files.iter().map(|&file| StoreEntry::of(db, file)).collect();
    probe_paths(store, &entries, indexes)
}

/// Attach to each of `files` the entries `presence` found for its path,
/// compilation and content hash *as they are now*, so a probe taken before
/// an edit attaches nothing to the edited file. Returns how many files
/// gained a handle.
pub fn attach(
    db: &mut dyn Db,
    store: &Arc<CheckoutStore>,
    files: &[SourceFile],
    presence: &Presence,
) -> usize {
    let reader = store.reader();
    let mut count = 0;
    for &file in files {
        vlie_runtime::cancellation::checkpoint();
        let entry = StoreEntry::of(db, file);
        let Some(&mask) = presence.0.get(&entry) else {
            continue;
        };
        let tables_mask = match file.persisted(db) {
            Some(existing)
                if existing.content_hash == entry.content_hash
                    && Arc::ptr_eq(&existing.reader, &reader) =>
            {
                existing.tables_mask | mask
            }
            _ => mask,
        };
        file.set_persisted(db).to(Some(Persisted {
            content_hash: entry.content_hash,
            tables_mask,
            reader: Arc::clone(&reader),
        }));
        count += 1;
    }
    count
}

/// Detach any persisted store reader handles from `files`, releasing their
/// [`vlie_store::ReaderLease`] handles when a workspace reloads or switches
/// stores.
pub fn detach(db: &mut dyn Db, files: &[SourceFile]) {
    for &file in files {
        if file.persisted(db).is_some() {
            file.set_persisted(db).to(None);
        }
    }
}
