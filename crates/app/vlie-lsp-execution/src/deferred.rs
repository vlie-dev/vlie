// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Deferred writer turns and their workspace-index admission state.

use async_lsp::ErrorCode;
use parking_lot::Mutex;
use std::sync::{Arc, Weak};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_scheduling::revisions::SnapshotVersion;

/// What the main loop does with the server state when a run's turn comes.
type Hand<S> = Box<dyn FnOnce(&mut S) + Send>;
type HandSlot<S> = Mutex<Option<Hand<S>>>;

/// Releases the captured work of a turn whose caller stops waiting.
/// The event owns the strong reference so a closed connection also drops
/// the work and closes the caller's reply channel.
pub struct PendingTurn<S>(Weak<HandSlot<S>>);

impl<S> Drop for PendingTurn<S> {
    fn drop(&mut self) {
        if let Some(slot) = self.0.upgrade() {
            let hand = slot.lock().take();
            drop(hand);
        }
    }
}

/// A deferred start or retry sent to the main loop. Only an admitted run
/// clones a snapshot and hands it straight to the analysis thread.
pub struct SnapshotWanted<S> {
    /// Whether the run prepares its work from the file table, and so waits
    /// while the workspace index is built.
    waits_for_index: bool,
    /// Whether the run also needs the latest membership discovery applied.
    waits_for_membership: bool,
    hand: Arc<HandSlot<S>>,
    /// The workspace that originated this event, if known. An editor may
    /// attach to another actor before a deferred event reaches it.
    workspace: Option<Arc<()>>,
}

impl<S> SnapshotWanted<S> {
    /// Create a deferred turn with explicit scan prerequisites.
    pub fn new(
        waits_for_index: bool,
        waits_for_membership: bool,
        hand: impl FnOnce(&mut S) + Send + 'static,
    ) -> Self {
        Self {
            waits_for_index,
            waits_for_membership,
            hand: Arc::new(Mutex::new(Some(Box::new(hand)))),
            workspace: None,
        }
    }

    /// Keep a drop guard until the caller has received the turn's reply.
    pub fn pending(&self) -> PendingTurn<S> {
        PendingTurn(Arc::downgrade(&self.hand))
    }

    pub fn is_pending(&self) -> bool {
        self.hand.lock().is_some()
    }

    /// Whether this turn requires the current workspace index to be ready.
    pub fn waits_for_index(&self) -> bool {
        self.waits_for_index
    }

    pub fn waits(&self, index: &IndexState, membership_pending: bool) -> bool {
        (self.waits_for_index() && matches!(index, IndexState::Building))
            || (self.waits_for_membership && membership_pending)
    }

    pub fn run(self, state: &mut S) {
        let hand = self.hand.lock().take();
        if let Some(hand) = hand {
            hand(state);
        }
    }

    /// Bind the turn to its originating workspace identity.
    pub fn bind(mut self, identity: Arc<()>) -> Self {
        self.workspace = Some(identity);
        self
    }

    /// Whether a turn is still live and belongs to the current workspace.
    pub fn current(&self, identity: &Arc<()>) -> bool {
        self.is_pending()
            && self
                .workspace
                .as_ref()
                .is_none_or(|origin| Arc::ptr_eq(origin, identity))
    }
}

/// A turn parked in shared workspace state, but belonging to its origin
/// connection's router, position encoding and other session-local state.
pub struct Parked<S> {
    pub owner: u64,
    pub client: Client,
    pub wanted: SnapshotWanted<S>,
}

/// Where the workspace index stands for runs that wait for it (`REQ-9865`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum IndexState {
    /// A usable workspace index is installed (or there are no workspace
    /// folders).
    #[default]
    Ready,
    /// Indexing is in flight; runs that prepare from the workspace file table
    /// wait.
    Building,
    /// The latest indexing did not produce a usable index.
    Failed { code: ErrorCode, message: String },
}

/// Workspace reloads, storage-only rebuilds, whether the index is ready,
/// building or unavailable, and the runs waiting for required scans.
pub struct Rebuilds<S> {
    reloads: u64,
    storage_rebuilds: u64,
    index: IndexState,
    identity: Arc<()>,
    waiting: Vec<Parked<S>>,
    purge_at: usize,
}

impl<S> Default for Rebuilds<S> {
    fn default() -> Self {
        Self {
            reloads: 0,
            storage_rebuilds: 0,
            index: IndexState::Ready,
            identity: Arc::default(),
            waiting: Vec::new(),
            purge_at: 0,
        }
    }
}

impl<S> Rebuilds<S> {
    /// Whether the current index can satisfy a deferred turn.
    pub fn index(&self) -> &IndexState {
        &self.index
    }

    /// Set a ready index unless the preceding scan failed.
    pub fn indexed(&mut self) -> bool {
        if matches!(self.index, IndexState::Failed { .. }) {
            return false;
        }
        self.index = IndexState::Ready;
        true
    }

    /// Record the failed or cancelled index.
    pub fn indexing_failed(&mut self, code: ErrorCode, message: String) {
        self.index = IndexState::Failed { code, message };
    }

    /// Give the parked turns back to their writer for another admission check.
    pub fn take_waiting(&mut self) -> Vec<Parked<S>> {
        self.purge_at = 0;
        std::mem::take(&mut self.waiting)
    }

    /// The revision of the current file table and Salsa storage.
    pub fn version(&self, internal_changes: u64, db_mutations: u64) -> SnapshotVersion {
        SnapshotVersion::new(
            internal_changes,
            self.reloads,
            self.storage_rebuilds,
            db_mutations,
        )
    }

    /// Identity of the workspace actor, independent of database revisions.
    pub fn identity(&self) -> Arc<()> {
        self.identity.clone()
    }

    /// Keep a pending turn while its required scans run, occasionally
    /// purging canceled entries in amortized constant work per insertion.
    pub fn park(&mut self, parked: Parked<S>) {
        if self.waiting.len() >= self.purge_at {
            self.waiting.retain(|entry| entry.wanted.is_pending());
            if self.waiting.len().saturating_mul(4) < self.waiting.capacity() {
                self.waiting.shrink_to_fit();
            }
            self.purge_at = self.waiting.len().saturating_mul(2).max(64);
        }
        self.waiting.push(parked);
    }

    /// Number of parked turns and those whose callers still wait.
    #[cfg(feature = "test-utils")]
    pub fn parked_counts(&self) -> (usize, usize) {
        (
            self.waiting.len(),
            self.waiting
                .iter()
                .filter(|entry| entry.wanted.is_pending())
                .count(),
        )
    }

    /// Idle reclamation replaced the Salsa storage, keeping the file table.
    pub fn storage_rebuilt(&mut self) {
        self.storage_rebuilds += 1;
    }

    /// A reload replaced the file table, which gives every file a new id,
    /// and indexes the workspace again.
    pub fn reloaded(&mut self) {
        self.reloads += 1;
        self.index = IndexState::Building;
    }

    pub fn reloads(&self) -> u64 {
        self.reloads
    }

    /// An indexing of the workspace starts.
    pub fn indexing(&mut self) {
        self.index = IndexState::Building;
    }

    pub fn is_ready(&self) -> bool {
        matches!(self.index, IndexState::Ready)
    }

    pub fn is_building(&self) -> bool {
        matches!(self.index, IndexState::Building)
    }
}
