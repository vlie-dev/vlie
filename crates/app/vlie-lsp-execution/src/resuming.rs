// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Work that goes on inside its run across the changes that cancel it
//! (SPC-0260).
//!
//! A resuming run starts on a snapshot as any run does. When a change
//! cancels what it did there, it asks the main loop for a newer snapshot
//! through the loopback, holding none. The main loop answers after the write
//! that cancelled the run, so the ask never adds to the snapshots that write
//! waited on. It hands over a snapshot of its current revision only when the
//! run's [`Reruns`] let it go on after the changes since the last one, and
//! it hands it over through the snapshot guard's claim (REQ-8796). The run
//! keeps its background permit across the snapshots it takes (REQ-1300). A
//! reload or storage rebuild refuses every ask, because the work can
//! retain input handles from its first snapshot.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use parking_lot::Mutex;
use tokio::sync::oneshot;
use vlie_salsa::{Db as _, VlieDatabase};

use super::{CancelHandle, Lease, Run, Work, unwound};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::cancellation::revision_cancelled;
use vlie_lsp_scheduling::revisions::{Reruns, SnapshotVersion, StartKind};
use vlie_lsp_scheduling::snapshots::{Claim, SnapshotGuard};

/// How a run's resuming work asks for newer snapshots: the loopback to the
/// main loop, the run's rerun rules, and the revision of the last snapshot
/// the run took, which a rerun of the run asks from as well.
#[derive(Clone)]
pub struct Resume {
    client: Client,
    workspace: Arc<()>,
    reruns: Reruns,
    latest: Arc<Mutex<SnapshotVersion>>,
}

impl Resume {
    /// Asks the originating connection for a run of revision `started` that
    /// goes on as `reruns` allow.
    pub fn new(
        client: Client,
        workspace: Arc<()>,
        reruns: Reruns,
        started: SnapshotVersion,
    ) -> Self {
        Self {
            client,
            workspace,
            reruns,
            latest: Arc::new(Mutex::new(started)),
        }
    }

    /// The revision of the last snapshot the run took.
    pub fn latest(&self) -> SnapshotVersion {
        *self.latest.lock()
    }

    /// The run starts on a snapshot of the writer's revision.
    pub fn started_at(&self, version: SnapshotVersion) {
        *self.latest.lock() = version;
    }

    /// What `answer` gives on the main loop at the ask's turn, blocking this
    /// analysis thread until then, or `None` once the server is shutting
    /// down.
    fn ask<A: Send + 'static>(
        &self,
        answer: impl FnOnce(SnapshotAccess<'_>) -> A + Send + 'static,
    ) -> Option<A> {
        let (sender, receiver) = oneshot::channel();
        let wanted = SnapshotRequest {
            workspace: self.workspace.clone(),
            answer: Box::new(move |access| {
                let _ = sender.send(answer(access));
            }),
        };
        self.client.emit(wanted).ok()?;
        receiver.blocking_recv().ok()
    }
}

/// The snapshot inputs available at one admitted writer turn.
pub struct SnapshotAccess<'a> {
    /// The writer's database.
    pub db: &'a VlieDatabase,
    /// The guard every snapshot is handed over through.
    pub guard: &'a mut SnapshotGuard,
    /// The revision `db` is at.
    pub version: SnapshotVersion,
}

/// A worker's ask, bound to the workspace from which its first snapshot came.
pub struct SnapshotRequest {
    workspace: Arc<()>,
    answer: Box<dyn FnOnce(SnapshotAccess<'_>) + Send>,
}

impl SnapshotRequest {
    /// Answer only on the originating workspace's writer.
    pub fn deliver(self, workspace: &Arc<()>, access: SnapshotAccess<'_>) {
        if Arc::ptr_eq(&self.workspace, workspace) {
            (self.answer)(access);
        }
    }
}

/// The snapshots a resuming run works on: the one the run started on, then
/// one of a newer revision each time the work asks, while the run's rerun
/// rules let it go on.
pub struct Snapshots {
    first: Option<VlieDatabase>,
    resume: Option<Resume>,
    cancel: Option<CancelHandle>,
}

impl Snapshots {
    /// The source of a run that started on `first` under `lease`.
    pub fn new(first: VlieDatabase, lease: &Lease) -> Self {
        Self {
            first: Some(first),
            resume: lease.resume.clone(),
            cancel: lease.cancel.clone(),
        }
    }

    /// The run's next snapshot: the one it started on, and after that one
    /// of the revision the main loop holds when it answers, or `None` when
    /// the changes since the last snapshot are ones the run doesn't go on
    /// after, the guard dropped the snapshot before this thread took it, a
    /// newer request superseded the run, or the server is shutting down.
    ///
    /// Call it holding no other snapshot of the run's: the write that
    /// cancelled the last one waits until every snapshot drops, and the main
    /// loop answers only after it.
    pub fn next_snapshot(&mut self) -> Option<VlieDatabase> {
        if self.cancel.as_ref().is_some_and(CancelHandle::is_cancelled) {
            self.first = None;
            return None;
        }
        if let Some(first) = self.first.take() {
            return Some(first);
        }
        let resume = self.resume.as_ref()?;
        let started = resume.latest();
        let reruns = resume.reruns;
        let latest = resume.latest.clone();
        let cancel = self.cancel.clone();
        let claim = resume.ask(move |access| {
            let (claim, granted) = grant(access, started, reruns, cancel.as_ref())?;
            *latest.lock() = granted;
            Some(claim)
        })??;
        claim.take()
    }

