// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP analysis work, resuming snapshot leases, and disk worker admission.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Resumed work takes the current edited revision through the snapshot guard. | concurrency or cancellation | REQ-9887 | `tests/crates/vlie-lsp-tests/tests/it/session_resuming_contracts.rs::a_granted_round_takes_the_edited_revision_through_the_guard` |

mod resuming;
pub mod deferred;
pub mod disk;
pub mod response;

pub use resuming::{Latest, Resume, Resuming, SnapshotAccess, SnapshotRequest, Snapshots, grant};

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use tokio::sync::OwnedSemaphorePermit;
use vlie_salsa::VlieDatabase;
use vlie_lsp_protocol::cancellation::revision_cancelled;
use vlie_lsp_scheduling::execution::{Run, Started, analysis_scheduler, submit, unwound};
use vlie_lsp_scheduling::snapshots::SnapshotGuard;
use vlie_lsp_scheduling::superseding::CancelHandle;

/// What a run hands its analysis thread with its work and snapshot: the
/// cancellation a newer request for the same document trips (REQ-1355),
/// the background permit the thread holds until its work exits, even when
/// the request's future dropped first (REQ-1300), and how resuming work
/// asks for a newer snapshot.
#[derive(Default)]
pub struct Lease {
    cancel: Option<CancelHandle>,
    permit: Option<Arc<OwnedSemaphorePermit>>,
    resume: Option<Resume>,
}

impl Lease {
    /// A resuming run's snapshot request state, if it has one.
    pub fn resume(&self) -> Option<&Resume> {
        self.resume.as_ref()
    }

    /// A lease for a run cancelled through `cancel`, if any, that holds
    /// `permit`, if any.
    pub fn new(cancel: Option<CancelHandle>, permit: Option<Arc<OwnedSemaphorePermit>>) -> Self {
        Self {
            cancel,
            permit,
            resume: None,
        }
    }

    /// This lease, for a run whose resuming work asks for newer snapshots
    /// through `resume`.
    pub fn resuming(self, resume: Resume) -> Self {
        Self {
            resume: Some(resume),
            ..self
        }
    }

    /// Whether a newer request superseded the run.
    pub fn is_cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(CancelHandle::is_cancelled)
    }

    /// Whether the run holds a background permit.
    pub fn holds_permit(&self) -> bool {
        self.permit.is_some()
    }
}

/// Work an analysis thread runs once it has taken the snapshot its run
/// started on.
pub trait Work: Send + 'static {
    /// What the work answers.
    type Output: Send + 'static;

    /// Run on `snapshot` under `lease`, and say how the run ended. Every
    /// snapshot the work held has dropped, on this thread, when it returns,
    /// so an edit waiting for one isn't held up by the reply.
    fn run(self, snapshot: VlieDatabase, lease: &Lease) -> Run<Self::Output>;
}

/// Work that reads the one snapshot its run started on.
impl<T, F> Work for F
where
    T: Send + 'static,
    F: FnOnce(&VlieDatabase) -> T + Send + 'static,
{
    type Output = T;

    fn run(self, snapshot: VlieDatabase, _: &Lease) -> Run<T> {
        // AssertUnwindSafe: the work is consumed by this call (or dropped on
        // unwind), so no partially updated closure state is observed afterwards.
        let run = match catch_unwind(AssertUnwindSafe(|| self(&snapshot))) {
            Ok(value) => Run::Done(value),
            Err(payload) => unwound(&*payload, || revision_cancelled(&snapshot)),
        };
        drop(snapshot);
        run
    }
}

/// What a request that met [`Run::Propagated`] answers, after its method.
pub const PROPAGATED: &str = "failed on a panic Salsa propagated from a query that panicked \
     earlier in this revision; the server log holds the first panic";

/// Hand `work` and `snapshot` to an analysis thread now, and return the run
/// to await.
///
/// The snapshot never waits in a task for a runtime to poll it: an edit
/// waits until every snapshot drops, and a task the main loop spawned
/// waits in the queue of the thread the edit then holds, which no other
/// thread takes it from, so the two would wait on each other.
pub fn start<T, W>(
    snapshot: VlieDatabase,
    work: W,
    guard: &mut SnapshotGuard,
    lease: Lease,
) -> Started<T>
where
    T: Send + 'static,
    W: Work<Output = T>,
{
    if lease.is_cancelled() {
        return Box::pin(std::future::ready(Run::Cancelled));
    }
    match analysis_scheduler() {
        Ok(scheduler) => start_on(&scheduler, snapshot, work, guard, lease),
        Err(message) => Box::pin(std::future::ready(Run::Panicked(message))),
    }
}

/// Hand the claim to the shared scheduler; cancellation may drop its
/// snapshot before a worker takes it (REQ-8796, REQ-1355).
pub fn start_on<T, W>(
    scheduler: &vlie_runtime::scheduler::Scheduler,
    snapshot: VlieDatabase,
    work: W,
    guard: &mut SnapshotGuard,
    lease: Lease,
) -> Started<T>
where
    T: Send + 'static,
    W: Work<Output = T>,
{
    if lease.is_cancelled() {
        return Box::pin(std::future::ready(Run::Cancelled));
    }
    let lane = if lease.holds_permit() {
        vlie_runtime::scheduler::Lane::Background
    } else {
        vlie_runtime::scheduler::Lane::Interactive
    };
    submit(scheduler, lane, claimed_work(snapshot, work, guard, lease))
}

fn claimed_work<T, W>(
    snapshot: VlieDatabase,
    work: W,
    guard: &mut SnapshotGuard,
    lease: Lease,
) -> impl FnOnce() -> Run<T> + Send + 'static
where
    T: Send + 'static,
    W: Work<Output = T>,
{
    let claim = guard.hand_off(snapshot);
    if let Some(cancel) = &lease.cancel {
        cancel.track_claim(claim.slot());
    }
    // The analysis threads serve every session of the process.
    move || {
        // The whole lease, its permit included, moves to this thread and
        // drops only once the work exits, so a request whose future the
        // client dropped still counts against the background budget.
        let lease = lease;
        // The guard or a superseding request dropped the snapshot before a
        // thread took the run, which ends as cancelled.
        let Some(snapshot) = claim.take() else {
            return Run::Cancelled;
        };
        if lease.is_cancelled() {
            drop(snapshot);
            return Run::Cancelled;
        }
        work.run(snapshot, &lease)
    }
}
