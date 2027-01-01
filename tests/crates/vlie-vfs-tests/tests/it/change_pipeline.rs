// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration tests for the VFS change pipeline.
//!
//! Tests the full flow: disk events → pipeline validation → ValidatedChange,
//! overlay priority over disk, hash-based deduplication, backpressure, and
//! NativeWatcher event detection.

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use tempfile::TempDir;
use vlie_vfs::{
    BackgroundScanner, ChangeEvent, ChangeKind, ChangePipeline, DISK_EVENT_CHANNEL_CAPACITY,
    Debouncer, ExclusionSet, FileDurability, FileLanguage, OverlayEdit, RawFileEvent, ScanTrigger,
    SourceRootId, SourceRootRegistry, Vfs,
};

fn pipeline_over_dir(tmp: &TempDir) -> ChangePipeline {
    let vfs = Vfs::new();
    let mut registry = SourceRootRegistry::new();
    registry.add(
        tmp.path().to_path_buf(),
        SourceRootId::new(0),
        FileDurability::Medium,
    );
    let (pipeline, _senders) = ChangePipeline::new(vfs, registry);
    pipeline
}

/// A queued edit for an unregistered identity must not produce an overlay
/// or a change, and the next valid edit must still be processed.
#[test]
fn review_pipeline_ignores_unknown_overlay_identity() {
    let tmp = TempDir::new().unwrap();
    let mut pipeline = pipeline_over_dir(&tmp);
    let missing = vlie_vfs::FileId::new(u32::MAX);
    pipeline.submit(ChangeEvent::Overlay(OverlayEdit::Set {
        file: missing,
        content: Arc::from("invalid"),
    }));
    assert!(pipeline.drain().is_empty());
    assert!(!pipeline.vfs().has_overlay(missing));
    assert!(pipeline.vfs_mut().load_file(missing).is_err());

    let file = pipeline
        .vfs_mut()
        .intern_file(tmp.path().join("Valid.kt"), FileLanguage::Kotlin);
    pipeline.submit(ChangeEvent::Overlay(OverlayEdit::Set {
        file,
        content: Arc::from("class Valid"),
    }));
    let changes = pipeline.drain();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].file, file);
}

// ── Disk Modified ─────────────────────────────────────────────────────────────

#[test]
fn disk_modified_produces_validated_change() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Foo.java");
    std::fs::write(&path, "class Foo {}").unwrap();

    let mut pipeline = pipeline_over_dir(&tmp);
    let file_id = pipeline.vfs_mut().intern_file(&path, FileLanguage::Java);
    pipeline.vfs_mut().load_file(file_id).unwrap();

    // Write new content, then push a disk event
    std::fs::write(&path, "class Foo { int x; }").unwrap();
    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path,
        kind: ChangeKind::Modified,
    }));

    let changes = pipeline.drain();
    assert_eq!(changes.len(), 1, "expected one change");
    assert_eq!(changes[0].file, file_id);
    assert_eq!(changes[0].kind, ChangeKind::Modified);
    assert_eq!(changes[0].new_content.as_ref(), "class Foo { int x; }");
    assert_eq!(changes[0].durability, FileDurability::Medium);
    assert!(!changes[0].new_hash.is_unknown());
}

// ── Disk Created ──────────────────────────────────────────────────────────────

#[test]
fn disk_created_interns_and_reads_new_file() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("New.kt");
    std::fs::write(&path, "fun main() {}").unwrap();

    let mut pipeline = pipeline_over_dir(&tmp);

    // File is not yet in VFS
    assert!(pipeline.vfs().lookup(&path).is_none());

    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path: path.clone(),
        kind: ChangeKind::Created,
    }));

    let changes = pipeline.drain();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].kind, ChangeKind::Created);
    assert_eq!(changes[0].language, FileLanguage::Kotlin);
    assert_eq!(changes[0].new_content.as_ref(), "fun main() {}");
    assert!(!changes[0].new_hash.is_unknown());

    // File is now registered in VFS
    assert!(pipeline.vfs().lookup(&path).is_some());
}

// ── Disk Deleted ──────────────────────────────────────────────────────────────

