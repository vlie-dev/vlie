// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Snapshot claims awaiting workers and the bounded breach window.

use std::collections::VecDeque;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use vlie_salsa::VlieDatabase;

/// Live snapshots a main-loop write tolerates before the guard drops the
/// unclaimed ones (REQ-8796).
pub(crate) const MAX_OUTSTANDING_SNAPSHOTS: usize = 16;

/// The window in which repeated breaches warn the user (REQ-8796).
const BREACH_WINDOW: Duration = Duration::from_secs(60);

/// Breaches within the window that warn the user (REQ-8796).
const WARN_BREACH_THRESHOLD: usize = 3;

/// A weak reference to a [`Claim`]'s snapshot slot so a superseding
/// cancellation can drop an unclaimed snapshot before an analysis thread takes
/// it (`REQ-1355`).
pub(crate) type ClaimSlot = Weak<Mutex<Option<VlieDatabase>>>;

/// A snapshot handed to an analysis thread, which the thread claims when
/// the run starts, unless the guard or a superseding request dropped it first.
pub(crate) struct Claim(Arc<Mutex<Option<VlieDatabase>>>);

impl Claim {
    /// The snapshot, or `None` when the guard or a superseding request dropped
    /// it before the run started.
    pub(crate) fn take(self) -> Option<VlieDatabase> {
        // The mutex holds only `Option<VlieDatabase>`, and every caller
        // performs a single `Option::take` with no intermediate state, so no
        // partial update can escape if another thread unwinds.
        self.0.lock().take()
    }

    /// A weak handle to this claim's snapshot slot.
    pub(crate) fn slot(&self) -> ClaimSlot {
        Arc::downgrade(&self.0)
    }

    /// Drop the snapshot held in `slot` if no analysis thread has claimed it
    /// yet. Returns whether it released a snapshot.
    pub(crate) fn release(slot: &ClaimSlot) -> bool {
        if let Some(slot) = slot.upgrade() {
            let snapshot = slot.lock().take();
            // Drop outside the slot's lock; another thread can take it
            // while the snapshot's storage is being released.
            snapshot.is_some()
        } else {
            false
        }
    }
}

/// What [`SnapshotGuard::breach`] did for a write that found more than
/// [`MAX_OUTSTANDING_SNAPSHOTS`] live snapshots.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Breach {
    /// Snapshots dropped before any analysis thread claimed them.
    pub(crate) released: usize,
    /// Breaches within the window, this one included.
    pub(crate) breaches_in_window: usize,
    /// Whether this breach warns the user through `window/showMessage`.
    pub(crate) warn_user: bool,
}

/// The snapshots handed to analysis threads and the recent breaches
/// (REQ-8796).
#[derive(Default)]
pub(crate) struct SnapshotGuard {
    /// Each handed-off snapshot's slot. The run owns the slot, so one the
    /// runtime drops unrun drops its snapshot too.
    unclaimed: Vec<ClaimSlot>,
    /// Purge expired weak slots when the list doubles what the previous
    /// purge kept, making a burst of handoffs linear in its length.
    purge_at: usize,
    breaches: VecDeque<Instant>,
    last_warned: Option<Instant>,
}

impl SnapshotGuard {
    /// Hold `snapshot` for the run an analysis thread starts, so a breach
    /// can drop it while the run waits for a thread.
    pub(crate) fn hand_off(&mut self, snapshot: VlieDatabase) -> Claim {
        if self.unclaimed.len() >= self.purge_at {
            self.unclaimed
                .retain(|slot| slot.upgrade().is_some_and(|slot| slot.lock().is_some()));
            // Reuse small slot allocations across sequential requests.
            if self.unclaimed.capacity() > 64
                && self.unclaimed.len().saturating_mul(4) < self.unclaimed.capacity()
            {
                self.unclaimed.shrink_to_fit();
            }
            self.purge_at = self
                .unclaimed
                .len()
                .saturating_mul(2)
                .max(MAX_OUTSTANDING_SNAPSHOTS);
        }
        let slot = Arc::new(Mutex::new(Some(snapshot)));
        self.unclaimed.push(Arc::downgrade(&slot));
        Claim(slot)
    }

    /// Drop every snapshot no analysis thread has claimed, and record the
    /// breach at `now`.
    pub(crate) fn breach(&mut self, now: Instant) -> Breach {
        let released = self.release_unclaimed();
        while self
            .breaches
            .front()
            .is_some_and(|&earlier| now.saturating_duration_since(earlier) > BREACH_WINDOW)
        {
            self.breaches.pop_front();
        }
        self.breaches.push_back(now);
        let breaches_in_window = self.breaches.len();
        let warn_user = breaches_in_window >= WARN_BREACH_THRESHOLD
            && self
                .last_warned
                .is_none_or(|prev| now.saturating_duration_since(prev) >= BREACH_WINDOW);
        if warn_user {
            self.last_warned = Some(now);
        }
        Breach {
            released,
            breaches_in_window,
            warn_user,
        }
    }

