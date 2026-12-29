// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The bounded disk channel every disk event producer feeds, and the
//! overlay sender that wakes a consumer waiting on it.
//!
//! The native watcher and the background scanner send through a
//! [`DiskSender`], which never blocks: an event the full channel refuses is
//! dropped and counted, and the scanner's next pass repairs what it lost. An
//! [`OverlaySender`] queues an editor overlay on its own unbounded channel
//! and then puts a wake marker on the disk channel, so a consumer blocked on
//! disk events, inside a debounce window, returns for the overlay at once.

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError},
};
use std::time::Duration;

use crate::types::{OverlayEdit, RawFileEvent};

/// What travels on the disk channel: an event, or a wake marker an overlay
/// sender leaves so a consumer waiting on disk events looks at overlays.
pub(crate) enum DiskItem {
    Event(RawFileEvent),
    Wake,
}

/// The sending half of a bounded disk channel, which the native watcher and
/// the background scanner share.
#[derive(Clone)]
pub struct DiskSender {
    tx: SyncSender<DiskItem>,
    dropped: Arc<AtomicU64>,
    closed: Arc<AtomicBool>,
}

impl DiskSender {
    /// Queue `event` without blocking. Returns `false` when the event was
    /// not queued: a full channel drops it and counts the drop, and a
    /// channel whose consumer is gone discards it.
    pub fn send(&self, event: RawFileEvent) -> bool {
        match self.tx.try_send(DiskItem::Event(event)) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
                false
            }
            Err(TrySendError::Disconnected(_)) => {
                self.closed.store(true, Ordering::Release);
                false
            }
        }
    }

    /// Whether the receiving half of this disk channel has already been dropped.
    pub fn is_disconnected(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// Wake a consumer waiting on the channel. A full channel already wakes
    /// it, so a refused marker is no loss.
    pub(crate) fn wake(&self) {
        let _ = self.tx.try_send(DiskItem::Wake);
    }

    /// How many events a full channel dropped so far, over every sender of
    /// this channel.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

/// The receiving half of a bounded disk channel.
pub struct DiskReceiver {
    rx: Receiver<DiskItem>,
    dropped: Arc<AtomicU64>,
    closed: Arc<AtomicBool>,
}

impl Drop for DiskReceiver {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
    }
}

impl DiskReceiver {
    /// How many events a full channel dropped so far.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// The shared drop counter, which pipeline metrics report.
    pub(crate) fn drop_counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.dropped)
    }

    /// Wait up to `timeout` for the next event, passing over wake markers.
    ///
    /// # Errors
    ///
    /// Returns `Timeout` when no event arrives in time and `Disconnected`
    /// once every sender is gone.
    ///
    /// A timeout too long to add to the current instant, such as
    /// [`Duration::MAX`], waits without one.
    pub fn recv_event_timeout(&self, timeout: Duration) -> Result<RawFileEvent, RecvTimeoutError> {
        let Some(deadline) = std::time::Instant::now().checked_add(timeout) else {
            loop {
                let item = self.rx.recv().map_err(|_| RecvTimeoutError::Disconnected)?;
                if let DiskItem::Event(event) = item {
                    return Ok(event);
                }
            }
        };
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if let DiskItem::Event(event) = self.rx.recv_timeout(left)? {
                return Ok(event);
            }
        }
    }

    /// The next event already queued, passing over wake markers.
    ///
    /// # Errors
    ///
    /// Returns `Empty` when no event is queued and `Disconnected` once every
    /// sender is gone.
    pub fn try_recv_event(&self) -> Result<RawFileEvent, TryRecvError> {
        loop {
            if let DiskItem::Event(event) = self.rx.try_recv()? {
                return Ok(event);
            }
        }
    }

    pub(crate) fn recv(&self) -> Result<DiskItem, mpsc::RecvError> {
        self.rx.recv()
    }

    pub(crate) fn recv_timeout(&self, timeout: Duration) -> Result<DiskItem, RecvTimeoutError> {
        self.rx.recv_timeout(timeout)
    }

    pub(crate) fn try_recv(&self) -> Result<DiskItem, TryRecvError> {
        self.rx.try_recv()
    }
}

/// Create a bounded disk channel holding at most `capacity` items.
pub fn disk_channel(capacity: usize) -> (DiskSender, DiskReceiver) {
    let (tx, rx) = mpsc::sync_channel(capacity);
    let dropped = Arc::new(AtomicU64::new(0));
    let closed = Arc::new(AtomicBool::new(false));
    (
        DiskSender {
            tx,
            dropped: Arc::clone(&dropped),
            closed: Arc::clone(&closed),
        },
        DiskReceiver {
            rx,
            dropped,
            closed,
        },
    )
}

/// Sends an editor's overlay edits to a [`crate::ChangePipeline`] from any
/// thread, waking the pipeline if it waits on disk events. The sender holds
/// no VFS: the pipeline installs or removes each overlay in the VFS it
/// owns, so a disk event for the file is validated against it (REQ-1085).
#[derive(Clone)]
pub struct OverlaySender {
    tx: mpsc::Sender<OverlayEdit>,
    wake: DiskSender,
}

impl OverlaySender {
    pub(crate) fn new(tx: mpsc::Sender<OverlayEdit>, wake: DiskSender) -> Self {
        Self { tx, wake }
    }

    /// Queue `edit` on the unbounded overlay channel, which never blocks,
    /// and wake the pipeline.
    pub fn send(&self, edit: OverlayEdit) {
        if self.tx.send(edit).is_ok() {
            self.wake.wake();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::types::ChangeKind;

    fn event(name: &str) -> RawFileEvent {
        RawFileEvent {
            path: PathBuf::from(name),
            kind: ChangeKind::Modified,
        }
    }

    /// SPC-0140: every sender of one channel counts what a full channel
    /// drops, and the receiver reads the same count.
    #[test]
    fn a_full_channel_counts_each_drop_across_senders() {
        let (tx, rx) = disk_channel(1);
        let other = tx.clone();
        assert!(tx.send(event("a.java")));
        assert!(!tx.send(event("b.java")));
        assert!(!other.send(event("c.java")));
        assert_eq!(tx.dropped(), 2);
        assert_eq!(rx.dropped(), 2);
    }

    /// A wake marker is no event and never counts as a drop.
    #[test]
    fn a_refused_wake_marker_is_not_a_drop() {
        let (tx, rx) = disk_channel(1);
        assert!(tx.send(event("a.java")));
        tx.wake();
        assert_eq!(rx.dropped(), 0);
        assert!(matches!(rx.try_recv(), Ok(DiskItem::Event(_))));
        assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
    }

    /// REQ-8256: a timeout too long to add to an instant waits without one,
    /// passing over wake markers, instead of panicking.
    #[test]
    fn an_endless_timeout_waits_for_the_next_event() {
        let (tx, rx) = disk_channel(4);
        tx.wake();
        assert!(tx.send(event("a.java")));
        let got = rx.recv_event_timeout(Duration::MAX).unwrap();
        assert_eq!(got.path, PathBuf::from("a.java"));
        drop(tx);
        assert_eq!(
            rx.recv_event_timeout(Duration::MAX).unwrap_err(),
            RecvTimeoutError::Disconnected
        );
    }
}
