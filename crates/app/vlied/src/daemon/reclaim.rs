// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The daemon's memory budget (`SPC-0755`): what idle sessions give up as
//! time passes, and what every session gives up when resident memory is past
//! the budget, least recently used first.

use std::sync::Arc;
use std::time::{Duration, Instant};

use vlie_lsp_protocol::logging::DAEMON_TARGET;

use super::host::{DaemonHost, WorkspaceSlot};

/// How long a session is without a call before it goes one stage further.
pub const IDLE_STAGE: Duration = Duration::from_secs(5 * 60);

/// What `[daemon] max_memory_mb` allows the daemon, or half of the machine's
/// `physical` memory when it says nothing. `None` is no budget.
pub fn budget(configured_mb: Option<u64>, physical: Option<u64>) -> Option<u64> {
    match configured_mb {
        Some(0) => None,
        Some(mb) => Some(mb.saturating_mul(1 << 20)),
        None => physical.map(|bytes| bytes / 2),
    }
}

/// A session as a reclaim chose it, with when it had last been used.
pub struct Candidate {
    slot: Arc<WorkspaceSlot>,
    last_used: Instant,
}

impl DaemonHost {
    /// Degrade what is idle at `now`, then, while `rss` is past `budget`,
    /// degrade more. A session whose call holds it is left alone, and so is
    /// one a call used since it was chosen.
    pub fn reclaim(&self, now: Instant, budget: Option<u64>, rss: impl Fn() -> Option<u64>) {
        self.prune_missing_roots();
        if self.degrade(
            &self.least_recently_used(),
            now,
            || budget.is_some_and(|budget| rss().is_some_and(|rss| rss > budget)),
            vlie_library_index::evict_cold_stub_archives,
        ) {
            self.scheduler.purge_workers();
        }
    }

    /// The command sessions, least recently used first. Each time is read
    /// once, because a call that ends meanwhile would move its session.
    pub fn least_recently_used(&self) -> Vec<Candidate> {
        let mut candidates: Vec<_> = self
            .slots()
            .into_iter()
            .map(|slot| Candidate {
                last_used: slot.last_used(),
                slot,
            })
            .collect();
        candidates.sort_by_key(|candidate| candidate.last_used);
        candidates
    }

    /// [`reclaim`](Self::reclaim) over `candidates`. `over` says whether
    /// memory is past the budget, and `evict` drops the stub archives nothing
    /// has read for a time.
    pub fn degrade(
        &self,
        candidates: &[Candidate],
        now: Instant,
        over: impl Fn() -> bool,
        evict: impl Fn(Duration) -> usize,
    ) -> bool {
        let mut freed = false;
        for Candidate { slot, last_used } in candidates {
            slot.measure();
            let idle = now.saturating_duration_since(*last_used);
            freed |= if idle >= IDLE_STAGE * 2 {
                slot.hibernate(*last_used)
            } else {
                idle >= IDLE_STAGE && slot.sweep(*last_used)
            };
        }
        freed |= evict(IDLE_STAGE * 3) > 0;
        if freed {
            vlie_runtime::memory::purge();
        }

        if !over() {
            for editor in self.editors() {
                editor.budget_held();
            }
            return freed;
        }
        // Sweep, one session at a time, until the budget holds.
        for Candidate { slot, last_used } in candidates {
            if slot.sweep(*last_used) {
                freed = true;
                vlie_runtime::memory::purge();
                if !over() {
                    return true;
                }
            }
        }
        // An editor's session always has its client, so a sweep is all it
        // is asked for. Its link remembers that until the budget holds.
        let editors = self.editors();
        for editor in &editors {
            editor.request_relief();
        }
        for Candidate { slot, last_used } in candidates {
            if slot.hibernate(*last_used) {
                freed = true;
                tracing::info!(target: DAEMON_TARGET, "a session was hibernated to stay within the memory budget");
                vlie_runtime::memory::purge();
                if !over() {
                    return true;
                }
            }
        }
        // Semantic scripts hold batch admission but have no retained root slot.
        // With a database still awake, the archives in use stay.
        let awake = self.scheduler.batch_busy()
            || !editors.is_empty()
            || self.slots().iter().any(|slot| slot.is_awake());
        if !awake && evict(Duration::ZERO) > 0 {
            freed = true;
            vlie_runtime::memory::purge();
        }
        freed
    }
}

/// Reclaim every `period`, and at once when the system reports memory
/// pressure, under which the budget is nothing.
pub(super) async fn run(host: Arc<DaemonHost>, budget: Option<u64>, period: Duration) {
    let mut pressed = host.pressed.subscribe();
    let mut ticks = tokio::time::interval(period);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = ticks.tick() => {}
            Ok(()) = pressed.changed() => {}
        }
        let budget = if *pressed.borrow_and_update() {
            Some(0)
        } else {
            budget
        };
        let (pool, _) = host.scheduler.background();
        let Ok(permit) = pool.acquire_owned().await else {
            return;
        };
        let reclaiming = Arc::clone(&host);
        let reclaimed =
            host.scheduler
                .submit(vlie_runtime::scheduler::Lane::Background, move || {
                    let _permit = permit;
                    reclaiming.reclaim(Instant::now(), budget, vlie_runtime::memory::current_rss);
                });
        match reclaimed.await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => tracing::warn!(target: DAEMON_TARGET, "memory reclamation panicked"),
            Err(error) => tracing::warn!(target: DAEMON_TARGET, "memory wasn't reclaimed: {error}"),
        }
        // A request sent during reclamation may have found every background
        // permit occupied. Wake pending editors again once ours is free,
        // unless reclaiming memory brought us back within the budget.
        let over = budget.is_some_and(|budget| {
            vlie_runtime::memory::current_rss().is_some_and(|rss| rss > budget)
        });
        for editor in host.editors() {
            if !over {
                editor.budget_held();
            } else if editor.relief_pending() {
                editor.request_relief();
            }
        }
    }
}

impl WorkspaceSlot {
    /// Whether the session holds a database, or a call holds the session.
    fn is_awake(&self) -> bool {
        self.try_with(|session| session.is_loaded()).unwrap_or(true)
    }
}
