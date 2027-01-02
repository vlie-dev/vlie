// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Deferred writer turns and their workspace-index admission state.

use async_lsp::ErrorCode;
use parking_lot::Mutex;
use std::sync::{Arc, Weak};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_scheduling::revisions::SnapshotVersion;
use vlie_lsp_scheduling::waiting::Waiting;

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

    /// Whether the caller still waits for the turn.
    pub fn is_pending(&self) -> bool {
        self.hand.lock().is_some()
    }

    /// Whether a scan this turn needs is still pending, where the index
    /// stands at `index`.
    pub fn waits(&self, index: &IndexState, membership_pending: bool) -> bool {
        (self.waits_for_index && matches!(index, IndexState::Building))
            || (self.waits_for_membership && membership_pending)
    }

    /// Take the turn on `state`, unless the caller stopped waiting.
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
    /// The connection the turn came from.
    pub owner: u64,
    /// The way back to that connection's router.
    pub client: Client,
    /// The turn.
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
    Failed {
        /// What a run that needs the index answers.
        code: ErrorCode,
        /// Why there is no index.
        message: String,
    },
}

/// Workspace reloads, storage-only rebuilds, whether the index is ready,
/// building or unavailable, and the runs waiting for required scans.
pub struct Rebuilds<S> {
    reloads: u64,
    storage_rebuilds: u64,
    index: IndexState,
    identity: Arc<()>,
    waiting: Waiting<Parked<S>>,
}

/// The parked turns held before abandoned ones are looked for. A burst of
/// requests during one scan stays below it.
const PARKED_FLOOR: usize = 64;

impl<S> Default for Rebuilds<S> {
    fn default() -> Self {
        Self {
            reloads: 0,
            storage_rebuilds: 0,
            index: IndexState::Ready,
            identity: Arc::default(),
            waiting: Waiting::new(PARKED_FLOOR),
        }
    }
}

impl<S> Rebuilds<S> {
    /// Where the workspace index stands.
    pub fn index(&self) -> &IndexState {
        &self.index
    }

    /// The scan ended: the index is ready unless the scan failed. Returns
    /// whether it is.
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
        self.waiting.take()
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
        self.waiting.push(parked, |entry| entry.wanted.is_pending());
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

    /// How often a reload has replaced the file table.
    pub fn reloads(&self) -> u64 {
        self.reloads
    }

    /// An indexing of the workspace starts.
    pub fn indexing(&mut self) {
        self.index = IndexState::Building;
    }

    /// Whether a usable index is installed.
    pub fn is_ready(&self) -> bool {
        matches!(self.index, IndexState::Ready)
    }

    /// Whether an indexing is in flight.
    pub fn is_building(&self) -> bool {
        matches!(self.index, IndexState::Building)
    }
}
