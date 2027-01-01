// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Superseding: a newer request of one method for a document cancels the
//! earlier one still in flight for it (REQ-1355).
//!
//! A [`Superseding`] tracker on `ServerState` keeps the latest request per
//! document. [`Superseding::begin`] hands the new request a [`Ticket`] and
//! supersedes the earlier one, whose [`CancelHandle`] then drops its
//! unclaimed snapshot, stops its worker at the next check and wakes its
//! future, which the executor answers `-32800 RequestCancelled`. Requests for
//! other documents, and requests of other methods for the same document,
//! never touch the tracker.
//!
//! A tracked request stays reachable from the tracker for its whole life:
//! from [`Superseding::begin`] until its future answers or drops, through
//! every rerun an edit gives it. Closing its document ends it the same way a
//! newer request does, so no run of it outlives the document it reads, and a
//! request for the document reopened later never misses it.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gen_lsp_types::Uri;
use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use tokio::sync::oneshot;

use crate::guard::{Claim, ClaimSlot};

/// Cancellation state shared by a request or job, its queued snapshot and
/// its worker.
///
/// [`CancelHandle::supersede`] marks the request cancelled, releases any
/// unclaimed database snapshot waiting for an analysis thread, and wakes the
/// request's future.
#[derive(Clone)]
pub struct CancelHandle(Arc<CancelState>);

struct CancelState {
    cancelled: AtomicBool,
    /// The latest unclaimed snapshot slot of the request, replaced whenever
    /// a run is handed to `vlie-analysis`.
    unclaimed: Mutex<Option<ClaimSlot>>,
    /// Wakes the superseded request's future.
    abort: Mutex<Option<oneshot::Sender<()>>>,
}

impl CancelHandle {
    /// A handle, and the receiver [`Self::supersede`] fires.
    fn new() -> (Self, oneshot::Receiver<()>) {
        let (abort, superseded) = oneshot::channel();
        (Self::with_abort(Some(abort)), superseded)
    }

    fn with_abort(abort: Option<oneshot::Sender<()>>) -> Self {
        Self(Arc::new(CancelState {
            cancelled: AtomicBool::new(false),
            unclaimed: Mutex::new(None),
            abort: Mutex::new(abort),
        }))
    }

    /// A handle for work that no later request supersedes.
    pub(super) fn untracked() -> Self {
        Self::with_abort(None)
    }

    /// Whether the request was cancelled.
    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Acquire)
    }

    /// Record `slot` as the request's unclaimed snapshot, releasing it at
    /// once when the request is already cancelled.
    pub(super) fn track_claim(&self, slot: ClaimSlot) {
        // The mutex guards one `Option<ClaimSlot>` that only a single
        // replace touches, so recovering a poisoned lock exposes no partial
        // update.
        *self.0.unclaimed.lock() = Some(slot);
        if self.is_cancelled() {
            self.release_unclaimed();
        }
    }

    /// Drop the unclaimed snapshot recorded on this handle, if any.
    fn release_unclaimed(&self) {
        // The `unclaimed` lock drops before the claim's own lock is taken,
        // so no two locks are ever held together. Recovering a poisoned
        // lock is safe for the same single-`take` reason as above.
        let slot = self.0.unclaimed.lock().take();
        if let Some(slot) = slot {
            Claim::release(&slot);
        }
    }

    /// Cancel the request's queued or running work without waking its
    /// future, for a future that is already being dropped.
    pub(super) fn cancel_work(&self) {
        self.0.cancelled.store(true, Ordering::Release);
        self.release_unclaimed();
    }

    /// Supersede the request: cancel its work and wake its future.
    fn supersede(&self) {
        self.cancel_work();
        // A single `take` of the sender; a poisoned lock exposes no partial
        // update.
        let abort = self.0.abort.lock().take();
        if let Some(abort) = abort {
            let _ = abort.send(());
        }
    }
}

/// The key two requests share when they name the same document, whatever
/// the spelling of their URIs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum DocumentKey {
    Path(PathBuf),
    Library(String),
    Uri(String),
}

impl DocumentKey {
    fn of(uri: &Uri) -> Self {
        match crate::uri::to_path(uri) {
            Some(path) => Self::Path(vlie_vfs::Vfs::canonical_path(&path)),
            None => crate::uri::library_path(uri)
                .map(Self::Library)
                .unwrap_or_else(|| Self::Uri(uri.0.clone())),
        }
    }
}

/// The request in flight for one document.
struct Latest {
    generation: u64,
    cancel: CancelHandle,
}

#[derive(Default)]
struct Tracked {
    next_generation: u64,
    latest: FxHashMap<DocumentKey, Latest>,
}

/// The latest in-flight request of one method per document, which a newer
/// request of that method for the same document supersedes (REQ-1355).
#[derive(Default)]
pub struct Superseding {
    tracked: Arc<Mutex<Tracked>>,
    /// One completion probe, extracted by the handler before running it.
    #[cfg(any(test, feature = "test-utils"))]
    pub hold_next: Option<oneshot::Sender<CancelHandle>>,
}

