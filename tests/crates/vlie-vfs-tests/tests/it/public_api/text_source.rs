// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Barrier;

use std::sync::Arc;
use vlie_core::ContentHash;
use vlie_vfs::FileLanguage;
use vlie_vfs::SourceEncoding;
use vlie_vfs::Vfs;
use vlie_vfs::disk_channel;
use vlie_vfs::{ChangeKind, LazyTextError, RawFileEvent, TextLoad};

/// A matching file decodes with its deepest source-root encoding, returns
/// its text and undecodable record, and sends no change event.
#[test]
fn load_verifies_hash_and_preserves_encoding_and_undecodable() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(tmp.path());
    let path = root.join("Ascii.java");
    std::fs::write(&path, b"class Ascii { /* \xFF */ }").unwrap();

    let mut vfs = Vfs::new();
    vfs.set_source_encodings([(root, SourceEncoding::javac(Some("US-ASCII")))]);
    let expected_text = "class Ascii { /* \u{FFFD} */ }";
    let expected_hash = ContentHash::of(expected_text);
    let id = vfs
        .intern_lazy(&path, FileLanguage::Java, expected_hash, None)
        .unwrap();
    assert!(!vfs.is_deleted(id));
    assert!(!vfs.is_unread(id));
    assert!(!vfs.has_loaded_text(id));
    assert_eq!(vfs.content_hash(id), expected_hash);

    let (tx, rx) = disk_channel(8);
    let source = vfs.text_source(id, expected_hash, tx).unwrap();
    match source.load() {
        TextLoad::Loaded {
            content,
            undecodable,
        } => {
            assert_eq!(content.as_ref(), expected_text);
            assert!(undecodable.is_some());
        }
        other => panic!("expected Loaded, got {other:?}"),
    }
    assert!(rx.try_recv_event().is_err());
}

/// Invalid lazy registrations (`UNKNOWN` hash, unregistered `FileId`, or a
/// disconnected change-pipeline sender) are rejected up front.
#[test]
fn registration_rejects_unknown_hash_missing_file_and_disconnected_sender() {
    let tmp = tempfile::tempdir().unwrap();
    let path = Vfs::canonical_path(&tmp.path().join("A.java"));
    std::fs::write(&path, "class A {}").unwrap();
    let hash = ContentHash::of("class A {}");

    let mut vfs = Vfs::new();
    assert_eq!(
        vfs.intern_lazy(&path, FileLanguage::Java, ContentHash::UNKNOWN, None),
        Err(LazyTextError::UnknownHash)
    );
    assert!(vfs.lookup(&path).is_none());

    let (tx, rx) = disk_channel(4);
    assert_eq!(
        vfs.text_source(vlie_core::FileId::new(99), hash, tx.clone())
            .unwrap_err(),
        LazyTextError::MissingFile
    );

    let id = vfs
        .intern_lazy(&path, FileLanguage::Java, hash, None)
        .unwrap();
    assert_eq!(
        vfs.text_source(id, ContentHash::UNKNOWN, tx.clone())
            .unwrap_err(),
        LazyTextError::UnknownHash
    );
    drop(rx);
    assert!(tx.is_disconnected());
    assert_eq!(
        vfs.text_source(id, hash, tx).unwrap_err(),
        LazyTextError::DisconnectedPipeline
    );
}

/// Concurrent hash-mismatch loads report at most one accepted `Modified`
/// event through the disk channel.
#[test]
fn load_reports_hash_mismatch_once_across_concurrent_callers() {
    let tmp = tempfile::tempdir().unwrap();
    let path = Vfs::canonical_path(&tmp.path().join("Changed.java"));
    std::fs::write(&path, "class Changed { int v = 1; }").unwrap();
    let old_hash = ContentHash::of("class Changed { int v = 1; }");

    let mut vfs = Vfs::new();
    let id = vfs
        .intern_lazy(&path, FileLanguage::Java, old_hash, None)
        .unwrap();
    let (tx, rx) = disk_channel(16);
    let source = Arc::new(vfs.text_source(id, old_hash, tx).unwrap());

    std::fs::write(&path, "class Changed { int v = 2; }").unwrap();
    let new_hash = ContentHash::of("class Changed { int v = 2; }");

    let barrier = Arc::new(Barrier::new(4));
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let source = Arc::clone(&source);
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                barrier.wait();
                source.load()
            })
        })
        .collect();
    for handle in handles {
        assert_eq!(
            handle.join().unwrap(),
            TextLoad::HashMismatch { actual: new_hash }
        );
    }

    let event = rx.try_recv_event().expect("reported Modified event");
    assert_eq!(event.path, path);
    assert_eq!(event.kind, ChangeKind::Modified);
    assert!(rx.try_recv_event().is_err(), "must send at most one event");
}

