// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant, SystemTime};
use vlie_vfs::{
    BackgroundScanner, ChangeKind, KnownFileScan, ScanTrigger, SnapshotRequest, Vfs, disk_channel,
    scan_known_files_with_errors,
};

fn idle_scanner(snap_tx: SyncSender<SnapshotRequest>) -> BackgroundScanner {
    let (disk_tx, _disk_rx) = disk_channel(8);
    BackgroundScanner::new(Vec::new, disk_tx, snap_tx)
}

#[cfg(unix)]
#[test]
fn known_scan_distinguishes_unreadable_sources_from_absence() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let locked = dir.join("Locked.java");
    let missing = dir.join("Missing.kt");
    let parent = dir.join("parent");
    std::fs::create_dir(&parent).unwrap();
    let replaced = parent.join("Replaced.java");
    let mut vfs = Vfs::new();
    for path in [&locked, &missing, &replaced] {
        std::fs::write(path, "class A {}").unwrap();
        let id = vfs.intern_file(path, vlie_vfs::FileLanguage::from_path(path));
        vfs.load_file(id).unwrap();
    }
    let snapshot = vfs.snapshot_for_scanner();
    std::fs::remove_file(&missing).unwrap();
    std::fs::remove_file(&replaced).unwrap();
    std::fs::remove_dir(&parent).unwrap();
    std::fs::write(&parent, "replacement").unwrap();
    let permissions = locked.metadata().unwrap().permissions();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o0)).unwrap();
    let denied = std::fs::read(&locked).is_err();
    let KnownFileScan { events, unread } = scan_known_files_with_errors(&snapshot);
    std::fs::set_permissions(&locked, permissions).unwrap();
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .any(|e| e.path == missing && e.kind == ChangeKind::Deleted)
    );
    assert!(
        events
            .iter()
            .any(|e| e.path == replaced && e.kind == ChangeKind::Deleted)
    );
    if denied {
        assert_eq!(unread, vec![locked]);
    }
    assert!(scan_known_files_with_errors(&snapshot).unread.is_empty());
}

#[test]
fn dropping_scanner_handle_terminates_sleeping_thread_promptly() {
    let (snap_tx, snap_rx) = mpsc::sync_channel(8);
    let handle = idle_scanner(snap_tx)
        .with_interval(Duration::from_secs(3600))
        .spawn()
        .unwrap();

    drop(handle);

    // When the scanner thread exits, it drops `snapshot_request_tx`, so
    // `snap_rx` disconnects instead of waiting out the hour.
    let result = snap_rx.recv_timeout(Duration::from_secs(60));
    assert!(
        matches!(result, Err(RecvTimeoutError::Disconnected)),
        "expected scanner thread to drop snapshot channel on handle drop, got {result:?}"
    );
}

