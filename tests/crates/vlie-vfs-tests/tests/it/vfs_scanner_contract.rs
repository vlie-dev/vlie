// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, SyncSender};
use vlie_vfs::{Vfs, ChangeKind, scanner::*};
use vlie_vfs::channel::{DiskItem, disk_channel};

fn idle_scanner(snap_tx: SyncSender<SnapshotRequest>) -> BackgroundScanner {
    let (disk_tx, _disk_rx) = disk_channel(8);
    BackgroundScanner::new(Vec::new, disk_tx, snap_tx)
}

#[test]
fn background_walk_logs_roots_and_discovered_count() {
    let dir = tempfile::tempdir().unwrap();
    let roots = vec![dir.path().join("java"), dir.path().join("kotlin")];
    let paths = vec![roots[0].join("A.java"), roots[1].join("B.kt")];
    for path in &paths {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "").unwrap();
    }
    let mut vfs = Vfs::new();
    let known = vfs.intern_file(paths[0].clone(), vlie_vfs::FileLanguage::Java);
    vfs.load_file(known).unwrap();
    let snapshot = vfs.snapshot_for_scanner();
    let (disk_tx, _disk_rx) = disk_channel(8);
    let (snap_tx, _snap_rx) = mpsc::sync_channel(1);
    let mut scanner = BackgroundScanner::new(move || paths.clone(), disk_tx, snap_tx)
        .with_roots(roots.clone());
    let log = tempfile::NamedTempFile::new().unwrap();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(log.reopen().unwrap())
        .with_ansi(false)
        .with_max_level(tracing::Level::DEBUG)
        .with_span_events(tracing_subscriber::fmt::format::FmtSpan::CLOSE)
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        assert!(scanner.walk(&snapshot, &AtomicBool::new(false)));
    });
    let stderr = std::fs::read_to_string(log.path()).unwrap();
    let fields = format!("background_walk{{stage=\"vfs_scan\" root={roots:?} file_count=2}}");
    assert!(
        stderr
            .lines()
            .any(|line| line.contains(&fields) && line.contains("close")),
        "{stderr}"
    );
}

#[test]
fn walk_every_n_cycles_clamps_zero_to_one() {
    let (snap_tx, _snap_rx) = mpsc::sync_channel(8);
    let scanner = idle_scanner(snap_tx).with_walk_every_n_cycles(0);
    assert_eq!(scanner.walk_interval_cycles(), 1);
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

    let (disk_tx, disk_rx) = disk_channel(8);
    let (snap_tx, _snap_rx) = mpsc::sync_channel(1);
    let scanner = BackgroundScanner::new(Vec::new, disk_tx, snap_tx);
    let running = AtomicBool::new(false);
    assert!(scanner.verify_known_files(&snapshot, &running));
    assert!(matches!(disk_rx.try_recv(), Err(mpsc::TryRecvError::Empty)));

    std::fs::write(&path, "class A { int x; }").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    assert!(scanner.verify_known_files(&snapshot, &running));
    let Ok(DiskItem::Event(event)) = disk_rx.try_recv() else {
        panic!("the preserved-mtime edit must be reported");
    };
    assert_eq!(event.kind, ChangeKind::Modified);
}

#[test]
fn scan_now_never_blocks_when_control_channel_is_full() {
    let trigger = ScanTrigger::new();
    let (tx, rx) = mpsc::sync_channel::<Control>(1);
    trigger.listen(tx);
    for _ in 0..16 {
        assert!(trigger.scan_now());
    }
    drop(rx);
    assert!(!trigger.scan_now());
}
