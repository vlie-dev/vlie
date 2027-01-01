// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How `ChangePipeline::process` orders overlays and disk batches: an
//! overlay never waits on a disk window, a steady stream of overlays or of
//! disk events never holds a closed batch back, and a directory event
//! rescans the files under it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use tempfile::TempDir;
use vlie_vfs::{
    ChangeEvent, ChangeKind, ChangePipeline, Debouncer, FileDurability, FileLanguage, OverlayEdit,
    RawFileEvent, SourceRootRegistry, Vfs,
};

/// A debouncer whose window outlasts any test, so a batch closes only when
/// a test drains it or waits it out on purpose.
fn patient() -> Debouncer {
    Debouncer::new(
        Duration::from_secs(600),
        50,
        Duration::from_secs(600),
        Duration::from_secs(600),
    )
}

fn java_file(dir: &TempDir, name: &str, text: &str) -> PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, text).expect("the temporary directory takes a file");
    Vfs::canonical_path(&path)
}

fn modified(path: &Path) -> ChangeEvent {
    ChangeEvent::Disk(RawFileEvent {
        path: path.to_path_buf(),
        kind: ChangeKind::Modified,
    })
}

/// REQ-1088: an overlay that arrives while `process` waits out an open disk
/// batch returns at once, without waiting for the batch, and the batch stays
/// open for a later call.
#[test]
fn an_overlay_interrupts_a_disk_batch_wait() {
    let tmp = TempDir::new().unwrap();
    let edited = java_file(&tmp, "Edited.java", "class Edited {}");
    let saved = java_file(&tmp, "Saved.java", "class Saved {}");
    let mut vfs = Vfs::new();
    let edited_id = vfs.intern_file(edited, FileLanguage::Java);
    let saved_id = vfs.intern_file(saved.clone(), FileLanguage::Java);
    let overlay = OverlayEdit::Set {
        file: edited_id,
        content: "class Edited { int x; }".into(),
    };
    let (mut pipeline, senders) =
        ChangePipeline::with_debouncer(vfs, SourceRootRegistry::new(), patient());

    std::fs::write(&saved, "class Saved { int y; }").unwrap();
    pipeline.submit(modified(&saved));

    // The overlay arrives whenever the thread runs: before the call, during
    // its first look at the channels or while it waits. Each order returns
    // the overlay at once.
    let overlay_tx = senders.overlay;
    let sender = std::thread::spawn(move || overlay_tx.send(overlay));
    let start = Instant::now();
    let mut changes = pipeline.process();
    while changes.is_empty() {
        assert!(start.elapsed() < Duration::from_secs(300));
        changes = pipeline.process();
    }
    sender.join().unwrap();

    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].file, edited_id);
    assert_eq!(changes[0].durability, FileDurability::Low);

    // The disk batch kept its event.
    let changes = pipeline.drain();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].file, saved_id);
}

/// REQ-1088, REQ-8255: overlays sent from another thread, one after each
/// call takes the last, each return from a call long before the open
/// batch's ten-minute window, whichever look at the channels their wake
/// marker meets, so none waits behind a consumed marker.
#[test]
fn every_overlay_returns_whenever_its_wake_marker_arrives() {
    let tmp = TempDir::new().unwrap();
    let edited = java_file(&tmp, "Edited.java", "class Edited {}");
    let saved = java_file(&tmp, "Saved.java", "class Saved {}");
    let mut vfs = Vfs::new();
    let edited_id = vfs.intern_file(edited, FileLanguage::Java);
    let (mut pipeline, senders) =
        ChangePipeline::with_debouncer(vfs, SourceRootRegistry::new(), patient());
    std::fs::write(&saved, "class Saved { int y; }").unwrap();
    pipeline.submit(modified(&saved));

    const ROUNDS: usize = 200;
    let (taken_tx, taken_rx) = mpsc::channel::<()>();
    let overlay_tx = senders.overlay;
    let sender = std::thread::spawn(move || {
        for round in 0..ROUNDS {
            overlay_tx.send(OverlayEdit::Set {
                file: edited_id,
                content: Arc::from(format!("class Edited {{ int x{round}; }}")),
            });
            if taken_rx.recv().is_err() {
                return;
            }
        }
    });

    let start = Instant::now();
    let mut returned = 0;
    while returned < ROUNDS {
        let changes = pipeline.process();
        let overlays = changes.iter().filter(|c| c.file == edited_id).count();
        for _ in 0..overlays {
            returned += 1;
            let _ = taken_tx.send(());
        }
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "hang guard: only {returned} of {ROUNDS} overlays returned"
        );
    }
    drop(taken_tx);
    sender.join().unwrap();
    assert_eq!(pipeline.drain().len(), 1, "the disk batch retained its event");
}

