// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::mpsc;

use std::path::PathBuf;
use std::time::Duration;
use vlie_vfs::disk_channel;
use vlie_vfs::{ChangeKind, Debouncer, RawFileEvent, spawn_disk_batcher};

fn event(name: &str, kind: ChangeKind) -> RawFileEvent {
    RawFileEvent {
        path: PathBuf::from(name),
        kind,
    }
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// The batcher thread hands over each coalesced batch, ignores wake
/// markers, and ends once every sender is gone.
#[test]
fn the_batcher_emits_coalesced_batches_and_ends_with_its_senders() {
    let (tx, rx) = disk_channel(16);
    let (out_tx, out_rx) = mpsc::channel();
    let handle = spawn_disk_batcher(rx, Debouncer::new(ms(1), 50, ms(1), ms(1)), move |b| {
        out_tx.send(b).is_ok()
    })
    .unwrap();
    tx.wake();
    tx.send(event("/w/A.java", ChangeKind::Created));
    tx.send(event("/w/A.java", ChangeKind::Modified));
    let batch = out_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0].kind, ChangeKind::Created);
    drop(tx);
    handle.join().unwrap();
}

#[test]
fn batcher_stops_when_consumer_refuses_a_batch() {
    let (tx, rx) = disk_channel(2);
    let (emitted, observed) = std::sync::mpsc::channel();
    let worker = spawn_disk_batcher(
        rx,
        Debouncer::new(Duration::ZERO, 0, Duration::ZERO, Duration::ZERO),
        move |events| {
            emitted.send(events).unwrap();
            false
        },
    )
    .unwrap();
    assert!(tx.send(event("A.kt", ChangeKind::Created)));
    assert_eq!(observed.recv().unwrap()[0].kind, ChangeKind::Created);
    worker.join().unwrap();
    assert!(tx.is_disconnected());
    assert!(!tx.send(event("B.kt", ChangeKind::Modified)));
}
