// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::mpsc::{self, SyncSender};
use std::time::Duration;
use vlie_vfs::{
    BackgroundScanner, ChangeKind, ScanTrigger, SnapshotRequest, Vfs, disk_channel,
    scan_known_files_with_errors,
};

fn idle_scanner(snap_tx: SyncSender<SnapshotRequest>) -> BackgroundScanner {
    let (disk_tx, _disk_rx) = disk_channel(8);
    BackgroundScanner::new(Vec::new, disk_tx, snap_tx)
}

#[test]
fn walk_every_n_cycles_clamps_zero_to_one() {
    for (interval, expected) in [(0, 1), (2, 2), (3, 3)] {
        let (snap_tx, snap_rx) = mpsc::sync_channel(8);
        let (walked, walks) = mpsc::channel();
        let trigger = ScanTrigger::new();
        let (disk, _rx) = disk_channel(8);
        let handle = BackgroundScanner::new(
            move || {
                walked.send(()).unwrap();
                Vec::new()
            },
            disk,
            snap_tx,
        )
        .with_walk_every_n_cycles(interval)
        .with_trigger(trigger.clone())
        .spawn()
        .unwrap();
        for cycle in 1..=expected {
            assert!(trigger.scan_now());
            let reply = snap_rx.recv_timeout(Duration::from_secs(60)).unwrap();
            assert!(
                walks.try_recv().is_err(),
                "discovery ran before cycle {cycle}"
            );
            reply.send(Vfs::new().snapshot_for_scanner()).unwrap();
        }
        walks.recv_timeout(Duration::from_secs(60)).unwrap();
        handle.stop();
    }
}

/// REQ-1095: an edit that keeps the file's modification time is found by
/// its content, and a file whose text matches is not reported.
#[test]
fn a_pass_reports_an_edit_that_kept_its_modification_time() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("A.java");
    std::fs::write(&path, "class A {}").unwrap();
    let mut vfs = Vfs::new();
    let id = vfs.intern_file(path.clone(), vlie_vfs::FileLanguage::Java);
    vfs.load_file(id).unwrap();
    let snapshot = vfs.snapshot_for_scanner();
    let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();

    let scan = scan_known_files_with_errors(&snapshot);
    assert!(scan.events.is_empty());
    assert!(scan.unread.is_empty());

    std::fs::write(&path, "class A { int x; }").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    let scan = scan_known_files_with_errors(&snapshot);
    assert!(scan.unread.is_empty());
    assert_eq!(scan.events.len(), 1);
    let event = &scan.events[0];
    assert_eq!(event.kind, ChangeKind::Modified);
}

#[test]
fn scan_now_never_blocks_when_control_channel_is_full() {
    let trigger = ScanTrigger::new();
    let (tx, rx) = mpsc::sync_channel(1);
    let handle = idle_scanner(tx)
        .with_trigger(trigger.clone())
        .spawn()
        .unwrap();
    assert!(trigger.scan_now());
    let held_reply = rx.recv_timeout(Duration::from_secs(60)).unwrap();
    for _ in 0..16 {
        assert!(trigger.scan_now());
    }
    handle.stop();
    drop(held_reply);
    assert!(!trigger.scan_now());
}