    /// Another snapshot of the revision of the last one, for work that
    /// dropped it to wait on a disk or a store, where it reaches no
    /// cancellation point and an edit would wait with it. `None` once
    /// anything changed since, even a change the run's rules go on after,
    /// because what the work read before then no longer holds. That ends the
    /// run as cancelled, and its rules decide whether it runs again.
    ///
    /// Call it holding no other snapshot of the run's, as [`Self::next_snapshot`].
    pub fn again(&mut self) -> Option<VlieDatabase> {
        if self.cancel.as_ref().is_some_and(CancelHandle::is_cancelled) {
            return None;
        }
        let resume = self.resume.as_ref()?;
        let started = resume.latest();
        let latest = resume.latest.clone();
        let cancel = self.cancel.clone();
        let claim = resume.ask(move |access| {
            if !access.version.has_inputs_of(started) {
                return None;
            }
            let latest_version = access.version;
            let claim = claim(access, cancel.as_ref())?;
            *latest.lock() = latest_version;
            Some(claim)
        })??;
        claim.take()
    }

    /// The revision of the last snapshot, or `None` once anything changed
    /// since or the server is shutting down, for work whose last step waits
    /// on a disk or a store. It takes no snapshot, so work can ask while it
    /// keeps others from the store.
    pub fn current(&self) -> Option<SnapshotVersion> {
        if self.cancel.as_ref().is_some_and(CancelHandle::is_cancelled) {
            return None;
        }
        let resume = self.resume.as_ref()?;
        let started = resume.latest();
        resume
            .ask(move |access| access.version.has_inputs_of(started))?
            .then_some(started)
    }

    /// Whether a write or a stale lazy load cancelled the revision of the
    /// last snapshot the run took, which tells a propagated panic either
    /// caused from one a panicking query caused.
    pub fn revision_moved(&self) -> bool {
        if self.cancel.as_ref().is_some_and(CancelHandle::is_cancelled) {
            return true;
        }
        if let Some(first) = &self.first {
            return revision_cancelled(first);
        }
        let Some(resume) = &self.resume else {
            return false;
        };
        // Every write counts itself before it cancels the revision, and the
        // main loop answers after the write. A stale load marks the revision
        // it happened in, which the writer's own handle sees.
        let since = resume.latest();
        resume
            .ask(move |access| access.version != since || access.db.has_stale_load())
            .unwrap_or(true)
    }
}

/// A snapshot of the current writer revision, claimed through the guard,
/// with what the run records of it, when `reruns` let a run whose last
/// snapshot was of revision `started` go on at it; `None` after storage
/// replacement or once a newer request superseded the run.
pub fn grant(
    access: SnapshotAccess<'_>,
    started: SnapshotVersion,
    reruns: Reruns,
    cancel: Option<&CancelHandle>,
) -> Option<(Claim, SnapshotVersion)> {
    let current = access.version;
    if !current.same_storage(started) || !current.permits(started, reruns, StartKind::Rerun) {
        return None;
    }
    Some((claim(access, cancel)?, current))
}

/// A snapshot of the current writer revision, claimed through the guard, or
/// `None` once a newer request superseded the run `cancel` cancels.
fn claim(access: SnapshotAccess<'_>, cancel: Option<&CancelHandle>) -> Option<Claim> {
    if cancel.is_some_and(CancelHandle::is_cancelled) {
        return None;
    }
    let SnapshotAccess { db, guard, .. } = access;
    let snapshot = db.clone();
    let claim = guard.hand_off(snapshot);
    if let Some(cancel) = cancel {
        cancel.track_claim(&claim);
    }
    Some(claim)
}

/// Work that takes the snapshots it needs from [`Snapshots`], answering
/// `None` when they gave out, which ends its run as cancelled.
pub struct Resuming<F>(pub F);

impl<T, F> Work for Resuming<F>
where
    T: Send + 'static,
    F: FnOnce(&mut Snapshots) -> Option<T> + Send + 'static,
{
    type Output = T;

    fn run(self, snapshot: VlieDatabase, lease: &Lease) -> Run<T> {
        let mut snapshots = Snapshots::new(snapshot, lease);
        // AssertUnwindSafe: the work is consumed by this call, and an unwind
        // drops every snapshot it took before the source is read again.
        let ran = catch_unwind(AssertUnwindSafe(|| (self.0)(&mut snapshots)));
        match ran {
            Ok(Some(value)) => Run::Done(value),
            Ok(None) => Run::Cancelled,
            Err(payload) => unwound(&*payload, || snapshots.revision_moved()),
        }
    }
}