#[test]
fn disk_deleted_produces_empty_content_change() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Gone.java");
    std::fs::write(&path, "class Gone {}").unwrap();

    let mut pipeline = pipeline_over_dir(&tmp);
    let file_id = pipeline.vfs_mut().intern_file(&path, FileLanguage::Java);
    pipeline.vfs_mut().load_file(file_id).unwrap();

    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path,
        kind: ChangeKind::Deleted,
    }));

    let changes = pipeline.drain();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].kind, ChangeKind::Deleted);
    assert_eq!(changes[0].file, file_id);
    assert_eq!(changes[0].new_content.as_ref(), "");
    assert!(changes[0].new_hash.is_unknown());
    assert!(pipeline.vfs().is_deleted(file_id));
    assert_eq!(pipeline.vfs().file_count(), 0);
}

#[test]
fn disk_deleted_then_recreated_with_same_bytes_reuses_file_id() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Again.java");
    let source = "class Again {}";
    std::fs::write(&path, source).unwrap();

    let mut pipeline = pipeline_over_dir(&tmp);
    let file_id = pipeline.vfs_mut().intern_file(&path, FileLanguage::Java);
    pipeline.vfs_mut().load_file(file_id).unwrap();

    std::fs::remove_file(&path).unwrap();
    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path: path.clone(),
        kind: ChangeKind::Deleted,
    }));
    let deleted = pipeline.drain();
    assert_eq!(deleted.len(), 1);
    assert_eq!(deleted[0].kind, ChangeKind::Deleted);
    assert!(pipeline.vfs().is_deleted(file_id));

    // A duplicate delete event is deduplicated.
    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path: path.clone(),
        kind: ChangeKind::Deleted,
    }));
    assert!(pipeline.drain().is_empty());

    // Recreating the file with identical bytes reuses the same FileId and is
    // not skipped by content-hash deduplication.
    std::fs::write(&path, source).unwrap();
    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path,
        kind: ChangeKind::Created,
    }));
    let created = pipeline.drain();
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].file, file_id);
    assert_eq!(created[0].kind, ChangeKind::Created);
    assert_eq!(created[0].new_content.as_ref(), source);
    assert!(!pipeline.vfs().is_deleted(file_id));
    assert_eq!(pipeline.vfs().file_count(), 1);
}

#[test]
fn disk_deleted_then_recreated_via_modified_event_emits_created() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Again.kt");
    let source = "class Again";
    std::fs::write(&path, source).unwrap();

    let mut pipeline = pipeline_over_dir(&tmp);
    let file_id = pipeline.vfs_mut().intern_file(&path, FileLanguage::Kotlin);
    pipeline.vfs_mut().load_file(file_id).unwrap();

    std::fs::remove_file(&path).unwrap();
    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path: path.clone(),
        kind: ChangeKind::Deleted,
    }));
    assert_eq!(pipeline.drain().len(), 1);
    assert!(pipeline.vfs().is_deleted(file_id));

    std::fs::write(&path, source).unwrap();
    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path,
        kind: ChangeKind::Modified,
    }));
    let recreated = pipeline.drain();
    assert_eq!(recreated.len(), 1);
    assert_eq!(recreated[0].file, file_id);
    assert_eq!(recreated[0].kind, ChangeKind::Created);
    assert_eq!(recreated[0].new_content.as_ref(), source);
}

// ── Hash-based deduplication ─────────────────────────────────────────────────

#[test]
fn no_change_when_content_identical() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Same.java");
    std::fs::write(&path, "class Same {}").unwrap();

    let mut pipeline = pipeline_over_dir(&tmp);
    let file_id = pipeline.vfs_mut().intern_file(&path, FileLanguage::Java);
    pipeline.vfs_mut().load_file(file_id).unwrap();

    // Disk has the exact same bytes — watcher fires anyway
    std::fs::write(&path, "class Same {}").unwrap();
    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path,
        kind: ChangeKind::Modified,
    }));

    let changes = pipeline.drain();
    assert!(
        changes.is_empty(),
        "no change should be emitted for identical content"
    );
}

// ── Overlay priority ──────────────────────────────────────────────────────────