/// REQ-1088, REQ-8259: overlays queued before every call return at once,
/// and the disk batch that opened meanwhile is still validated once its
/// window closes, so a steady stream of edits starves no disk change.
#[test]
fn queued_overlays_on_every_call_do_not_starve_disk_events() {
    let tmp = TempDir::new().unwrap();
    let edited = java_file(&tmp, "Edited.java", "class Edited {}");
    let saved = java_file(&tmp, "Saved.java", "class Saved {}");
    let mut vfs = Vfs::new();
    let edited_id = vfs.intern_file(edited, FileLanguage::Java);
    let saved_id = vfs.intern_file(saved.clone(), FileLanguage::Java);
    let window = Duration::from_millis(30);
    let debouncer = Debouncer::new(window, 50, window, window);
    let opened = Instant::now();
    let ticks = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let (mut pipeline, _senders) = ChangePipeline::with_clock(
        vfs,
        SourceRootRegistry::new(),
        debouncer,
        {
            let ticks = Arc::clone(&ticks);
            move || opened + Duration::from_millis(ticks.load(Ordering::Relaxed))
        },
    );
    std::fs::write(&saved, "class Saved { int y; }").unwrap();
    pipeline.submit(modified(&saved));

    let mut calls = 0u32;
    let disk_change = loop {
        calls += 1;
        ticks.store(u64::from(calls - 1), Ordering::Relaxed);
        pipeline.submit(ChangeEvent::Overlay(OverlayEdit::Set {
            file: edited_id,
            content: Arc::from(format!("class Edited {{ int x{calls}; }}")),
        }));
        let changes = pipeline.process();
        assert!(
            changes.iter().any(|c| c.file == edited_id),
            "a queued overlay returns from every call"
        );
        let disk = changes.into_iter().find(|c| c.file == saved_id);
        if u64::from(calls - 1) < window.as_millis() as u64 {
            assert!(disk.is_none(), "batch closed before its deadline");
        } else {
            break disk.expect("disk batch closes exactly at its controlled deadline");
        }
    };
    assert_eq!(disk_change.kind, ChangeKind::Modified);
}

/// REQ-8256: a producer that keeps the disk channel busy without a pause
/// can't hold a batch past its hard deadline: each call takes a bounded
/// share of the queue, looks at the deadline, and validates the batch.
#[test]
fn sustained_disk_traffic_still_closes_each_batch() {
    let tmp = TempDir::new().unwrap();
    let saved = java_file(&tmp, "Saved.java", "class Saved {}");
    let mut vfs = Vfs::new();
    let saved_id = vfs.intern_file(saved.clone(), FileLanguage::Java);
    vfs.load_file(saved_id).unwrap();
    let window = Duration::from_millis(20);
    let debouncer = Debouncer::new(window, 50, window, Duration::from_millis(100));
    let (mut pipeline, senders) =
        ChangePipeline::with_debouncer(vfs, SourceRootRegistry::new(), debouncer);
    std::fs::write(&saved, "class Saved { int y; }").unwrap();

    let stop = Arc::new(AtomicBool::new(false));
    let flood = {
        let stop = Arc::clone(&stop);
        let disk = senders.disk;
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                disk.send(RawFileEvent {
                    path: saved.clone(),
                    kind: ChangeKind::Modified,
                });
            }
        })
    };

    let start = Instant::now();
    let change = loop {
        if let Some(change) = pipeline.process().into_iter().find(|c| c.file == saved_id) {
            break change;
        }
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "hang guard: a flooded channel never closed a batch"
        );
    };
    stop.store(true, Ordering::SeqCst);
    flood.join().unwrap();
    assert_eq!(&*change.new_content, "class Saved { int y; }");
}