    /// Release every queued snapshot and reset the handoff list.
    fn release_unclaimed(&mut self) -> usize {
        self.purge_at = MAX_OUTSTANDING_SNAPSHOTS;
        std::mem::take(&mut self.unclaimed)
            .into_iter()
            .filter(Claim::release)
            .count()
    }
}

impl Drop for SnapshotGuard {
    fn drop(&mut self) {
        self.release_unclaimed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// REQ-8796: the third breach within 60 seconds warns, a fourth within
    /// the minute after a warning doesn't, a breach once it passed warns
    /// again, and three breaches spread over more than 60 seconds never do.
    #[test]
    fn three_breaches_within_sixty_seconds_warn_once_a_minute() {
        let t0 = Instant::now();
        let at = |seconds| t0 + Duration::from_secs(seconds);
        let mut guard = SnapshotGuard::default();
        let windows: Vec<(usize, bool)> = [0, 10, 20, 30, 85, 88]
            .into_iter()
            .map(|seconds| {
                let breach = guard.breach(at(seconds));
                (breach.breaches_in_window, breach.warn_user)
            })
            .collect();
        assert_eq!(
            windows,
            [
                (1, false),
                (2, false),
                (3, true),
                (4, false),
                // 30 s and 85 s are still in the window, 0 s to 20 s aren't.
                (2, false),
                (3, true),
            ]
        );

        let mut spread = SnapshotGuard::default();
        assert!(!spread.breach(at(0)).warn_user);
        assert!(!spread.breach(at(30)).warn_user);
        let expired = spread.breach(at(61));
        assert_eq!(expired.breaches_in_window, 2);
        assert!(!expired.warn_user);
    }

    /// Handing off a burst of live snapshots scans at most a geometric
    /// series of slots, and a later purge discards dropped claims.
    #[test]
    fn handoff_purges_only_when_the_slots_double() {
        let db = VlieDatabase::new();
        let mut guard = SnapshotGuard::default();
        let mut live = Vec::new();
        let mut purges = 0;
        for _ in 0..256 {
            let before = guard.purge_at;
            live.push(guard.hand_off(db.clone()));
            if before != guard.purge_at {
                purges += 1;
            }
        }
        assert_eq!(purges, 5);
        drop(live);
        let queued = guard.hand_off(db.clone());
        assert_eq!(guard.unclaimed.len(), 1);
        assert!(guard.unclaimed.capacity() <= 64);
        assert_eq!(guard.purge_at, MAX_OUTSTANDING_SNAPSHOTS);
        assert_eq!(db.outstanding_snapshots(), 1);
        drop(queued);
        assert_eq!(db.outstanding_snapshots(), 0);
    }

    #[test]
    fn handoff_reuses_the_small_slot_allocation_after_purging() {
        let db = VlieDatabase::new();
        let mut guard = SnapshotGuard::default();
        for _ in 0..MAX_OUTSTANDING_SNAPSHOTS {
            drop(guard.hand_off(db.clone()));
        }
        let capacity = guard.unclaimed.capacity();
        assert!(capacity >= MAX_OUTSTANDING_SNAPSHOTS);
        for cycle in 0..4 {
            drop(guard.hand_off(db.clone()));
            assert_eq!(guard.unclaimed.len(), 1, "purge {cycle}");
            assert_eq!(guard.unclaimed.capacity(), capacity, "purge {cycle}");
            for _ in 1..MAX_OUTSTANDING_SNAPSHOTS {
                drop(guard.hand_off(db.clone()));
            }
        }
    }

    /// Ending the workspace releases the queued snapshots before the writer
    /// cancels its revision, even if all analysis threads are busy.
    #[test]
    fn dropping_the_guard_releases_queued_snapshots() {
        let db = VlieDatabase::new();
        let mut guard = SnapshotGuard::default();
        let claim = guard.hand_off(db.clone());
        assert_eq!(db.outstanding_snapshots(), 1);
        drop(guard);
        assert_eq!(db.outstanding_snapshots(), 0);
        assert!(claim.take().is_none());
    }

    /// REQ-8796: a breach drops the snapshot of a run no thread claimed, so
    /// a write needn't wait for one, and leaves the claimed one to the
    /// write's cancellation.
    #[test]
    fn a_breach_drops_only_unclaimed_snapshots() {
        let db = VlieDatabase::new();
        let mut guard = SnapshotGuard::default();
        let queued = guard.hand_off(db.clone());
        let started = guard.hand_off(db.clone());
        let running = started.take().unwrap();
        assert_eq!(db.outstanding_snapshots(), 2);

        assert_eq!(guard.breach(Instant::now()).released, 1);
        assert_eq!(db.outstanding_snapshots(), 1);
        assert!(queued.take().is_none(), "the run finds its snapshot gone");
        drop(running);
        assert_eq!(db.outstanding_snapshots(), 0);
    }
}