#[test]
fn overlay_event_has_low_durability() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Bar.java");
    std::fs::write(&path, "class Bar {}").unwrap();

    let mut pipeline = pipeline_over_dir(&tmp);
    let file_id = pipeline.vfs_mut().intern_file(&path, FileLanguage::Java);

    pipeline.submit(ChangeEvent::Overlay(OverlayEdit::Set {
        file: file_id,
        content: "class Bar { int y; }".into(),
    }));

    let changes = pipeline.drain();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].durability, FileDurability::Low);
    assert_eq!(changes[0].new_content.as_ref(), "class Bar { int y; }");
    assert_eq!(changes[0].kind, ChangeKind::Modified);
}

#[test]
fn disk_event_silenced_when_overlay_active() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Baz.java");
    std::fs::write(&path, "class Baz {}").unwrap();

    let mut pipeline = pipeline_over_dir(&tmp);
    let file_id = pipeline.vfs_mut().intern_file(&path, FileLanguage::Java);
    pipeline.vfs_mut().load_file(file_id).unwrap();

    // Editor has the file open
    pipeline.submit(ChangeEvent::Overlay(OverlayEdit::Set {
        file: file_id,
        content: "class Baz { String name; }".into(),
    }));

    // Meanwhile the watcher fires for the same file
    std::fs::write(&path, "class Baz { int z; }").unwrap();
    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path,
        kind: ChangeKind::Modified,
    }));

    let changes = pipeline.drain();
    // Only the overlay change should survive
    assert_eq!(changes.len(), 1, "only the overlay event should be emitted");
    assert_eq!(changes[0].durability, FileDurability::Low);
    assert_eq!(
        changes[0].new_content.as_ref(),
        "class Baz { String name; }"
    );
}

// ── Deduplication of multiple events for same file ───────────────────────────

/// SPC-0140: the pipeline counts every disk event it takes, repeats of one
/// path included, and counts each repeat it collapses as deduplicated.
#[test]
fn multiple_disk_events_for_same_file_deduplicated() {
    use std::sync::atomic::Ordering;

    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Multi.java");
    std::fs::write(&path, "class Multi {}").unwrap();

    let mut pipeline = pipeline_over_dir(&tmp);
    let file_id = pipeline.vfs_mut().intern_file(&path, FileLanguage::Java);
    pipeline.vfs_mut().load_file(file_id).unwrap();

    std::fs::write(&path, "class Multi { int a; }").unwrap();

    // Submit three events for the same file — all should collapse to one
    for _ in 0..3 {
        pipeline.submit(ChangeEvent::Disk(RawFileEvent {
            path: path.clone(),
            kind: ChangeKind::Modified,
        }));
    }

    let changes = pipeline.drain();
    assert_eq!(
        changes.len(),
        1,
        "three events for the same path should collapse to one"
    );
    let metrics = pipeline.metrics();
    assert_eq!(metrics.events_received.load(Ordering::Relaxed), 3);
    assert_eq!(metrics.events_deduplicated.load(Ordering::Relaxed), 2);
    assert_eq!(metrics.events_applied.load(Ordering::Relaxed), 1);
}

// ── Backpressure ──────────────────────────────────────────────────────────────

#[test]
fn backpressure_drops_disk_events_and_increments_counter() {
    use std::sync::atomic::Ordering;

    let vfs = Vfs::new();
    let registry = SourceRootRegistry::new();
    let (pipeline, senders) = ChangePipeline::new(vfs, registry);

    // Fill the bounded disk channel to capacity
    for i in 0..DISK_EVENT_CHANNEL_CAPACITY {
        senders.disk.send(RawFileEvent {
            path: std::path::PathBuf::from(format!("/tmp/file{i}.java")),
            kind: ChangeKind::Modified,
        });
    }

    // This additional event must be dropped
    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path: std::path::PathBuf::from("/tmp/overflow.java"),
        kind: ChangeKind::Modified,
    }));

    assert_eq!(
        pipeline
            .metrics()
            .events_dropped_backpressure
            .load(Ordering::Relaxed),
        1,
        "overflow event must be counted in metrics"
    );
}

// ── Source root durability classification ────────────────────────────────────

