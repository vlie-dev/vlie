// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The daemon's memory budget (`SPC-0755`): what idle sessions give up as
//! time passes, and what every session gives up when resident memory is past
//! the budget, least recently used first.

use std::sync::Arc;
use std::time::{Duration, Instant};

use vlie_lsp::logging::DAEMON_TARGET;

use super::host::{DaemonHost, WorkspaceSlot};

/// How long a session is without a call before it goes one stage further.
pub(super) const IDLE_STAGE: Duration = Duration::from_secs(5 * 60);

/// What `[daemon] max_memory_mb` allows the daemon, or half of the machine's
/// `physical` memory when it says nothing. `None` is no budget.
pub(super) fn budget(configured_mb: Option<u64>, physical: Option<u64>) -> Option<u64> {
    match configured_mb {
        Some(0) => None,
        Some(mb) => Some(mb.saturating_mul(1 << 20)),
        None => physical.map(|bytes| bytes / 2),
    }
}

/// A session as a reclaim chose it, with when it had last been used.
struct Candidate {
    slot: Arc<WorkspaceSlot>,
    last_used: Instant,
}

impl DaemonHost {
    /// Degrade what is idle at `now`, then, while `rss` is past `budget`,
    /// degrade more. A session whose call holds it is left alone, and so is
    /// one a call used since it was chosen.
    pub(super) fn reclaim(&self, now: Instant, budget: Option<u64>, rss: impl Fn() -> Option<u64>) {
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
    fn least_recently_used(&self) -> Vec<Candidate> {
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
    fn degrade(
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

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::super::host::CanonicalRoot;
    use super::*;

    /// Run one check on the slot, and say whether it was warm and what it
    /// found.
    fn check(slot: &WorkspaceSlot, dir: &Path) -> (bool, Vec<String>) {
        slot.run(&vlied::CallCancellation::default(), |workspace| {
            let outcome = workspace
                .check(
                    vlied::CheckRequest {
                        project_dir: dir,
                        config_path: None,
                        jobs_flag: Some(1),
                        scope: vlied::CheckScope::WorkingSet,
                        min_severity: None,
                        reporting: vlied::CheckReporting {
                            strict: false,
                            measure: vlied::Measure::default(),
                            format: vlie::cli::OutputFormat::Text,
                        },
                    },
                    |_| {},
                )
                .unwrap();
            let found = outcome
                .diagnostics
                .iter()
                .map(|diagnostic| format!("{:?}", diagnostic.diagnostic))
                .collect();
            (outcome.timings.warm, found)
        })
        .unwrap()
        .unwrap()
    }

    fn workspaces(host: &DaemonHost) -> Vec<(tempfile::TempDir, Arc<WorkspaceSlot>)> {
        (0..2)
            .map(|_| {
                let dir = tempfile::tempdir().unwrap();
                std::fs::write(dir.path().join("A.java"), "class A { Missing m; }").unwrap();
                let slot = host.workspace(CanonicalRoot::new(dir.path()).unwrap());
                (dir, slot)
            })
            .collect()
    }

    #[test]
    fn past_the_budget_the_least_recently_used_session_is_hibernated_first() {
        let host = DaemonHost::of_this_process(None).unwrap();
        let sessions = workspaces(&host);
        let [(old_dir, old), (new_dir, new)] = &sessions[..] else {
            unreachable!()
        };
        let (_, found) = check(old, old_dir.path());
        assert!(!found.is_empty());
        check(new, new_dir.path());

        // Memory is past the budget until a session has given up its database.
        let rss = || {
            let hibernated = old.is_hibernated() || new.is_hibernated();
            Some(if hibernated { 1 } else { 100 })
        };
        host.reclaim(Instant::now(), Some(10), rss);
        assert!(old.is_hibernated());
        assert!(!new.is_hibernated());
        assert!(check(new, new_dir.path()).0, "the newer one stayed warm");

        assert_eq!(check(old, old_dir.path()), (false, found));
        assert!(!old.is_hibernated());
    }

    #[test]
    fn an_idle_session_is_swept_and_later_hibernated() {
        let host = DaemonHost::of_this_process(None).unwrap();
        let sessions = workspaces(&host);
        let (dir, slot) = &sessions[0];
        check(slot, dir.path());
        let used = slot.last_used();

        host.reclaim(used + IDLE_STAGE / 2, None, || None);
        assert!(!slot.is_swept() && !slot.is_hibernated());
        host.reclaim(used + IDLE_STAGE, None, || None);
        assert!(slot.is_swept() && !slot.is_hibernated());
        assert!(check(slot, dir.path()).0, "a swept session stays warm");
        assert!(!slot.is_swept());
        host.reclaim(slot.last_used() + IDLE_STAGE * 2, None, || None);
        assert!(slot.is_hibernated());
    }

    #[test]
    fn a_session_a_call_holds_is_left_alone() {
        let host = DaemonHost::of_this_process(None).unwrap();
        let sessions = workspaces(&host);
        let (dir, slot) = &sessions[0];
        check(slot, dir.path());
        slot.run(&vlied::CallCancellation::default(), |_| {
            host.reclaim(Instant::now() + IDLE_STAGE * 2, Some(0), || Some(1));
        })
        .unwrap();
        assert!(!slot.is_hibernated());

        // A call waiting for batch admission already owns this root.
        let _admitted = slot.admission.try_lock().unwrap();
        host.reclaim(Instant::now() + IDLE_STAGE * 2, Some(0), || Some(1));
        assert!(!slot.is_swept() && !slot.is_hibernated());
    }

    /// A call that ends after its session was chosen keeps it from being
    /// degraded as idle.
    #[test]
    fn a_session_used_since_it_was_chosen_is_left_alone() {
        let host = DaemonHost::of_this_process(None).unwrap();
        let sessions = workspaces(&host);
        let (dir, slot) = &sessions[0];
        check(slot, dir.path());
        let chosen = host.least_recently_used();
        let used = slot.last_used();
        check(slot, dir.path());

        host.degrade(&chosen, used + IDLE_STAGE * 2, || false, |_| 0);
        assert!(!slot.is_swept() && !slot.is_hibernated());
    }

    /// A call that ends between two stages takes its session out of them.
    #[test]
    fn a_call_during_a_reclaim_keeps_its_session() {
        let host = DaemonHost::of_this_process(None).unwrap();
        let sessions = workspaces(&host);
        let [(old_dir, old), (new_dir, new)] = &sessions[..] else {
            unreachable!()
        };
        check(old, old_dir.path());
        check(new, new_dir.path());

        let called = std::cell::Cell::new(false);
        host.reclaim(Instant::now(), Some(10), || {
            if !called.replace(true) {
                check(old, old_dir.path());
            }
            Some(100)
        });
        assert!(!old.is_swept() && !old.is_hibernated());
        assert!(new.is_hibernated());
    }

    #[test]
    fn every_archive_goes_only_when_no_session_is_awake() {
        let host = DaemonHost::of_this_process(None).unwrap();
        let sessions = workspaces(&host);
        let (dir, slot) = &sessions[0];
        check(slot, dir.path());
        let evicted = |over: bool| {
            let times = std::cell::RefCell::new(Vec::new());
            let evict = |unused| {
                times.borrow_mut().push(unused);
                0
            };
            host.degrade(&host.least_recently_used(), Instant::now(), || over, evict);
            times.into_inner()
        };

        assert_eq!(evicted(false), [IDLE_STAGE * 3]);
        slot.run(&vlied::CallCancellation::default(), |_| {
            assert_eq!(evicted(true), [IDLE_STAGE * 3]);
        })
        .unwrap();
        let batch = host.scheduler.batch().try_acquire_owned().unwrap();
        assert_eq!(evicted(true), [IDLE_STAGE * 3]);
        assert!(slot.is_hibernated());
        drop(batch);
        assert_eq!(evicted(true), [IDLE_STAGE * 3, Duration::ZERO]);
    }

    #[test]
    fn each_editor_is_asked_for_memory_while_the_budget_is_passed() {
        let host = DaemonHost::of_this_process(None).unwrap();
        let over = || host.reclaim(Instant::now(), Some(10), || Some(100));
        let first = host.lsp_link();
        over();
        assert!(first.relief_pending());
        let joined = host.lsp_link();
        over();
        assert!(first.relief_pending() && joined.relief_pending());
        host.reclaim(Instant::now(), Some(10), || Some(1));
        assert!(!first.relief_pending() && !joined.relief_pending());
    }

    #[test]
    fn the_budget_is_configured_or_half_of_physical_memory() {
        assert_eq!(budget(None, Some(8 << 30)), Some(4 << 30));
        assert_eq!(budget(Some(100), Some(8 << 30)), Some(100 << 20));
        assert_eq!(budget(Some(0), Some(8 << 30)), None);
        assert_eq!(budget(None, None), None);
        assert_eq!(budget(Some(u64::MAX), None), Some(u64::MAX));
    }
}
