// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The scanner tracing contract uses an isolated process subscriber.

use std::sync::mpsc;
use std::time::Duration;
use vlie_test_support as _;
use vlie_vfs::{BackgroundScanner, ChangeKind, ScanTrigger, Vfs, disk_channel};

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
    let (disk_tx, disk_rx) = disk_channel(8);
    let (snap_tx, snap_rx) = mpsc::sync_channel(1);
    let scanner =
        BackgroundScanner::new(move || paths.clone(), disk_tx, snap_tx).with_roots(roots.clone());
    let log = tempfile::NamedTempFile::new().unwrap();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(log.reopen().unwrap())
        .with_ansi(false)
        .with_max_level(tracing::Level::DEBUG)
        .with_span_events(tracing_subscriber::fmt::format::FmtSpan::CLOSE)
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();
    let trigger = ScanTrigger::new();
    let handle = scanner
        .with_trigger(trigger.clone())
        .with_walk_every_n_cycles(1)
        .spawn()
        .unwrap();
    assert!(trigger.scan_now());
    snap_rx
        .recv_timeout(Duration::from_secs(60))
        .unwrap()
        .send(snapshot)
        .unwrap();
    let event = disk_rx.recv_event_timeout(Duration::from_secs(60)).unwrap();
    assert_eq!(event.kind, ChangeKind::Created);
    handle.stop();
    let stderr = std::fs::read_to_string(log.path()).unwrap();
    let fields = format!("background_walk{{stage=\"vfs_scan\" root={roots:?} file_count=2}}");
    assert!(
        stderr
            .lines()
            .any(|line| line.contains(&fields) && line.contains("close")),
        "{stderr}"
    );
}