#[test]
fn high_durability_source_root_is_classified_correctly() {
    let tmp = TempDir::new().unwrap();
    let dep_dir = tmp.path().join("deps");
    std::fs::create_dir_all(&dep_dir).unwrap();
    let path = dep_dir.join("Lib.java");
    std::fs::write(&path, "class Lib {}").unwrap();

    let vfs = Vfs::new();
    let mut registry = SourceRootRegistry::new();
    registry.add(
        tmp.path().to_path_buf(),
        SourceRootId::new(0),
        FileDurability::Medium,
    );
    registry.add(dep_dir, SourceRootId::new(1), FileDurability::High);

    let (mut pipeline, _) = ChangePipeline::new(vfs, registry);
    pipeline.vfs_mut().intern_file(&path, FileLanguage::Java);

    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path,
        kind: ChangeKind::Created,
    }));

    let changes = pipeline.drain();
    assert_eq!(changes.len(), 1);
    assert_eq!(
        changes[0].durability,
        FileDurability::High,
        "file under dep_dir should get High durability"
    );
}

// ── Metrics ───────────────────────────────────────────────────────────────────

#[test]
fn metrics_track_applied_events() {
    use std::sync::atomic::Ordering;

    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Track.java");
    std::fs::write(&path, "class Track {}").unwrap();

    let mut pipeline = pipeline_over_dir(&tmp);
    let file_id = pipeline.vfs_mut().intern_file(&path, FileLanguage::Java);

    // Apply one overlay
    pipeline.submit(ChangeEvent::Overlay(OverlayEdit::Set {
        file: file_id,
        content: "class Track { int t; }".into(),
    }));
    let _ = pipeline.drain();

    assert_eq!(pipeline.metrics().events_applied.load(Ordering::Relaxed), 1);
}

// ── NativeWatcher integration ─────────────────────────────────────────────────

/// Verifies that the native file watcher emits a Created event when a new file appears.
/// Skipped where native watcher delivery is slow or unavailable in test sandboxes.
#[test]
#[cfg_attr(any(target_os = "linux", target_os = "macos"), ignore)]
fn native_watcher_detects_file_creation() {
    use vlie_vfs::NativeWatcher;

    let tmp = TempDir::new().unwrap();
    let exclusions = Arc::new(ExclusionSet::new());
    let (disk_tx, disk_rx) = vlie_vfs::disk_channel(128);

    let mut watcher = NativeWatcher::new(disk_tx, exclusions).expect("watcher init failed");
    watcher.watch(tmp.path()).expect("watch root failed");

    // Give the OS watcher time to arm
    std::thread::sleep(Duration::from_millis(150));

    let new_file = tmp.path().join("Watch.java");
    std::fs::write(&new_file, "class Watch {}").unwrap();

    // Wait up to 3s for the watcher event (platform dispatch can be slow)
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    let mut received = false;
    while std::time::Instant::now() < deadline {
        if let Ok(event) = disk_rx.recv_event_timeout(Duration::from_millis(200))
            && event.path.ends_with("Watch.java")
        {
            received = true;
            break;
        }
    }
    assert!(
        received,
        "watcher did not emit a Created event for Watch.java within 3s"
    );
}

/// Verifies that the watcher does NOT emit events for excluded directories.
#[test]
#[cfg_attr(target_os = "linux", ignore)]
fn native_watcher_excludes_target_directory() {
    use vlie_vfs::NativeWatcher;

    let tmp = TempDir::new().unwrap();
    let target_dir = tmp.path().join("target");
    std::fs::create_dir_all(&target_dir).unwrap();

    let exclusions = Arc::new(ExclusionSet::new());
    let (disk_tx, disk_rx) = vlie_vfs::disk_channel(128);

    let mut watcher = NativeWatcher::new(disk_tx, exclusions).expect("watcher init failed");
    watcher.watch(tmp.path()).expect("watch root failed");

    std::thread::sleep(Duration::from_millis(150));

    // Write a file to the excluded directory
    std::fs::write(target_dir.join("Excluded.class"), b"\xCA\xFE\xBA\xBE").unwrap();

    // Give 500ms — no events should arrive for target/
    let event = disk_rx.recv_event_timeout(Duration::from_millis(500));
    let is_excluded = event.as_ref().map_or(true, |e| {
        // An event might arrive for the target dir itself (creation); check it's not the file
        !e.path.ends_with("Excluded.class")
    });
    assert!(
        is_excluded,
        "excluded file should not produce a pipeline event"
    );
}