/// If a full disk channel drops the first mismatch report, a subsequent
/// load retries and delivers the event once capacity frees up.
#[test]
fn load_retries_reporting_after_full_channel_drop() {
    let tmp = tempfile::tempdir().unwrap();
    let path = Vfs::canonical_path(&tmp.path().join("Retry.java"));
    std::fs::write(&path, "class Retry { int v = 1; }").unwrap();
    let old_hash = ContentHash::of("class Retry { int v = 1; }");

    let mut vfs = Vfs::new();
    let id = vfs
        .intern_lazy(&path, FileLanguage::Java, old_hash, None)
        .unwrap();
    let (tx, rx) = disk_channel(1);
    let source = vfs.text_source(id, old_hash, tx.clone()).unwrap();

    // Fill the 1-slot channel with an unrelated event.
    assert!(tx.send(RawFileEvent {
        path: tmp.path().join("Other.java"),
        kind: ChangeKind::Modified,
    }));
    std::fs::write(&path, "class Retry { int v = 2; }").unwrap();
    let new_hash = ContentHash::of("class Retry { int v = 2; }");

    assert_eq!(source.load(), TextLoad::HashMismatch { actual: new_hash });
    assert_eq!(tx.dropped(), 1, "first attempt was dropped by full channel");

    // Drain the blocker; the next load must retry and succeed.
    let _ = rx.try_recv_event().unwrap();
    assert_eq!(source.load(), TextLoad::HashMismatch { actual: new_hash });
    let retried = rx.try_recv_event().expect("retried Modified event");
    assert_eq!((retried.path, retried.kind), (path, ChangeKind::Modified));
    assert!(rx.try_recv_event().is_err());
}

/// Confirmed absence reports `Deleted`, and exceeding the size limit
/// reports `Modified` (which validation maps onto the deleted/too-large
/// state).
#[test]
fn load_maps_missing_and_too_large_files_onto_pipeline_events() {
    let tmp = tempfile::tempdir().unwrap();
    let gone = Vfs::canonical_path(&tmp.path().join("Gone.java"));
    let big = Vfs::canonical_path(&tmp.path().join("Big.java"));
    std::fs::write(&gone, "class Gone {}").unwrap();
    std::fs::write(&big, "class Big {}").unwrap();

    let mut vfs = Vfs::new().with_max_file_size(16);
    let gone_hash = ContentHash::of("class Gone {}");
    let big_hash = ContentHash::of("class Big {}");
    let gone_id = vfs
        .intern_lazy(&gone, FileLanguage::Java, gone_hash, None)
        .unwrap();
    let big_id = vfs
        .intern_lazy(&big, FileLanguage::Java, big_hash, None)
        .unwrap();

    let (tx, rx) = disk_channel(8);
    let gone_source = vfs.text_source(gone_id, gone_hash, tx.clone()).unwrap();
    let big_source = vfs.text_source(big_id, big_hash, tx).unwrap();

    std::fs::remove_file(&gone).unwrap();
    std::fs::write(&big, "class Big { /* exceeds sixteen byte limit */ }").unwrap();

    assert_eq!(gone_source.load(), TextLoad::Deleted);
    assert_eq!(big_source.load(), TextLoad::TooLarge);

    let first = rx.try_recv_event().unwrap();
    assert_eq!((first.path, first.kind), (gone, ChangeKind::Deleted));
    let second = rx.try_recv_event().unwrap();
    assert_eq!((second.path, second.kind), (big, ChangeKind::Modified));
}

