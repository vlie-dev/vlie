// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The background budget's permits, and the workers a diagnostics batch
//! takes from them (REQ-1300, REQ-8796).
//!
//! The budget bounds database handles as well as threads: each permit
//! backs one handle background work holds, a request's or a job's snapshot
//! or a worker clone its diagnostics batch takes, and the budget never
//! exceeds half the live snapshots the snapshot guard tolerates, so
//! background work alone leaves an update the other half.

use std::sync::Arc;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::guard::MAX_OUTSTANDING_SNAPSHOTS;

/// The most permits the background budget holds: half the live snapshots
/// the snapshot guard tolerates, so interactive requests keep the other
/// half before an update finds the guard's limit passed (REQ-1300,
/// REQ-8796).
pub(crate) const BACKGROUND_SNAPSHOTS: usize = MAX_OUTSTANDING_SNAPSHOTS / 2;

/// The background budget: the permits background requests, snapshot jobs
/// and the workers of their diagnostics batches share, one for each
/// database handle they hold (REQ-1300, REQ-8796).
#[derive(Clone)]
pub(crate) struct Budget {
    pool: Arc<Semaphore>,
    slots: usize,
}

impl Budget {
    /// A budget of `slots` permits, at least one.
    pub(super) fn new(slots: usize) -> Self {
        let slots = slots.max(1);
        Budget {
            pool: Arc::new(Semaphore::new(slots)),
            slots,
        }
    }

    /// A budget one smaller than `jobs`, so one worker is always free for
    /// interactive requests, and at most [`BACKGROUND_SNAPSHOTS`], so
    /// background work leaves interactive requests half the snapshots the
    /// guard tolerates.
    pub(super) fn for_jobs(jobs: vlie_analysis::Jobs) -> Self {
        Budget::new(jobs.threads().saturating_sub(1).min(BACKGROUND_SNAPSHOTS))
    }

    /// The semaphore the permits come from.
    pub(crate) fn pool(&self) -> Arc<Semaphore> {
        self.pool.clone()
    }

    /// The permits the budget holds.
    pub(crate) fn slots(&self) -> usize {
        self.slots
    }

    /// The permits background work holds now.
    pub(crate) fn taken(&self) -> usize {
        self.slots.saturating_sub(self.pool.available_permits())
    }

    /// Up to `wanted` workers for a diagnostics batch whose coordinator
    /// runs on a permit of its own, one permit each, taken without waiting,
    /// because a batch that waited for permits while holding one could wait
    /// on another batch doing the same. A request or job waiting for a
    /// permit has the semaphore's queue, which permits a batch returns go
    /// to first. Fewer than two free permits run the batch serially on its
    /// coordinator, as one worker beside the coordinator would add a
    /// handle and no parallelism.
    pub(crate) fn workers(&self, wanted: usize) -> Workers {
        let mut permits: Option<OwnedSemaphorePermit> = None;
        let mut held = 0;
        while held < wanted {
            let Ok(permit) = self.pool.clone().try_acquire_owned() else {
                break;
            };
            match &mut permits {
                Some(permits) => permits.merge(permit),
                None => permits = Some(permit),
            }
            held += 1;
        }
        if held < 2 {
            return Workers::serial();
        }
        Workers { permits }
    }
}

/// The workers a diagnostics batch runs, each on a background permit the
/// batch holds until it drops this, when the batch ends or unwinds.
pub(crate) struct Workers {
    permits: Option<OwnedSemaphorePermit>,
}

impl Workers {
    /// No workers: the batch runs on its coordinator alone.
    pub(crate) fn serial() -> Self {
        Workers { permits: None }
    }

    /// The driver's setting for these workers.
    pub(crate) fn jobs(&self) -> vlie_analysis::Jobs {
        vlie_analysis::Jobs::pool(
            self.permits
                .as_ref()
                .map_or(0, OwnedSemaphorePermit::num_permits),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// REQ-1300, REQ-8796: the background budget is one smaller than the
    /// job count, at least one, and never more than half the guard's limit
    /// of 16 live snapshots, so a 16-CPU host's background work leaves an
    /// update headroom.
    #[test]
    fn the_background_budget_leaves_half_the_guard_to_interactive_requests() {
        for (jobs, slots) in [(1, 1), (2, 1), (4, 3), (8, 7), (9, 8), (16, 8), (64, 8)] {
            let budget = Budget::for_jobs(vlie_analysis::Jobs::pool(jobs));
            assert_eq!(budget.slots(), slots, "jobs: {jobs}");
            assert_eq!(budget.taken(), 0, "jobs: {jobs}");
        }
    }

    /// REQ-1300, REQ-8796: a batch beside its coordinator's permit runs a
    /// worker on each permit free, never waits for one, runs serially
    /// rather than on a single worker, and gives its permits back when
    /// it ends.
    #[test]
    fn a_batch_runs_only_the_workers_the_budget_has_free() {
        let budget = Budget::new(8);
        let coordinator = budget.pool().try_acquire_owned().unwrap();
        let batch = budget.workers(16);
        assert_eq!(batch.jobs(), vlie_analysis::Jobs::pool(7));
        assert_eq!(budget.taken(), 8);
        assert_eq!(
            budget.workers(16).jobs(),
            vlie_analysis::Jobs::Serial,
            "a spent budget runs a second batch serially, without waiting"
        );
        drop(batch);
        assert_eq!(budget.taken(), 1, "the batch gave its permits back");

        assert_eq!(budget.workers(3).jobs(), vlie_analysis::Jobs::pool(3));
        assert_eq!(budget.taken(), 1, "a dropped batch holds nothing");
        assert_eq!(budget.workers(1).jobs(), vlie_analysis::Jobs::Serial);

        let others: Vec<_> = (0..6)
            .map(|_| budget.pool().try_acquire_owned().unwrap())
            .collect();
        assert_eq!(
            budget.workers(16).jobs(),
            vlie_analysis::Jobs::Serial,
            "one free permit adds a handle and no parallelism"
        );
        assert_eq!(budget.taken(), 7, "the lone permit went back");
        drop((others, coordinator));
        assert_eq!(budget.taken(), 0);
    }
}
