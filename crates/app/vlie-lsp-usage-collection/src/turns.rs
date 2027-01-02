// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a run of the usage collection or of the shutdown flush reads the
//! database and uses the workspace stores, never both at once (REQ-6049).
//!
//! An edit waits until every snapshot drops, and a disk read, a store probe
//! and a store write reach no point where the edit could cancel them. So a
//! run reads the database only inside `Access::read` and
//! `Access::read_again`, whose snapshot ends with the call, and uses a
//! store only through the other methods.
//!
//! Runs also take turns at the stores. A store records which text of each
//! file the workspace holds, and a reclaim removes the values of the others
//! (REQ-6223). An edit doesn't wait for a run that waits on a store, so that
//! run can record a text the editor has left since. A run therefore records
//! what the files hold in a turn of its own, after such a write, and writes
//! only while its revision still stands. So the last run always leaves the
//! records of the current texts, and it probes after them.

use parking_lot::Mutex;
use vlie_core::FileId;
use vlie_item_tree::persist::{StoreEntry, StoredIndex};
use vlie_salsa::VlieDatabase;
use vlie_store::StoreError;

use super::store::{EncodedBatch, ProbedBatch, StorePresence, UsageStore};
use vlie_lsp_execution::Snapshots;
use vlie_lsp_scheduling::revisions::SnapshotVersion;

/// The turns the runs of one session take at its workspace stores.
///
/// A turn covers one record of the files held, one probe or one write, and
/// never a query. Only `Access` waits for one, where its run can hold no
/// snapshot, because a query of the turn's holder would wait on the edit that
/// waits on that snapshot.
#[derive(Default)]
pub(super) struct Turns(Mutex<()>);

/// One run's access to the database and to the stores.
pub(super) struct Access<'a> {
    snapshots: &'a mut Snapshots,
    turns: &'a Turns,
}

impl<'a> Access<'a> {
    pub(super) fn new(snapshots: &'a mut Snapshots, turns: &'a Turns) -> Self {
        Self { snapshots, turns }
    }

    /// What `read` gives on the snapshot the run starts on, or `None` when a
    /// change ended the run before it.
    pub(super) fn read<R>(&mut self, read: impl FnOnce(&VlieDatabase) -> R) -> Option<R> {
        let db = self.snapshots.next_snapshot()?;
        Some(read(&db))
    }

    /// What `read` gives on another snapshot of the same revision, or `None`
    /// once anything changed since.
    pub(super) fn read_again<R>(&mut self, read: impl FnOnce(&VlieDatabase) -> R) -> Option<R> {
        let db = self.snapshots.again()?;
        Some(read(&db))
    }

    /// Record in a turn that `entries` are all the files the workspace holds
    /// in `store`, or give `None` when a change ended the run before the turn
    /// came.
    pub(super) fn hold(&mut self, store: &dyn UsageStore, entries: &[StoreEntry]) -> Option<()> {
        let _turn = self.turns.0.lock();
        // The main loop answers this and never waits for a turn.
        self.revision()?;
        store.hold(entries);
        Some(())
    }

    /// Ask `store` in a turn which values of `files` it holds, and return
    /// `Some(ProbedBatch)` when one of `indexes` may be missing.
    pub(super) fn probe(
        &mut self,
        store: &dyn UsageStore,
        files: Vec<(FileId, StoreEntry)>,
        indexes: &[&dyn StoredIndex],
    ) -> Option<ProbedBatch> {
        let _turn = self.turns.0.lock();
        store.probe_batch(files, indexes)
    }

    /// Ask `store` in a turn which values of `indexes` it holds for
    /// `entries`, for the main loop to attach.
    pub(super) fn presence(
        &mut self,
        store: &dyn UsageStore,
        entries: &[StoreEntry],
        indexes: &[&dyn StoredIndex],
    ) -> StorePresence {
        let _turn = self.turns.0.lock();
        store.probe_presence(entries, indexes)
    }

    /// Write `encoded` values to `store` in a turn, or give `None` when a
    /// change ended the run before the turn came.
    pub(super) fn write(
        &mut self,
        store: &dyn UsageStore,
        batch: &ProbedBatch,
        encoded: &EncodedBatch<'_>,
    ) -> Option<Result<usize, StoreError>> {
        if encoded.is_empty() {
            return Some(Ok(0));
        }
        let _turn = self.turns.0.lock();
        self.revision()?;
        Some(store.write_batch(batch, encoded))
    }

    /// Run the daily maintenance of `store`. It needs no turn, because it
    /// checks in each of its transactions that no workspace holds what the
    /// transaction removes.
    pub(super) fn reclaim_if_due(&mut self, store: &dyn UsageStore) {
        store.reclaim_if_due();
    }

    /// The revision the run read, or `None` once anything changed since, for
    /// a run whose last step reads no database.
    pub(super) fn revision(&self) -> Option<SnapshotVersion> {
        self.snapshots.current()
    }
}
