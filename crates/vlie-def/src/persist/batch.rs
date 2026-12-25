// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Writing the values a store lacks, in batches of one transaction each
//! (REQ-9909).

use rustc_hash::FxHashSet;
use vlie_salsa::{Db, SourceFile};
use vlie_store::{FileReference, StoreError, Table};

use super::{CheckoutStore, StoreEntry, StoredIndex, present_masks};

/// One value [`Batch::write`] writes: its index, the file it is of, its key
/// and its encoded bytes.
pub struct Fresh<'i> {
    index: &'i dyn StoredIndex,
    source: SourceFile,
    file: FileReference,
    key: Vec<u8>,
    bytes: Vec<u8>,
}

impl Fresh<'_> {
    /// The file the value is of, whose handle no longer tells what the store
    /// holds once the value is written.
    pub fn file(&self) -> SourceFile {
        self.source
    }
}

/// The most files one write transaction covers, so what a write holds in
/// memory and the time it holds the store are bounded.
pub const BATCH_FILES: usize = 512;

/// The write of one batch of at most [`BATCH_FILES`] files, in steps, of
/// which only [`Batch::of`] and [`Batch::encode`] read the database.
///
/// The others wait on a disk or on another writer and reach no cancellation
/// point there, so a caller whose snapshot holds up an edit drops it around
/// them. Such a caller writes only while the files still hold what the batch
/// was made of, because the write records that they do. [`persist`] takes
/// every step on the database it is given.
pub struct Batch {
    files: Vec<(SourceFile, StoreEntry)>,
    /// The tables the store holds a value in, per file, once probed.
    masks: Vec<u16>,
}

impl Batch {
    /// The files of `files` with known content, as `db` has them now.
    pub fn of(db: &dyn Db, files: &[SourceFile]) -> Self {
        Self::new(
            files
                .iter()
                .map(|&file| (file, StoreEntry::of(db, file)))
                .collect(),
        )
    }

    /// `files`, as their entries name them, less those of unknown content.
    pub fn new(mut files: Vec<(SourceFile, StoreEntry)>) -> Self {
        files.retain(|(_, entry)| !entry.content_hash.is_unknown());
        let masks = vec![0; files.len()];
        Self { files, masks }
    }

    fn entries(&self) -> Vec<StoreEntry> {
        self.files.iter().map(|(_, entry)| entry.clone()).collect()
    }

    /// Ask `store` which values of `indexes` it holds already, and say
    /// whether [`Batch::encode`] may have one to write.
    pub fn probe(&mut self, store: &CheckoutStore, indexes: &[&dyn StoredIndex]) -> bool {
        self.masks = present_masks(store, &self.entries(), indexes);
        self.masks
            .iter()
            .any(|&mask| indexes.iter().any(|&index| wants(mask, index)))
    }

    /// Encode from `db` the values of `indexes` the probe of `store` didn't
    /// find, or found and `db` tells are outdated. Files with one text share
    /// a content entry, which one of them gives. A file whose content or
    /// compilation changed since the batch was made is left out.
    ///
    /// # Errors
    ///
    /// Returns `Err` when a value has no encoding.
    pub fn encode<'i>(
        &self,
        db: &dyn Db,
        store: &CheckoutStore,
        indexes: &[&'i dyn StoredIndex],
    ) -> Result<Vec<Fresh<'i>>, StoreError> {
        let own = store.checkout().id();
        let mut fresh = Vec::new();
        let mut keyed: FxHashSet<(Table, Vec<u8>)> = FxHashSet::default();
        for ((file, entry), &mask) in self.files.iter().zip(&self.masks) {
            if !indexes.iter().any(|&index| wants(mask, index))
                || StoreEntry::of(db, *file) != *entry
            {
                continue;
            }
            for &index in indexes.iter().filter(|&&index| wants(mask, index)) {
                let table = index.table();
                if mask & table.bit() != 0 && index.is_current(db, *file, &own) {
                    continue;
                }
                let key = store.key(entry, table);
                if !keyed.insert((table, key.clone())) {
                    continue;
                }
                fresh.push(Fresh {
                    index,
                    source: *file,
                    file: store.reference(entry),
                    key,
                    bytes: index.encode(db, *file)?,
                });
            }
        }
        Ok(fresh)
    }

    /// Write `fresh`, the values this batch encoded, and record that the
    /// checkout holds the batch's files, in one transaction. The entries of
    /// content a file held before stay for the checkouts that hold it still.
    /// Returns how many values were written.
    ///
    /// # Errors
    ///
    /// Returns `Err` when the transaction fails or a value can't join the
    /// stored one, which then stays as it was. A stored value that isn't
    /// valid marks the store corrupt, so the next open rebuilds it.
    pub fn write(&self, store: &CheckoutStore, fresh: &[Fresh<'_>]) -> Result<usize, StoreError> {
        let checkout = store.checkout();
        let own = checkout.id();
        let held = store.references(&self.entries());
        if fresh.is_empty() && store.holds_all(checkout, &held)? {
            return Ok(0);
        }
        let result = store.write(|w| {
            // First, so the merges below count this checkout as a holder.
            w.reference(checkout, &held)?;
            for value in fresh {
                let (index, table) = (value.index, value.index.table());
                if index.content_only() {
                    w.put_raw(table, &value.key, &value.bytes)?;
                } else {
                    let holders = w.holders(&value.file)?;
                    w.update_raw(table, &value.key, |stored| {
                        index.merge(stored, &value.bytes, &own, &holders)
                    })?;
                }
            }
            Ok(())
        });
        match result {
            // A store this process may only read needs no record of the read.
            Err(StoreError::ReadOnly { .. }) if fresh.is_empty() => {}
            result => result?,
        }
        Ok(fresh.len())
    }
}

/// Whether a file whose tables `mask` tells may lack a current value of
/// `index`: the store has none, or only the database can tell whether the
/// one it has still holds.
fn wants(mask: u16, index: &dyn StoredIndex) -> bool {
    !index.content_only() || mask & index.table().bit() == 0
}

/// Write the values of `indexes` the store lacks for each of `files`, and
/// record that this checkout holds the files' content, in bounded write
/// transactions. Returns how many values were written.
///
/// # Errors
///
/// Returns `Err` when a value has no encoding or [`Batch::write`] fails.
pub fn persist(
    db: &dyn Db,
    store: &CheckoutStore,
    files: &[SourceFile],
    indexes: &[&dyn StoredIndex],
) -> Result<usize, StoreError> {
    let mut written = 0;
    for chunk in files.chunks(BATCH_FILES) {
        let mut batch = Batch::of(db, chunk);
        let fresh = if batch.probe(store, indexes) {
            batch.encode(db, store, indexes)?
        } else {
            Vec::new()
        };
        written += batch.write(store, &fresh)?;
    }
    Ok(written)
}
