// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Snapshot revision comparison and retry policy.

/// Whether a snapshot loopback asks to start a deferred initial run
/// (e.g. after waiting for a `PriorityLayer` permit or workspace indexing) or
/// to rerun after an earlier run ended in `Run::Cancelled`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum StartKind {
    Initial,
    Rerun,
}

/// The changes a run's revision had taken, which say what cancelled it.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct SnapshotVersion {
    internal_changes: u64,
    reloads: u64,
    storage_rebuilds: u64,
    pub db_mutations: u64,
    /// The semantic gates before it, which changed no input.
    pub gates: u64,
}

impl SnapshotVersion {
    /// Capture the counters of a workspace revision.
    pub fn new(
        internal_changes: u64,
        reloads: u64,
        storage_rebuilds: u64,
        db_mutations: u64,
        gates: u64,
    ) -> Self {
        Self {
            internal_changes,
            reloads,
            storage_rebuilds,
            db_mutations,
            gates,
        }
    }

    /// Whether input handles from `other` still belong to this storage.
    pub fn same_storage(self, other: Self) -> bool {
        self.reloads == other.reloads && self.storage_rebuilds == other.storage_rebuilds
    }

    /// Whether what was read at `self` still holds at `other`: only semantic
    /// gates, which leave every input as it was in the same storage, came
    /// between them.
    pub fn has_inputs_of(self, other: Self) -> bool {
        Self {
            gates: other.gates,
            ..self
        } == other
    }

    /// Whether `reruns` lets a run of revision `started` go on at this one.
    pub fn permits(self, started: Self, reruns: Reruns, kind: StartKind) -> bool {
        if self.reloads != started.reloads {
            reruns.reload
        } else if self.internal_changes != started.internal_changes {
            reruns.internal
        } else if kind == StartKind::Initial {
            // A pull waiting for its first snapshot has no revision to
            // cancel. An edit replaces only jobs that the edit reschedules.
            reruns != Reruns::AFTER_INTERNAL || self.db_mutations == started.db_mutations
        } else if self.db_mutations == started.db_mutations
            && (self.gates != started.gates || self.storage_rebuilds != started.storage_rebuilds)
        {
            // These changes schedule no work again. A new run can prepare
            // its work from the current database, where FileIds still hold.
            reruns != Reruns::NEVER
        } else {
            reruns.edits
        }
    }
}

/// Which cancellations a run of some work is run again after, told apart
/// by the count of internal changes and of reloads: a cancellation that
/// moved the reload count came from a reload, which gives every file a new
/// id; one that moved only the internal count came from another internal
/// change, such as new usage counts; and one that moved neither came from
/// document edits alone. After a semantic gate or storage-only rebuild,
/// which leave the input data unchanged, every run but a [`Reruns::NEVER`]
/// one can start again when no other changes intervened.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Reruns {
    /// Run again after document edits alone.
    edits: bool,
    /// Run again after an internal change, with or without edits.
    internal: bool,
    /// Run again after a reload, with work prepared again from the server
    /// state.
    reload: bool,
    /// Wait for membership discovery before taking a snapshot.
    membership: bool,
}

impl Reruns {
    /// Never run again.
    pub const NEVER: Reruns = Reruns {
        edits: false,
        internal: false,
        reload: false,
        membership: false,
    };

    /// Run again after document edits, as a request does (REQ-9922).
    pub const AFTER_EDITS: Reruns = Reruns {
        edits: true,
        internal: false,
        reload: false,
        membership: false,
    };

    /// Run again after an internal change, as a job an edit makes stale
    /// does: the edit's own debounced publish, the pull that follows it or
    /// the collection its debounce or its save starts does the work again
    /// for the new text, but no internal change, such as new usage counts,
    /// starts any of them, so dropping the run would lose its work. A
    /// reload's indexing starts every such job again when it ends.
    pub const AFTER_INTERNAL: Reruns = Reruns {
        edits: false,
        internal: true,
        reload: false,
        membership: false,
    };

    /// Run again after any change but a reload, as a job whose work no edit
    /// does again does, such as a library refresh, which a reload's
    /// indexing starts again when it ends.
    pub const ALWAYS: Reruns = Reruns {
        edits: true,
        internal: true,
        reload: false,
        membership: false,
    };

    /// Run again after any change, a reload included, as a request the
    /// client can't send again does.
    pub const TO_COMPLETION: Reruns = Reruns {
        edits: true,
        internal: true,
        reload: true,
        membership: false,
    };

    /// Whether the work must wait for re-indexing after a reload.
    pub fn waits_for_index(self) -> bool {
        self.reload
    }

    /// Whether the work waits for membership discovery before running.
    pub fn waits_for_membership(self) -> bool {
        self.membership
    }

    /// A shutdown flush waits for saved workspace membership to settle.
    pub const AFTER_MEMBERSHIP: Reruns = Reruns {
        membership: true,
        ..Self::TO_COMPLETION
    };
}

