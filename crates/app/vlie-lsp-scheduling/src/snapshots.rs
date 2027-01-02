// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Snapshot claims awaiting workers and the bounded breach window.

use std::collections::VecDeque;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use vlie_salsa::VlieDatabase;

use crate::waiting::Waiting;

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
pub(crate) type ClaimSlot = Weak<Mutex<Option<VlieDatabase>>>;

/// A snapshot handed to an analysis thread, which the thread claims when
/// the run starts, unless the guard or a superseding request dropped it first.
pub struct Claim(Arc<Mutex<Option<VlieDatabase>>>);

impl Claim {
    /// The snapshot, or `None` when the guard or a superseding request dropped
    /// it before the run started.
    pub fn take(self) -> Option<VlieDatabase> {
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
pub struct SnapshotGuard {
    /// Each handed-off snapshot's slot. The run owns the slot, so one the
    /// runtime drops unrun drops its snapshot too.
    unclaimed: Waiting<ClaimSlot>,
    breaches: VecDeque<Instant>,
    last_warned: Option<Instant>,
}

impl Default for SnapshotGuard {
    fn default() -> Self {
        Self {
            unclaimed: Waiting::new(MAX_OUTSTANDING_SNAPSHOTS),
            breaches: VecDeque::new(),
            last_warned: None,
        }
    }
}

impl SnapshotGuard {
    /// Hold `snapshot` for the run an analysis thread starts, so a breach
    /// can drop it while the run waits for a thread.
    pub fn hand_off(&mut self, snapshot: VlieDatabase) -> Claim {
        let slot = Arc::new(Mutex::new(Some(snapshot)));
        self.unclaimed.push(Arc::downgrade(&slot), |slot| {
            slot.upgrade().is_some_and(|slot| slot.lock().is_some())
        });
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
        self.unclaimed
            .take()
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