/// A non-regular path or unreadable file returns `Unreadable` and reports a
/// `Modified` event so validation records it as unread without deleting it.
#[test]
fn load_reports_unreadable_file_without_deleting() {
    let tmp = tempfile::tempdir().unwrap();
    let path = Vfs::canonical_path(&tmp.path().join("Replaced.java"));
    std::fs::write(&path, "class Replaced {}").unwrap();
    let hash = ContentHash::of("class Replaced {}");

    let mut vfs = Vfs::new();
    let id = vfs
        .intern_lazy(&path, FileLanguage::Java, hash, None)
        .unwrap();
    let (tx, rx) = disk_channel(8);
    let source = vfs.text_source(id, hash, tx).unwrap();

    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();

    assert_eq!(source.load(), TextLoad::Unreadable);
    let event = rx.try_recv_event().unwrap();
    assert_eq!((event.path, event.kind), (path, ChangeKind::Modified));
}

#[test]
fn invalid_expected_hash_requests_a_single_modified_event_without_reading() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Missing.java");
    let hash = ContentHash::of("class A {}");
    let mut vfs = Vfs::new();
    let id = vfs
        .intern_lazy(&path, FileLanguage::Java, hash, None)
        .unwrap();
    let (tx, rx) = disk_channel(2);
    let source = vfs.text_source(id, hash, tx).unwrap();
    for wrong in [ContentHash::UNKNOWN, ContentHash::of("other")] {
        assert!(
            matches!(source.load_expected(wrong), TextLoad::HashMismatch { actual } if actual == ContentHash::UNKNOWN)
        );
    }
    let event = rx.try_recv_event().unwrap();
    assert_eq!(event.kind, ChangeKind::Modified);
    assert_eq!(event.path, Vfs::canonical_path(&path));
    assert!(rx.try_recv_event().is_err());
}

#[test]
fn tombstone_text_source_reports_absence_and_mid_lifetime_disconnect_is_safe() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Gone.kt");
    let mut vfs = Vfs::new();
    let hash = ContentHash::of("class Gone");
    let id = vfs
        .intern_lazy(&path, FileLanguage::Kotlin, hash, None)
        .unwrap();
    vfs.mark_deleted(id);
    let (tx, rx) = disk_channel(1);
    let source = vfs.text_source(id, hash, tx.clone()).unwrap();
    assert!(matches!(source.load(), TextLoad::Deleted));
    assert_eq!(rx.try_recv_event().unwrap().kind, ChangeKind::Deleted);
    let unreported = vfs.text_source(id, hash, tx.clone()).unwrap();
    drop(rx);
    assert!(tx.is_disconnected());
    assert!(matches!(source.load(), TextLoad::Deleted));
    assert!(matches!(unreported.load(), TextLoad::Deleted));
    assert!(matches!(unreported.load(), TextLoad::Deleted));
    assert_eq!(tx.dropped(), 0);
    let debug = format!("{source:?}");
    assert!(debug.contains("DiskTextSource"));
    assert!(debug.contains("disconnected: true"));
}

#[test]
fn empty_and_binary_lazy_files_decode_to_empty_without_events() {
    let tmp = tempfile::tempdir().unwrap();
    let hash = ContentHash::of("");
    let mut vfs = Vfs::new();
    for (name, bytes) in [("Empty.kt", b"".as_slice()), ("Binary.java", b"a\0b")] {
        let path = tmp.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        let id = vfs
            .intern_lazy(&path, FileLanguage::from_path(&path), hash, None)
            .unwrap();
        let (tx, rx) = disk_channel(1);
        let source = vfs.text_source(id, hash, tx).unwrap();
        assert!(
            matches!(source.load(), TextLoad::Loaded { content, undecodable: None } if content.is_empty())
        );
        assert!(rx.try_recv_event().is_err());
    }
}

#[test]
fn lazy_errors_have_distinct_actionable_messages() {
    assert_eq!(
        LazyTextError::UnknownHash.to_string(),
        "lazy source file requires a known content hash"
    );
    assert_eq!(
        LazyTextError::MissingFile.to_string(),
        "file id is not registered in the VFS"
    );
    assert_eq!(
        LazyTextError::DisconnectedPipeline.to_string(),
        "lazy text change pipeline channel is disconnected"
    );
}