// ── Configurable debouncer & BackgroundScanner integration ───────────────────

/// REQ-8256: `ChangePipeline::with_debouncer` stores and applies custom
/// debounce timings for disk batches processed through `process()`.
#[test]
fn with_debouncer_applies_custom_debounce_settings() {
    let tmp = TempDir::new().unwrap();
    let a = tmp.path().join("A.java");
    let b = tmp.path().join("B.java");
    std::fs::write(&a, "class A {}").unwrap();
    std::fs::write(&b, "class B {}").unwrap();

    let mut vfs = Vfs::new();
    let id_a = vfs.intern_file(a.clone(), FileLanguage::Java);
    let id_b = vfs.intern_file(b.clone(), FileLanguage::Java);
    vfs.load_file(id_a).unwrap();
    vfs.load_file(id_b).unwrap();

    let mut registry = SourceRootRegistry::new();
    registry.add(
        tmp.path().to_path_buf(),
        SourceRootId::new(0),
        FileDurability::Medium,
    );

    let custom = Debouncer::new(
        Duration::from_millis(25),
        2,
        Duration::from_millis(200),
        Duration::from_millis(500),
    );
    let (mut pipeline, senders) = ChangePipeline::with_debouncer(vfs, registry, custom);
    assert_eq!(pipeline.debouncer(), custom);

    std::fs::write(&a, "class A { int x; }").unwrap();
    std::fs::write(&b, "class B { int y; }").unwrap();
    assert!(senders.disk.send(RawFileEvent {
        path: a,
        kind: ChangeKind::Modified,
    }));
    assert!(senders.disk.send(RawFileEvent {
        path: b,
        kind: ChangeKind::Modified,
    }));

    // One call waits out the batch's window and validates both events.
    let changes = pipeline.process();
    assert_eq!(changes.len(), 2);
}

/// REQ-1088, REQ-8255: `ChangePipeline::process` returns a queued overlay
/// without waiting on an open disk batch, however long its window.
#[test]
fn process_returns_overlay_immediately_without_waiting_for_disk_batch() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Immediate.java");
    let saved = tmp.path().join("Saved.java");
    std::fs::write(&path, "class Immediate {}").unwrap();
    std::fs::write(&saved, "class Saved {}").unwrap();

    let ten_minutes = Duration::from_secs(600);
    let mut vfs = Vfs::new();
    let file_id = vfs.intern_file(path, FileLanguage::Java);
    vfs.intern_file(saved.clone(), FileLanguage::Java);
    let (mut pipeline, senders) = ChangePipeline::with_debouncer(
        vfs,
        SourceRootRegistry::new(),
        Debouncer::new(ten_minutes, 50, ten_minutes, ten_minutes),
    );
    senders.disk.send(RawFileEvent {
        path: saved,
        kind: ChangeKind::Modified,
    });
    senders.overlay.send(OverlayEdit::Set {
        file: file_id,
        content: "class Immediate { int x; }".into(),
    });

    let start = Instant::now();
    let changes = pipeline.process();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].file, file_id);
    assert_eq!(changes[0].durability, FileDurability::Low);
    assert!(
        start.elapsed() < ten_minutes / 2,
        "the overlay must not wait out the disk batch's window"
    );
}

/// Discovery for a plain directory tree: every source file under `root`.
fn sources_under(root: std::path::PathBuf) -> impl FnMut() -> Vec<std::path::PathBuf> + Send {
    move || {
        walkdir::WalkDir::new(&root)
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_file())
            .filter(|e| FileLanguage::from_path(e.path()) != FileLanguage::Unknown)
            .map(|e| e.into_path())
            .collect()
    }
}

/// A scanner whose passes the test runs one at a time, and the signal its
/// discovery walk gives at the end of each pass.
struct Passes {
    trigger: ScanTrigger,
    walked: std::sync::mpsc::Receiver<()>,
    handle: vlie_vfs::ScannerHandle,
}

