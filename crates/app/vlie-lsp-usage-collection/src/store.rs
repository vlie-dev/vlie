// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Store transaction port for workspace usage collection and per-file index
//! writeback.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_core::FileId;
use vlie_item_tree::persist::{
    Batch, CheckoutStore, Fresh, Presence, StoreEntry, StoredIndex, attach, probe_paths,
};
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_store::{StoreError, Table};

/// Probed table presence for one store after writeback.
pub enum StorePresence {
    /// Presence probed from a concrete [`CheckoutStore`].
    Checkout(Presence),
    /// Presence probed from a custom [`UsageStore`], mapping each entry to its
    /// bitmask of present tables.
    Masks(FxHashMap<StoreEntry, u16>),
}

impl StorePresence {
    /// Whether the probe found a usable handle different from `file`'s current
    /// persisted handle.
    pub fn needs_attach(&self, db: &VlieDatabase, file: SourceFile) -> bool {
        match self {
            Self::Checkout(presence) => presence.needs_attach(db, file),
            Self::Masks(masks) => {
                let entry = StoreEntry::of(db, file);
                masks.get(&entry).is_some_and(|&mask| {
                    !file.persisted(db).is_some_and(|handle| {
                        handle.content_hash == entry.content_hash
                            && (handle.tables_mask & mask) == mask
                            && !handle.reader.is_corrupt()
                    })
                })
            }
        }
    }
}

/// Probed batch state passed from [`UsageStore::probe_batch`] into
/// [`UsageStore::encode_batch`] and [`UsageStore::write_batch`].
pub enum ProbedBatch {
    /// Concrete checkout-store batch state.
    Checkout(Batch),
    /// In-memory batch state for custom [`UsageStore`] implementations.
    Custom {
        /// Files with known content hashes considered by this batch.
        files: Vec<(FileId, StoreEntry)>,
        /// Bitmask of tables already present for each entry in `files`.
        masks: Vec<u16>,
    },
}

/// One encoded index value produced by a custom [`UsageStore`].
pub struct EncodedEntry<'i> {
    /// Index descriptor producing this entry.
    pub index: &'i dyn StoredIndex,
    /// Stable ID of the file encoded.
    pub file: FileId,
    /// Table this entry belongs to.
    pub table: Table,
    /// Store entry identity and content hash.
    pub entry: StoreEntry,
    /// Encoded payload bytes.
    pub bytes: Vec<u8>,
}

/// Encoded batch values produced while holding a Salsa read snapshot and
/// written in a subsequent store transaction without holding a snapshot.
pub enum EncodedBatch<'i> {
    /// Concrete checkout-store fresh entries.
    Checkout(Vec<Fresh<'i>>),
    /// Custom store encoded entries alongside the entries still matching `db`.
    Custom {
        /// Encoded values to write.
        entries: Vec<EncodedEntry<'i>>,
        /// Entries that still matched `db` when encoded and should be held.
        held: Vec<StoreEntry>,
    },
}

impl EncodedBatch<'_> {
    /// Whether no values need to be written.
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Checkout(fresh) => fresh.is_empty(),
            Self::Custom { entries, .. } => entries.is_empty(),
        }
    }

    /// File IDs whose values this batch writes.
    pub fn files(&self) -> Vec<FileId> {
        match self {
            Self::Checkout(fresh) => fresh.iter().map(Fresh::file).collect(),
            Self::Custom { entries, .. } => entries.iter().map(|entry| entry.file).collect(),
        }
    }
}

/// Persistence transaction port for workspace usage collection and writeback.
pub trait UsageStore: Send + Sync {
    /// Hint to the OS that mapped index pages may be reclaimed.
    fn release_pages(&self);

    /// Record `entries` as the full set of files currently held by this folder.
    fn hold(&self, entries: &[StoreEntry]);

    /// Probe which of `indexes` are already present for `files`, returning
    /// `Some` when encoding may still produce values to write.
    fn probe_batch(
        &self,
        files: Vec<(FileId, StoreEntry)>,
        indexes: &[&dyn StoredIndex],
    ) -> Option<ProbedBatch>;

    /// Encode missing or outdated values of `indexes` for `batch` from `db`.
    ///
    /// # Errors
    /// Returns [`StoreError`] when a value cannot be encoded.
    fn encode_batch<'i>(
        &self,
        db: &VlieDatabase,
        batch: &mut ProbedBatch,
        indexes: &[&'i dyn StoredIndex],
    ) -> Result<EncodedBatch<'i>, StoreError>;

    /// Write `encoded` values and record held entries in one transaction.
    ///
    /// # Errors
    /// Returns [`StoreError`] when the transaction fails or detects corruption.
    fn write_batch(
        &self,
        batch: &ProbedBatch,
        encoded: &EncodedBatch<'_>,
    ) -> Result<usize, StoreError>;

    /// Run periodic reclamation of unreferenced entries if due.
    fn reclaim_if_due(&self);

    /// Probe table presence masks for `entries` without touching `db`.
    fn probe_presence(&self, entries: &[StoreEntry], indexes: &[&dyn StoredIndex])
    -> StorePresence;

    /// Attach handles from `presence` to `files` in `db`.
    fn attach(&self, db: &mut VlieDatabase, files: &[SourceFile], presence: &StorePresence);
}

/// Production [`UsageStore`] adapter backed by a concrete [`CheckoutStore`].
pub struct CheckoutUsageStore(pub Arc<CheckoutStore>);

impl UsageStore for CheckoutUsageStore {
    fn release_pages(&self) {
        self.0.release_pages();
    }

    fn hold(&self, entries: &[StoreEntry]) {
        self.0.hold(entries);
    }

    fn probe_batch(
        &self,
        files: Vec<(FileId, StoreEntry)>,
        indexes: &[&dyn StoredIndex],
    ) -> Option<ProbedBatch> {
        let mut batch = Batch::new(files);
        batch
            .probe(&self.0, indexes)
            .then_some(ProbedBatch::Checkout(batch))
    }

    fn encode_batch<'i>(
        &self,
        db: &VlieDatabase,
        batch: &mut ProbedBatch,
        indexes: &[&'i dyn StoredIndex],
    ) -> Result<EncodedBatch<'i>, StoreError> {
        let ProbedBatch::Checkout(batch) = batch else {
            return Ok(EncodedBatch::Checkout(Vec::new()));
        };
        batch
            .encode(db, &self.0, indexes)
            .map(EncodedBatch::Checkout)
    }

    fn write_batch(
        &self,
        batch: &ProbedBatch,
        encoded: &EncodedBatch<'_>,
    ) -> Result<usize, StoreError> {
        let (ProbedBatch::Checkout(batch), EncodedBatch::Checkout(fresh)) = (batch, encoded) else {
            return Ok(0);
        };
        batch.write(&self.0, fresh)
    }

    fn reclaim_if_due(&self) {
        self.0.reclaim_if_due();
    }

    fn probe_presence(
        &self,
        entries: &[StoreEntry],
        indexes: &[&dyn StoredIndex],
    ) -> StorePresence {
        StorePresence::Checkout(probe_paths(&self.0, entries, indexes))
    }

    fn attach(&self, db: &mut VlieDatabase, files: &[SourceFile], presence: &StorePresence) {
        if let StorePresence::Checkout(presence) = presence {
            attach(db, &self.0, files, presence);
        }
    }
}
