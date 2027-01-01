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
pub const MAX_OUTSTANDING_SNAPSHOTS: usize = 16;

/// The window in which repeated breaches warn the user (REQ-8796).
const BREACH_WINDOW: Duration = Duration::from_secs(60);

/// Breaches within the window that warn the user (REQ-8796).
const WARN_BREACH_THRESHOLD: usize = 3;

/// A weak reference to a [`Claim`]'s snapshot slot so a superseding
/// cancellation can drop an unclaimed snapshot before an analysis thread takes
/// it (`REQ-1355`).
pub type ClaimSlot = Weak<Mutex<Option<VlieDatabase>>>;

/// A snapshot handed to an analysis thread, which the thread claims when
/// the run starts, unless the guard or a superseding request dropped it first.
pub struct Claim(Arc<Mutex<Option<VlieDatabase>>>);

impl Claim {
    /// The snapshot, or `None` when the guard or a superseding request dropped
    /// it before the run started.
    pub fn take(self) -> Option<VlieDatabase> {
        // The mutex holds only `Option<VlieDatabase>`, and every caller
        // performs a single `Option::take` with no intermediate state, so no
        // partial update can escape if another thread unwinds.
        self.0.lock().take()
    }

    /// A weak handle to this claim's snapshot slot.
    pub fn slot(&self) -> ClaimSlot {
        Arc::downgrade(&self.0)
    }

    /// Drop the snapshot held in `slot` if no analysis thread has claimed it
    /// yet. Returns whether it released a snapshot.
    pub fn release(slot: &ClaimSlot) -> bool {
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
pub struct Breach {
    /// Snapshots dropped before any analysis thread claimed them.
    pub released: usize,
    /// Breaches within the window, this one included.
    pub breaches_in_window: usize,
    /// Whether this breach warns the user through `window/showMessage`.
    pub warn_user: bool,
}

/// The snapshots handed to analysis threads and the recent breaches
/// (REQ-8796).
#[derive(Default)]
pub struct SnapshotGuard {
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
    /// Unclaimed slots, allocated capacity and next purge threshold.
    #[cfg(feature = "test-utils")]
    pub fn slot_load(&self) -> (usize, usize, usize) {
        (
            self.unclaimed.len(),
            self.unclaimed.capacity(),
            self.purge_at,
        )
    }

    /// Hold `snapshot` for the run an analysis thread starts, so a breach
    /// can drop it while the run waits for a thread.
    pub fn hand_off(&mut self, snapshot: VlieDatabase) -> Claim {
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
    pub fn breach(&mut self, now: Instant) -> Breach {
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