impl Passes {
    fn spawn(root: std::path::PathBuf, senders: vlie_vfs::PipelineSenders) -> Self {
        let trigger = ScanTrigger::new();
        let (walked_tx, walked) = std::sync::mpsc::channel();
        let mut discover = sources_under(root);
        let handle = BackgroundScanner::new(
            move || {
                let _ = walked_tx.send(());
                discover()
            },
            senders.disk,
            senders.snapshot_request_tx,
        )
        .with_trigger(trigger.clone())
        .with_walk_every_n_cycles(1)
        .spawn()
        .expect("the scanner thread starts");
        Self {
            trigger,
            walked,
            handle,
        }
    }

    /// Run one pass, serving its snapshot request, and return what the
    /// pipeline validated by the time `pred` matched a change. No further
    /// pass runs meanwhile, so a match proves the pass found the change.
    fn find(
        &self,
        pipeline: &mut ChangePipeline,
        mut pred: impl FnMut(&vlie_vfs::ValidatedChange) -> bool,
    ) -> vlie_vfs::ValidatedChange {
        assert!(self.trigger.scan_now());
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            if let Some(change) = pipeline.process().into_iter().find(|c| pred(c)) {
                return change;
            }
            assert!(
                Instant::now() < deadline,
                "one scanner pass did not report the change"
            );
        }
    }

    /// Run two passes to their discovery walks, so the first has sent every
    /// event, and return everything the pipeline validated.
    fn settle(&self, pipeline: &mut ChangePipeline) -> Vec<vlie_vfs::ValidatedChange> {
        while self.walked.try_recv().is_ok() {}
        let mut changes = Vec::new();
        for _ in 0..2 {
            assert!(self.trigger.scan_now());
            let deadline = Instant::now() + Duration::from_secs(120);
            while self.walked.try_recv().is_err() {
                changes.extend(pipeline.process());
                assert!(Instant::now() < deadline, "the scanner pass never walked");
            }
        }
        changes.extend(pipeline.drain());
        changes
    }
}

/// REQ-1094, REQ-1095, REQ-8259: with no `NativeWatcher`, one
/// `BackgroundScanner` pass wired to `ChangePipeline::process` reports an
/// unreported modification (one that kept its modification time included),
/// deletion and creation; a modification-time-only touch and an
/// already-deleted file report nothing again; and stopping the scanner
/// joins its thread.
#[test]
fn background_scanner_detects_unreported_modify_delete_and_create() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let existing = root.join("Existing.java");
    let removable = root.join("Removable.java");
    std::fs::write(&existing, "class Existing {}").unwrap();
    std::fs::write(&removable, "class Removable {}").unwrap();

    let mut vfs = Vfs::new();
    let existing_id = vfs.intern_file(existing.clone(), FileLanguage::Java);
    let removable_id = vfs.intern_file(removable.clone(), FileLanguage::Java);
    vfs.load_file(existing_id).unwrap();
    vfs.load_file(removable_id).unwrap();

    let mut registry = SourceRootRegistry::new();
    registry.add(root.clone(), SourceRootId::new(0), FileDurability::Medium);
    let (mut pipeline, senders) = ChangePipeline::new(vfs, registry);
    let passes = Passes::spawn(root.clone(), senders);

    // 1. An unreported edit that keeps the file's modification time.
    let mtime = std::fs::metadata(&existing).unwrap().modified().unwrap();
    std::fs::write(&existing, "class Existing { int v; }").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&existing)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    let modified = passes.find(&mut pipeline, |c| {
        c.file == existing_id && c.kind == ChangeKind::Modified
    });
    assert_eq!(modified.new_content.as_ref(), "class Existing { int v; }");

    // 2. An unreported deletion.
    std::fs::remove_file(&removable).unwrap();
    let deleted = passes.find(&mut pipeline, |c| {
        c.file == removable_id && c.kind == ChangeKind::Deleted
    });
    assert_eq!(deleted.new_content.as_ref(), "");

    // 3. An unreported new file, found by the pass's discovery walk.
    let created_path = root.join("Created.java");
    std::fs::write(&created_path, "class Created {}").unwrap();
    let created = passes.find(&mut pipeline, |c| {
        c.kind == ChangeKind::Created && c.path.ends_with("Created.java")
    });
    assert_eq!(created.new_content.as_ref(), "class Created {}");

    // 4. A modification-time-only touch and the already-deleted file report
    //    nothing over further passes.
    std::fs::File::options()
        .write(true)
        .open(&existing)
        .unwrap()
        .set_modified(SystemTime::now() + Duration::from_secs(4))
        .unwrap();
    let extra = passes.settle(&mut pipeline);
    assert!(
        extra.is_empty(),
        "a touch and a deleted file must produce no changes, got {} change(s)",
        extra.len()
    );

    // 5. Stopping the scanner joins its thread.
    passes.handle.stop();
}

