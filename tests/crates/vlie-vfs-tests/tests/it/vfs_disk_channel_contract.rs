// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, TryRecvError};
use std::sync::{Arc, mpsc};
use std::time::Duration;
use vlie_vfs::ChangeKind;
use vlie_vfs::{OverlayEdit, OverlaySender, RawFileEvent, disk_channel};

fn event(name: &str) -> RawFileEvent {
    RawFileEvent {
        path: PathBuf::from(name),
        kind: ChangeKind::Modified,
    }
}

/// A wake marker is no event and never counts as a drop.
#[test]
fn a_refused_wake_marker_is_not_a_drop() {
    let (tx, rx) = disk_channel(1);
    assert!(tx.send(event("a.java")));
    tx.wake();
    assert_eq!(rx.dropped(), 0);
    assert_eq!(rx.try_recv_event().unwrap().path, PathBuf::from("a.java"));
    assert!(matches!(rx.try_recv_event(), Err(TryRecvError::Empty)));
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

/// Overlay bursts coalesce into a single pending wake marker so they never
/// crowd out disk events, and a steady stream of wakes cannot push
/// `recv_event_timeout` past its deadline.
#[test]
fn overlay_burst_coalesces_wakes_without_dropping_disk_events_or_overrunning_timeout() {
    let (disk_tx, disk_rx) = disk_channel(4);
    let (overlay_tx, _overlay_rx) = mpsc::channel();
    let overlay = OverlaySender::new(overlay_tx, disk_tx.clone());

    for i in 0..100 {
        overlay.send(OverlayEdit::Set {
            file: vlie_core::FileId::new(0),
            content: Arc::from(format!("class A {{ int x = {i}; }}")),
        });
    }
    // Only one of the four disk slots is occupied by the coalesced wake.
    assert!(disk_tx.send(event("a.java")));
    assert!(disk_tx.send(event("b.java")));
    assert!(disk_tx.send(event("c.java")));
    assert_eq!(disk_rx.dropped(), 0);

    // Draining the events clears `wake_pending` so a later overlay queues
    // a fresh wake marker.
    assert_eq!(
        disk_rx.try_recv_event().unwrap().path,
        PathBuf::from("a.java")
    );
    assert_eq!(
        disk_rx.try_recv_event().unwrap().path,
        PathBuf::from("b.java")
    );
    assert_eq!(
        disk_rx.try_recv_event().unwrap().path,
        PathBuf::from("c.java")
    );
    assert!(matches!(disk_rx.try_recv_event(), Err(TryRecvError::Empty)));

    overlay.send(OverlayEdit::Clear {
        file: vlie_core::FileId::new(0),
    });
    for path in ["after1.java", "after2.java", "after3.java"] {
        assert!(disk_tx.send(event(path)));
    }
    assert!(
        !disk_tx.send(event("refused.java")),
        "new overlay wake occupies one slot"
    );
    for path in ["after1.java", "after2.java", "after3.java"] {
        assert_eq!(disk_rx.try_recv_event().unwrap().path, PathBuf::from(path));
    }
    assert!(matches!(disk_rx.try_recv_event(), Err(TryRecvError::Empty)));

    // A continuous wake stream must not spin `recv_event_timeout` past its
    // deadline.
    let stop = Arc::new(AtomicBool::new(false));
    let stop_sender = Arc::clone(&stop);
    let sender = std::thread::spawn(move || {
        while !stop_sender.load(Ordering::Relaxed) {
            overlay.send(OverlayEdit::Clear {
                file: vlie_core::FileId::new(0),
            });
            std::thread::yield_now();
        }
    });

    let err = disk_rx
        .recv_event_timeout(Duration::from_millis(20))
        .unwrap_err();
    stop.store(true, Ordering::Relaxed);
    sender.join().unwrap();

    assert_eq!(err, RecvTimeoutError::Timeout);
}
