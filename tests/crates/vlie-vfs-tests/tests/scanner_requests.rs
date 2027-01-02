// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The scanner's request failures are observed through its own diagnostics.
//! This test binary has one process-local tracing subscriber.

use std::io::{self, Write};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;
use vlie_test_support as _;
use vlie_vfs::{BackgroundScanner, ScanTrigger, SnapshotRequest, Vfs, disk_channel};

struct TraceWriter(Sender<Vec<u8>>);

impl Write for TraceWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .send(bytes.to_vec())
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn await_message(receiver: &Receiver<Vec<u8>>, expected: &str) {
    let mut buffer = Vec::new();
    loop {
        buffer.extend(receiver.recv_timeout(Duration::from_secs(60)).unwrap());
        if String::from_utf8_lossy(&buffer).contains(expected) {
            return;
        }
    }
}

#[test]
fn full_snapshot_queue_and_unanswered_request_do_not_advance_scan_cycle() {
    let (records, observed) = mpsc::channel();
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_writer(move || TraceWriter(records.clone()))
            .with_ansi(false)
            .finish(),
    )
    .unwrap();
    let (requests, pending) = mpsc::sync_channel::<SnapshotRequest>(1);
    let (occupied, _dummy_reply) = mpsc::sync_channel(1);
    requests.send(occupied).unwrap();
    let (walked, walks) = mpsc::channel();
    let (disk, _rx) = disk_channel(8);
    let trigger = ScanTrigger::new();
    let handle = BackgroundScanner::new(
        move || {
            walked.send(()).unwrap();
            Vec::new()
        },
        disk,
        requests,
    )
    .with_trigger(trigger.clone())
    .with_walk_every_n_cycles(2)
    .spawn()
    .unwrap();
    assert!(trigger.scan_now());
    await_message(&observed, "snapshot request queue is full");
    drop(pending.recv_timeout(Duration::from_secs(60)).unwrap());
    assert!(trigger.scan_now());
    let unanswered = pending.recv_timeout(Duration::from_secs(60)).unwrap();
    // The production reply timeout is five seconds. The scanner must
    // skip this pass and continue without considering the request ready.
    await_message(&observed, "did not respond to snapshot request");
    drop(unanswered);
    for _ in 0..2 {
        assert!(trigger.scan_now());
        let reply = pending.recv_timeout(Duration::from_secs(60)).unwrap();
        assert!(walks.try_recv().is_err());
        reply.send(Vfs::new().snapshot_for_scanner()).unwrap();
    }
    walks.recv_timeout(Duration::from_secs(60)).unwrap();
    handle.stop();
}
