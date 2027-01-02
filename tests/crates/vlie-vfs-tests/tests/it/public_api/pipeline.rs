// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use vlie_vfs::{
    ChangeKind, ChangePipeline, FileDurability, FileId, FileLanguage, OverlayEdit,
    SourceRootRegistry, Vfs,
};

#[test]
fn clear_for_unopened_identity_is_counted_without_an_applied_change() {
    let mut vfs = Vfs::new();
    let file = vfs.intern_known_canonical("A.kt".into(), FileLanguage::Kotlin, None);
    let (mut pipeline, senders) = ChangePipeline::new(vfs, SourceRootRegistry::new());
    senders.overlay.send(OverlayEdit::Clear { file });
    senders.overlay.send(OverlayEdit::Clear {
        file: FileId::INVALID,
    });
    assert!(pipeline.drain().is_empty());
    assert_eq!(
        pipeline.metrics().events_received.load(Ordering::Relaxed),
        2
    );
    assert_eq!(pipeline.metrics().events_applied.load(Ordering::Relaxed), 0);
    senders.overlay.send(OverlayEdit::Set {
        file,
        content: Arc::from("fun f() = 0"),
    });
    let changes = pipeline.drain();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].file, file);
    assert_eq!(changes[0].kind, ChangeKind::Modified);
    assert_eq!(changes[0].durability, FileDurability::Low);
    assert_eq!(
        pipeline.metrics().events_received.load(Ordering::Relaxed),
        3
    );
    assert_eq!(pipeline.metrics().events_applied.load(Ordering::Relaxed), 1);
}

#[test]
fn a_disconnected_snapshot_reply_does_not_prevent_later_replies() {
    let (mut pipeline, senders) = ChangePipeline::new(Vfs::new(), SourceRootRegistry::new());
    let (abandoned, rx) = mpsc::sync_channel(1);
    drop(rx);
    senders.snapshot_request_tx.send(abandoned).unwrap();
    let (live, rx) = mpsc::sync_channel(1);
    senders.snapshot_request_tx.send(live).unwrap();
    assert!(pipeline.drain().is_empty());
    assert!(rx.try_recv().unwrap().files.is_empty());
}

#[test]
fn pipeline_view_overlay_targets_primary_and_unread_clear_does_not_delete() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("A.java");
    std::fs::write(&path, "class A {}").unwrap();
    let mut vfs = Vfs::new();
    let file = vfs.intern_file(&path, FileLanguage::Java);
    let view = vfs.add_view(file);
    vfs.load_file(file).unwrap();
    let (mut pipeline, senders) = ChangePipeline::new(vfs, SourceRootRegistry::new());
    senders.overlay.send(OverlayEdit::Set {
        file: view,
        content: Arc::from("class Editor {}"),
    });
    let changes = pipeline.drain();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].file, file);
    assert_eq!(pipeline.vfs().content(view).as_ref(), "class Editor {}");
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    senders.overlay.send(OverlayEdit::Clear { file: view });
    assert!(pipeline.drain().is_empty());
    assert!(!pipeline.vfs().is_deleted(file));
    assert!(pipeline.vfs().is_unread(file));
    assert!(!pipeline.vfs().has_overlay(view));
}

#[test]
fn endless_disk_window_does_not_prevent_overlay_delivery() {
    use std::time::{Duration, Instant};
    use vlie_vfs::{Debouncer, RawFileEvent};
    let mut vfs = Vfs::new();
    let file = vfs.intern_known_canonical("A.kt".into(), FileLanguage::Kotlin, None);
    let now = Instant::now();
    let (mut pipeline, senders) = ChangePipeline::with_clock(
        vfs,
        SourceRootRegistry::new(),
        Debouncer::new(Duration::MAX, 1, Duration::MAX, Duration::MAX),
        move || now,
    );
    assert!(senders.disk.send(RawFileEvent {
        path: "Other.kt".into(),
        kind: ChangeKind::Deleted
    }));
    senders.overlay.send(OverlayEdit::Set {
        file,
        content: Arc::from("class A"),
    });
    let changes = pipeline.process();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].file, file);
    assert_eq!(pipeline.vfs().content(file).as_ref(), "class A");
    assert!(pipeline.drain().is_empty());
}