/// SPC-0140: an event a full disk channel drops is counted, and the next
/// scanner pass repairs it.
#[test]
fn a_dropped_disk_event_is_repaired_by_the_next_scanner_pass() {
    use std::sync::atomic::Ordering;

    let tmp = TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let path = root.join("Lost.java");
    std::fs::write(&path, "class Lost {}").unwrap();
    let mut vfs = Vfs::new();
    let id = vfs.intern_file(path.clone(), FileLanguage::Java);
    vfs.load_file(id).unwrap();
    let (mut pipeline, senders) = ChangePipeline::new(vfs, SourceRootRegistry::new());

    for i in 0..DISK_EVENT_CHANNEL_CAPACITY {
        senders.disk.send(RawFileEvent {
            path: root.join(format!("Missing{i}.java")),
            kind: ChangeKind::Modified,
        });
    }
    std::fs::write(&path, "class Lost { int x; }").unwrap();
    assert!(!senders.disk.send(RawFileEvent {
        path,
        kind: ChangeKind::Modified,
    }));
    assert_eq!(
        pipeline
            .metrics()
            .events_dropped_backpressure
            .load(Ordering::Relaxed),
        1
    );
    assert!(
        pipeline.drain().is_empty(),
        "the queued events name no file"
    );

    let passes = Passes::spawn(root, senders);
    let repaired = passes.find(&mut pipeline, |c| c.file == id);
    assert_eq!(repaired.new_content.as_ref(), "class Lost { int x; }");
    passes.handle.stop();
}

/// Clearing an overlay whose on-disk file exceeds `max_file_size` marks the
/// VFS entry deleted alongside emitting `ChangeKind::Deleted`, so a subsequent
/// oversized disk event emits no duplicate deletion and shrinking the file
/// recreates it with `ChangeKind::Created`.
#[test]
fn clearing_an_oversized_overlay_marks_vfs_deleted_and_recreates_when_shrunk() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Big.java");
    std::fs::write(&path, "class Big {}").unwrap();

    let mut vfs = Vfs::new().with_max_file_size(32);
    let file = vfs.intern_file(&path, FileLanguage::Java);
    vfs.load_file(file).unwrap();

    let mut registry = SourceRootRegistry::new();
    registry.add(
        tmp.path().to_path_buf(),
        SourceRootId::new(0),
        FileDurability::Medium,
    );
    let (mut pipeline, senders) = ChangePipeline::new(vfs, registry);

    senders.overlay.send(OverlayEdit::Set {
        file,
        content: Arc::from("class Big { int x; }"),
    });
    assert_eq!(pipeline.drain().len(), 1);

    std::fs::write(&path, format!("class Big {{ /* {} */ }}", "x".repeat(64))).unwrap();
    senders.overlay.send(OverlayEdit::Clear { file });
    let cleared = pipeline.drain();
    assert_eq!(cleared.len(), 1);
    assert_eq!(cleared[0].file, file);
    assert_eq!(cleared[0].kind, ChangeKind::Deleted);
    assert!(pipeline.vfs().is_deleted(file));
    assert_eq!(pipeline.vfs().file_count(), 0);

    // Another disk event while still oversized must not emit a duplicate Deleted.
    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path: path.clone(),
        kind: ChangeKind::Modified,
    }));
    assert!(pipeline.drain().is_empty());

    // Shrinking back within the limit must emit Created under the same FileId.
    std::fs::write(&path, "class Big { int ok; }").unwrap();
    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path,
        kind: ChangeKind::Modified,
    }));
    let shrunk = pipeline.drain();
    assert_eq!(shrunk.len(), 1);
    assert_eq!(shrunk[0].file, file);
    assert_eq!(shrunk[0].kind, ChangeKind::Created);
    assert_eq!(shrunk[0].new_content.as_ref(), "class Big { int ok; }");
    assert!(!pipeline.vfs().is_deleted(file));
}
