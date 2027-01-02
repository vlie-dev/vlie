// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use vlie_vfs::{ChangeKind, RawFileEvent, disk_channel};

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

#[test]
fn zero_capacity_channel_refuses_events_without_a_waiting_receiver() {
    use std::sync::mpsc::TryRecvError;
    let (tx, rx) = disk_channel(0);
    assert!(!tx.send(event("A.kt")));
    assert_eq!(tx.dropped(), 1);
    tx.wake();
    assert_eq!(tx.dropped(), 1);
    assert!(matches!(rx.try_recv_event(), Err(TryRecvError::Empty)));
    drop(rx);
    assert!(tx.is_disconnected());
    assert!(!tx.send(event("B.kt")));
    assert_eq!(tx.dropped(), 1);
}

#[test]
fn overlay_sender_does_not_wake_when_its_receiver_is_gone() {
    use std::sync::mpsc;
    use std::sync::mpsc::TryRecvError;
    use vlie_vfs::{FileId, OverlayEdit, OverlaySender};
    let (tx, rx) = disk_channel(1);
    let (overlay_tx, overlay_rx) = mpsc::channel();
    let sender = OverlaySender::new(overlay_tx, tx.clone());
    drop(overlay_rx);
    sender.send(OverlayEdit::Clear {
        file: FileId::new(0),
    });
    assert!(matches!(rx.try_recv_event(), Err(TryRecvError::Empty)));
    assert!(tx.send(event("A.kt")));
    assert_eq!(
        rx.try_recv_event().unwrap().path,
        std::path::Path::new("A.kt")
    );
}