#[test]
fn stop_signals_and_joins_sleeping_thread_promptly() {
    let (snap_tx, snap_rx) = mpsc::sync_channel(8);
    let handle = idle_scanner(snap_tx)
        .with_interval(Duration::from_secs(3600))
        .spawn()
        .unwrap();
    handle.stop();
    assert!(matches!(
        snap_rx.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
}

/// A triggered scanner waits for its trigger, and stops when its handle
/// drops even though the trigger still holds its control channel.
#[test]
fn a_triggered_scanner_runs_one_pass_per_trigger_and_stops_with_its_handle() {
    let (snap_tx, snap_rx) = mpsc::sync_channel::<SnapshotRequest>(8);
    let trigger = ScanTrigger::new();
    assert!(!trigger.scan_now(), "no scanner listens yet");
    let handle = idle_scanner(snap_tx)
        .with_trigger(trigger.clone())
        .spawn()
        .unwrap();
    assert!(matches!(snap_rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
    assert!(trigger.scan_now());
    let reply = snap_rx.recv_timeout(Duration::from_secs(60)).unwrap();
    drop(reply);
    drop(handle);
    let result = snap_rx.recv_timeout(Duration::from_secs(60));
    assert!(matches!(result, Err(RecvTimeoutError::Disconnected)));
}

#[test]
fn disconnected_snapshot_channel_terminates_scanner_loop() {
    let (snap_tx, snap_rx) = mpsc::sync_channel(8);
    drop(snap_rx);
    let trigger = ScanTrigger::new();
    let handle = idle_scanner(snap_tx)
        .with_trigger(trigger.clone())
        .spawn()
        .unwrap();
    assert!(trigger.scan_now());
    // The pass finds the snapshot channel gone and ends the thread on
    // its own, before anything asks it to stop.
    let deadline = Instant::now() + Duration::from_secs(60);
    while !handle.is_finished() {
        assert!(
            Instant::now() < deadline,
            "a gone snapshot channel never ended the scanner"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    handle.stop();
}

#[test]
fn scan_known_files_reports_directory_replacement_even_with_changed_mtime() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = Vfs::canonical_path(&tmp.path().join("Replaced.java"));
    std::fs::write(&path, "class Replaced {}").unwrap();

    let mut vfs = Vfs::new();
    let id = vfs.intern_file(&path, vlie_vfs::FileLanguage::Java);
    vfs.load_file(id).unwrap();
    let mut snapshot = vfs.snapshot_for_scanner();
    // Force a distinct stored mtime so a metadata-first check would see an
    // mtime change and wrongly classify the replacement directory as Modified.
    snapshot.files[0].mtime = Some(SystemTime::UNIX_EPOCH);

    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();

    let KnownFileScan { events, unread } = scan_known_files_with_errors(&snapshot);
    assert!(events.is_empty(), "expected no events, got {events:?}");
    assert_eq!(unread, vec![path]);
}

#[test]
fn scanner_skips_open_overlay_and_reports_oversized_closed_file() {
    let tmp = tempfile::tempdir().unwrap();
    let opened = tmp.path().join("Open.kt");
    let large = tmp.path().join("Large.java");
    std::fs::write(&opened, "old").unwrap();
    std::fs::write(&large, "old").unwrap();
    let mut vfs = vlie_vfs::Vfs::new().with_max_file_size(3);
    let id_opened = vfs.intern_file(&opened, vlie_vfs::FileLanguage::Kotlin);
    let id_large = vfs.intern_file(&large, vlie_vfs::FileLanguage::Java);
    vfs.load_file(id_opened).unwrap();
    vfs.load_file(id_large).unwrap();
    assert!(vfs.set_overlay(id_opened, "editor"));
    std::fs::remove_file(&opened).unwrap();
    std::fs::write(&large, "longer").unwrap();
    let snapshot = vfs.snapshot_for_scanner();
    let scan = vlie_vfs::scan_known_files_with_errors(&snapshot);
    assert!(scan.unread.is_empty());
    assert_eq!(scan.events.len(), 1);
    assert_eq!(scan.events[0].path, vlie_vfs::Vfs::canonical_path(&large));
    assert_eq!(scan.events[0].kind, vlie_vfs::ChangeKind::Modified);
}

#[test]
fn scanner_reports_lazy_unverified_undecodable_bytes_even_with_matching_hash() {
    let tmp = tempfile::tempdir().unwrap();
    let malformed = tmp.path().join("Malformed.java");
    let valid = tmp.path().join("Valid.kt");
    std::fs::write(&malformed, b"a\xff").unwrap();
    std::fs::write(&valid, "a").unwrap();
    let mut vfs = vlie_vfs::Vfs::new();
    let malformed_id = vfs
        .intern_lazy(
            &malformed,
            vlie_vfs::FileLanguage::Java,
            vlie_core::ContentHash::of("a\u{FFFD}"),
            malformed.metadata().unwrap().modified().ok(),
        )
        .unwrap();
    vfs.intern_lazy(
        &valid,
        vlie_vfs::FileLanguage::Kotlin,
        vlie_core::ContentHash::of("a"),
        valid.metadata().unwrap().modified().ok(),
    )
    .unwrap();
    let scan = vlie_vfs::scan_known_files_with_errors(&vfs.snapshot_for_scanner());
    assert!(scan.unread.is_empty());
    assert_eq!(scan.events.len(), 1);
    assert_eq!(
        scan.events[0].path,
        vlie_vfs::Vfs::canonical_path(&malformed)
    );
    assert_eq!(scan.events[0].kind, vlie_vfs::ChangeKind::Modified);
    assert!(!vfs.has_loaded_text(malformed_id));
    // Unknown mtime must also trigger re-verification of the known hash.
    vfs.intern_lazy(
        &valid,
        vlie_vfs::FileLanguage::Kotlin,
        vlie_core::ContentHash::of("a"),
        None,
    )
    .unwrap();
    assert_eq!(
        vlie_vfs::scan_known_files_with_errors(&vfs.snapshot_for_scanner())
            .events
            .len(),
        2
    );
}

#[cfg(unix)]
#[test]
fn source_names_canonicalize_symlink_ancestors_and_vanished_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("real");
    std::fs::create_dir(&root).unwrap();
    let alias = tmp.path().join("alias");
    std::os::unix::fs::symlink(&root, &alias).unwrap();
    let existing = root.join("A.java");
    std::fs::write(&existing, "class A {}").unwrap();
    let names = vlie_vfs::scan_source_names([alias.join("A.java"), alias.join("Gone.kt")])
        .collect::<Vec<_>>();
    let canonical = root.canonicalize().unwrap();
    assert_eq!(names, [canonical.join("A.java"), canonical.join("Gone.kt")]);
}