/// REQ-1085: an editor that holds only the overlay sender, and no VFS, sets
/// an overlay the pipeline installs in the VFS it owns, so a changed disk
/// event for the same file, in the same call or a later one, is ignored and
/// the editor's text stays.
#[test]
fn a_disk_event_for_a_file_overlaid_through_the_sender_is_ignored() {
    let tmp = TempDir::new().unwrap();
    let path = java_file(&tmp, "Open.java", "class Open {}");
    let mut vfs = Vfs::new();
    let file = vfs.intern_file(path.clone(), FileLanguage::Java);
    vfs.load_file(file).unwrap();
    let (mut pipeline, senders) = ChangePipeline::new(vfs, SourceRootRegistry::new());

    senders.overlay.send(OverlayEdit::Set {
        file,
        content: "class Open { int editor; }".into(),
    });
    std::fs::write(&path, "class Open { int disk; }").unwrap();
    pipeline.submit(modified(&path));
    let changes = pipeline.drain();

    assert_eq!(changes.len(), 1, "the disk event must be ignored");
    assert_eq!(changes[0].file, file);
    assert_eq!(&*changes[0].new_content, "class Open { int editor; }");
    assert_eq!(changes[0].durability, FileDurability::Low);
    assert!(pipeline.vfs().has_overlay(file));

    std::fs::write(&path, "class Open { int later; }").unwrap();
    pipeline.submit(modified(&path));
    assert!(pipeline.drain().is_empty(), "a later disk event is ignored");
    assert_eq!(&*pipeline.vfs().content(file), "class Open { int editor; }");
}

/// REQ-1085: clearing an overlay through the sender alone reverts the file
/// to what the disk holds now, edits the overlay hid included, and disk
/// events for the file are validated again from then on.
#[test]
fn clearing_an_overlay_through_the_sender_reverts_to_the_disk() {
    let tmp = TempDir::new().unwrap();
    let path = java_file(&tmp, "Open.java", "class Open {}");
    let mut vfs = Vfs::new();
    let file = vfs.intern_file(path.clone(), FileLanguage::Java);
    vfs.load_file(file).unwrap();
    let (mut pipeline, senders) = ChangePipeline::new(vfs, SourceRootRegistry::new());
    senders.overlay.send(OverlayEdit::Set {
        file,
        content: "class Open { int editor; }".into(),
    });
    std::fs::write(&path, "class Open { int saved; }").unwrap();
    pipeline.submit(modified(&path));
    assert_eq!(pipeline.drain().len(), 1);

    senders.overlay.send(OverlayEdit::Clear { file });
    let changes = pipeline.drain();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].kind, ChangeKind::Modified);
    assert_eq!(&*changes[0].new_content, "class Open { int saved; }");
    assert_eq!(changes[0].durability, FileDurability::Medium);
    assert!(!pipeline.vfs().has_overlay(file));

    std::fs::write(&path, "class Open { int after; }").unwrap();
    pipeline.submit(modified(&path));
    let changes = pipeline.drain();
    assert_eq!(changes.len(), 1, "disk events count again after the clear");
    assert_eq!(&*changes[0].new_content, "class Open { int after; }");

    // A file deleted while the overlay held it leaves when the overlay does.
    senders.overlay.send(OverlayEdit::Set {
        file,
        content: "class Open { int editor; }".into(),
    });
    std::fs::remove_file(&path).unwrap();
    senders.overlay.send(OverlayEdit::Clear { file });
    let changes = pipeline.drain();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[1].kind, ChangeKind::Deleted);
    assert!(pipeline.vfs().is_deleted(file));
}

/// REQ-1095: a background scanner's snapshot request that arrives while
/// `process` waits out an open disk batch is answered far inside the
/// scanner's five-second timeout, however long the batch's window is, so
/// the scanner's pass runs with no further disk event.
#[test]
fn a_snapshot_request_is_answered_during_a_long_disk_window() {
    let tmp = TempDir::new().unwrap();
    let saved = java_file(&tmp, "Saved.java", "class Saved {}");
    let mut vfs = Vfs::new();
    let saved_id = vfs.intern_file(saved.clone(), FileLanguage::Java);
    vfs.load_file(saved_id).unwrap();
    let (mut pipeline, senders) =
        ChangePipeline::with_debouncer(vfs, SourceRootRegistry::new(), patient());
    pipeline.submit(modified(&saved));

    let stop = Arc::new(AtomicBool::new(false));
    let (waiting_tx, waiting_rx) = mpsc::channel::<()>();
    let writer = {
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                let _ = waiting_tx.send(());
                pipeline.process();
            }
        })
    };

    // Each request is sent once the writer is inside a call, after the
    // call's first look at the snapshot channel or just before it; either
    // way the call must answer it while it waits.
    for round in 0..5 {
        waiting_rx
            .recv_timeout(Duration::from_secs(60))
            .expect("the writer calls process");
        std::thread::sleep(Duration::from_millis(20));
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        senders.snapshot_request_tx.send(reply_tx).unwrap();
        let snapshot = reply_rx
            .recv_timeout(Duration::from_secs(4))
            .unwrap_or_else(|_| panic!("request {round} waited out the disk window"));
        assert_eq!(snapshot.files.len(), 1);
        // End the writer's call so the next round meets a fresh one.
        senders.overlay.send(OverlayEdit::Set {
            file: saved_id,
            content: Arc::from(format!("class Saved {{ int x{round}; }}")),
        });
    }
    stop.store(true, Ordering::SeqCst);
    senders.overlay.send(OverlayEdit::Set {
        file: saved_id,
        content: "class Saved {}".into(),
    });
    writer.join().unwrap();
}