impl Superseding {
    /// Track a new request for `uri`, superseding the one in flight for the
    /// same document.
    pub fn begin(&self, uri: &Uri) -> Ticket {
        let key = DocumentKey::of(uri);
        let (cancel, superseded) = CancelHandle::new();
        let (generation, previous) = {
            // The mutex guards a counter and one map insert, neither of
            // which panics, so recovering a poisoned lock keeps the tracker
            // consistent.
            let mut tracked = self.tracked.lock();
            tracked.next_generation += 1;
            let generation = tracked.next_generation;
            let previous = tracked.latest.insert(
                key.clone(),
                Latest {
                    generation,
                    cancel: cancel.clone(),
                },
            );
            (generation, previous)
        };
        if let Some(previous) = previous {
            previous.cancel.supersede();
        }
        Ticket {
            cancel: cancel.clone(),
            superseded,
            done: Done {
                tracked: self.tracked.clone(),
                key,
                generation,
                cancel,
                finished: false,
            },
        }
    }

    /// End the request in flight for `uri`, whose document closed, as a
    /// newer request would: it answers `-32800 RequestCancelled` and runs
    /// no more.
    pub fn did_close(&self, uri: &Uri) {
        let key = DocumentKey::of(uri);
        // One map removal that cannot panic; a poisoned lock leaves the
        // tracker consistent.
        let closed = self.tracked.lock().latest.remove(&key);
        if let Some(closed) = closed {
            closed.cancel.supersede();
        }
    }

    /// How many documents have a request in flight.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn in_flight(&self) -> usize {
        self.tracked.lock().latest.len()
    }
}

/// A tracked request's share of the tracker: its cancellation, the signal
/// that a newer request superseded it, and what untracks it when it ends.
pub struct Ticket {
    pub(super) cancel: CancelHandle,
    pub(super) superseded: oneshot::Receiver<()>,
    pub(super) done: Done,
}

/// Untracks a request when its future ends or drops, and cancels its work
/// when the future drops before it answered, as on `$/cancelRequest`.
pub(super) struct Done {
    tracked: Arc<Mutex<Tracked>>,
    key: DocumentKey,
    generation: u64,
    cancel: CancelHandle,
    finished: bool,
}

impl Done {
    /// The request answered, so dropping this cancels nothing.
    pub(super) fn finish(mut self) {
        self.finished = true;
    }
}

impl Drop for Done {
    fn drop(&mut self) {
        if !self.finished {
            self.cancel.cancel_work();
        }
        // One generation-checked removal that cannot panic; a poisoned lock
        // leaves the tracker consistent.
        let mut tracked = self.tracked.lock();
        if tracked
            .latest
            .get(&self.key)
            .is_some_and(|latest| latest.generation == self.generation)
        {
            tracked.latest.remove(&self.key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equivalent_library_uris_share_one_completion() {
        let tracker = Superseding::default();
        let first = tracker.begin(&Uri::from("vlie-lib:///jdk/Map%24Entry.java"));
        let second = tracker.begin(&Uri::from("vlie-lib:///jdk/Map$Entry.java"));
        assert!(first.cancel.is_cancelled());
        assert!(!second.cancel.is_cancelled());
        assert_eq!(tracker.in_flight(), 1);
        let omitted = tracker.begin(&Uri::from("vlie-lib:/jdk/Map%24Entry.java"));
        assert!(second.cancel.is_cancelled());
        assert!(!omitted.cancel.is_cancelled());
        assert_eq!(tracker.in_flight(), 1);
    }

    /// REQ-1355: `didClose` ends the document's tracked request and
    /// forgets it, and the request ending afterwards removes nothing it no
    /// longer owns, such as a request for the reopened document.
    #[test]
    fn did_close_ends_the_tracked_request() {
        let tracker = Superseding::default();
        let uri = Uri::from("file:///comp/Close.java");
        let mut closed = tracker.begin(&uri);
        assert_eq!(tracker.in_flight(), 1);
        tracker.did_close(&uri);
        assert!(closed.cancel.is_cancelled());
        assert!(closed.superseded.try_recv().is_ok());
        assert_eq!(tracker.in_flight(), 0);
        let reopened = tracker.begin(&uri);
        closed.done.finish();
        assert_eq!(tracker.in_flight(), 1);
        assert!(!reopened.cancel.is_cancelled());
    }

    /// REQ-1355: a second request for the same document supersedes the
    /// first, and the first ending leaves the second tracked.
    #[test]
    fn a_newer_request_for_the_same_document_supersedes_the_first() {
        let tracker = Superseding::default();
        let uri = Uri::from("file:///comp/Twice.java");
        let other = Uri::from("file:///comp/Other.java");
        let mut first = tracker.begin(&uri);
        let unrelated = tracker.begin(&other);
        assert!(!first.cancel.is_cancelled());
        let second = tracker.begin(&uri);
        assert!(first.cancel.is_cancelled());
        assert!(first.superseded.try_recv().is_ok());
        assert!(!unrelated.cancel.is_cancelled());
        drop(first);
        assert_eq!(tracker.in_flight(), 2);
        assert!(!second.cancel.is_cancelled());
    }
}