/// REQ-8259: a deletion the VFS reports reaches the pipeline as one
/// deletion, and a repeated report of it is dropped as a duplicate.
#[test]
fn a_reported_deletion_is_validated_exactly_once() {
    let tmp = TempDir::new().unwrap();
    let path = java_file(&tmp, "Gone.java", "class Gone {}");
    let mut vfs = Vfs::new();
    let id = vfs.intern_file(path.clone(), FileLanguage::Java);
    vfs.load_file(id).unwrap();
    let (mut pipeline, _senders) = ChangePipeline::new(vfs, SourceRootRegistry::new());

    std::fs::remove_file(&path).unwrap();
    let event = pipeline
        .vfs()
        .notify_disk_change(&path, ChangeKind::Deleted)
        .unwrap();
    pipeline.submit(event);
    let changes = pipeline.drain();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].file, id);
    assert_eq!(changes[0].kind, ChangeKind::Deleted);
    assert!(pipeline.vfs().is_deleted(id));

    let again = pipeline
        .vfs()
        .notify_disk_change(&path, ChangeKind::Deleted)
        .unwrap();
    pipeline.submit(again);
    assert!(pipeline.drain().is_empty());
}

/// SPC-0140: a created directory, as the native watcher reports a root to
/// rescan after an error, verifies every file under it, reports the ones
/// the VFS lacks and deletes the ones gone from disk; a deleted directory
/// deletes every file under it.
#[test]
fn a_directory_event_rescans_its_source_files() {
    let tmp = TempDir::new().unwrap();
    let root = Vfs::canonical_path(tmp.path());
    let pkg = root.join("pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    let known = java_file(&tmp, "pkg/Known.java", "class Known {}");
    let lost = java_file(&tmp, "pkg/Lost.java", "class Lost {}");
    let mut vfs = Vfs::new();
    let known_id = vfs.intern_file(known.clone(), FileLanguage::Java);
    vfs.load_file(known_id).unwrap();
    let lost_id = vfs.intern_file(lost.clone(), FileLanguage::Java);
    vfs.load_file(lost_id).unwrap();
    let (mut pipeline, _senders) = ChangePipeline::new(vfs, SourceRootRegistry::new());

    std::fs::write(&known, "class Known { int x; }").unwrap();
    std::fs::remove_file(&lost).unwrap();
    let missed = java_file(&tmp, "pkg/Missed.java", "class Missed {}");
    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path: root,
        kind: ChangeKind::Created,
    }));
    let mut changes: Vec<(PathBuf, ChangeKind)> = pipeline
        .drain()
        .into_iter()
        .map(|c| (pipeline.vfs().file_path(c.file).to_path_buf(), c.kind))
        .collect();
    changes.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        changes,
        [
            (known.clone(), ChangeKind::Modified),
            (lost, ChangeKind::Deleted),
            (missed.clone(), ChangeKind::Created),
        ]
    );

    std::fs::remove_dir_all(&pkg).unwrap();
    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path: pkg,
        kind: ChangeKind::Deleted,
    }));
    let mut deleted: Vec<PathBuf> = pipeline
        .drain()
        .into_iter()
        .filter(|c| c.kind == ChangeKind::Deleted)
        .map(|c| pipeline.vfs().file_path(c.file).to_path_buf())
        .collect();
    deleted.sort();
    assert_eq!(deleted, [known, missed]);
}
