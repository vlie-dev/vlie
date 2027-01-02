// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use tempfile::TempDir;

#[cfg(unix)]
use std::path::PathBuf;
use vlie_vfs::{
    ChangeEvent, ChangeKind, ContentHash, FileLanguage, OverlayRemoval, RawFileEvent,
    SourceEncoding, Vfs,
};

#[test]
fn review_oversized_entry_drops_old_disk_stamp() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("A.java");
    std::fs::write(&path, "A").unwrap();
    let mut vfs = Vfs::new().with_max_file_size(1);
    let file = vfs.intern_file(&path, FileLanguage::Java);
    vfs.load_file(file).unwrap();
    assert!(vfs.disk_mtime(file).is_some());
    std::fs::write(path, "AB").unwrap();
    vfs.load_file(file).unwrap();
    assert!(vfs.disk_mtime(file).is_none());
    assert!(vfs.content_hash(file).is_unknown());
}

#[test]
fn indexed_physical_subtrees_follow_live_membership() {
    let mut vfs = Vfs::new();
    let dir = TempDir::new().unwrap();
    let root = Vfs::canonical_path(dir.path());
    let source = root.join("p/A.java");
    let file = vfs.intern_file(&source, FileLanguage::Java);
    let nested = vfs.intern_file(root.join("p/sub/B.kt"), FileLanguage::Kotlin);
    vfs.add_view(file);
    for index in 0..2048 {
        vfs.intern_file(
            root.join(format!("p-sibling/F{index}.java")),
            FileLanguage::Java,
        );
    }
    assert_eq!(vfs.files_at_or_under(&source).collect::<Vec<_>>(), [file]);
    assert_eq!(
        vfs.files_at_or_under(&root.join("p")).collect::<Vec<_>>(),
        [file, nested]
    );
    vfs.mark_deleted(file);
    assert_eq!(
        vfs.files_at_or_under(&root.join("p")).collect::<Vec<_>>(),
        [nested]
    );
    vfs.set_overlay(file, "class A {}");
    assert_eq!(vfs.files_at_or_under(&source).collect::<Vec<_>>(), [file]);
    vfs.remove_overlay(file).unwrap();
    assert!(vfs.files_at_or_under(&source).next().is_none());
    let revived = vfs
        .intern_lazy(
            &source,
            FileLanguage::Java,
            ContentHash::of("class A {}"),
            None,
        )
        .unwrap();
    assert_eq!(revived, file);
    assert_eq!(vfs.files_at_or_under(&source).collect::<Vec<_>>(), [file]);
    assert!(!vfs.has_loaded_text(file));
}

#[test]
fn vfs_with_max_file_size() {
    let vfs = Vfs::new().with_max_file_size(1024);
    assert_eq!(vfs.disk_reader().max_file_size(), 1024);
}

#[test]
fn remove_overlay_reloads_modified_disk_file() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Saved.java");
    std::fs::write(&path, "class Saved { int before; }").unwrap();

    let mut vfs = Vfs::new();
    let id = vfs.intern_file(&path, FileLanguage::Java);
    vfs.load_file(id).unwrap();
    vfs.set_overlay(id, "class Saved { int edited; }".to_string());

    // Simulate saving or externally modifying the file on disk while open.
    std::fs::write(&path, "class Saved { int saved; }").unwrap();

    let outcome = vfs.remove_overlay(id).expect("reloaded file succeeds");
    assert_eq!(outcome, OverlayRemoval::Reloaded);
    assert!(!vfs.has_overlay(id));
    assert!(!vfs.is_deleted(id));
    assert_eq!(vfs.content(id).as_ref(), "class Saved { int saved; }");
    assert_eq!(
        vfs.content_hash(id),
        ContentHash::of("class Saved { int saved; }")
    );
}

#[test]
fn remove_overlay_reloads_with_source_root_encoding_and_undecodable() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Ascii.java");
    std::fs::write(&path, b"class Ascii {}").unwrap();

    let mut vfs = Vfs::new();
    vfs.set_source_encodings([(
        tmp.path().to_path_buf(),
        SourceEncoding::javac(Some("US-ASCII")),
    )]);
    let id = vfs.intern_file(&path, FileLanguage::Java);
    vfs.load_file(id).unwrap();
    assert!(vfs.undecodable(id).is_none());

    vfs.set_overlay(id, "class Ascii { int x; }".to_string());
    std::fs::write(&path, b"class Ascii { /* \xFF */ }").unwrap();

    assert_eq!(vfs.remove_overlay(id).unwrap(), OverlayRemoval::Reloaded);
    assert!(vfs.undecodable(id).is_some());
    assert!(vfs.content(id).contains('\u{FFFD}'));
}

#[test]
fn remove_overlay_marks_deleted_when_file_missing_on_disk() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Gone.java");
    std::fs::write(&path, "class Gone {}").unwrap();

    let mut vfs = Vfs::new();
    let id = vfs.intern_file(&path, FileLanguage::Java);
    vfs.load_file(id).unwrap();
    vfs.set_overlay(id, "class Gone { int x; }".to_string());

    std::fs::remove_file(&path).unwrap();

    assert!(matches!(
        vfs.remove_overlay(id).unwrap(),
        OverlayRemoval::Deleted
    ));
    assert!(!vfs.has_overlay(id));
    assert!(vfs.is_deleted(id));
    assert!(vfs.content_hash(id).is_unknown());
    assert_eq!(vfs.lookup(&path), Some(id));
    assert_eq!(vfs.file_count(), 0);
    assert_eq!(vfs.all_files().count(), 0);
    assert!(vfs.snapshot_for_scanner().files.is_empty());
}

#[test]
fn remove_overlay_propagates_read_error_without_marking_deleted() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("ReplacedByDir.java");
    std::fs::write(&path, "class ReplacedByDir {}").unwrap();

    let mut vfs = Vfs::new();
    let id = vfs.intern_file(&path, FileLanguage::Java);
    vfs.load_file(id).unwrap();
    vfs.set_overlay(id, "class ReplacedByDir { int edited; }".to_string());

    // Replace the file with a directory so metadata succeeds but read fails.
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();

    let err = vfs
        .remove_overlay(id)
        .expect_err("read failure must propagate to caller");
    assert_ne!(err.kind(), std::io::ErrorKind::NotFound);
    assert!(!vfs.has_overlay(id));
    assert!(!vfs.is_deleted(id));
    assert!(vfs.is_unread(id));
    assert_eq!(vfs.file_count(), 1);
}

#[cfg(unix)]
#[test]
fn remove_overlay_propagates_permission_errors_without_marking_deleted() {
    use std::os::unix::fs::PermissionsExt;

    struct RestoreMode(PathBuf, u32);
    impl Drop for RestoreMode {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(self.1));
        }
    }

    // Case 1: parent directory lacks search permission; Path::exists() is
    // false, yet the file is live and must not be marked deleted.
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("locked");
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("Secret.java");
    std::fs::write(&path, "class Secret {}").unwrap();

    let mut vfs = Vfs::new();
    let id = vfs.intern_file(&path, FileLanguage::Java);
    vfs.load_file(id).unwrap();
    vfs.set_overlay(id, "class Secret { int edited; }".to_string());

    let _dir_guard = RestoreMode(dir.clone(), 0o755);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::metadata(&path).is_err() {
        assert!(
            !path.exists(),
            "Path::exists reports false under an unreadable parent directory"
        );
        let err = vfs
            .remove_overlay(id)
            .expect_err("directory permission error must propagate");
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
        assert!(!vfs.is_deleted(id));
        assert_eq!(vfs.file_count(), 1);
    }
    drop(_dir_guard);

    // Case 2: file itself is unreadable; reload fails without marking deleted.
    vfs.set_overlay(id, "class Secret { int again; }".to_string());
    let _file_guard = RestoreMode(path.clone(), 0o644);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&path).is_err() {
        let err = vfs
            .remove_overlay(id)
            .expect_err("file permission error must propagate");
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
        assert!(!vfs.is_deleted(id));
        assert_eq!(vfs.file_count(), 1);
    }
}

#[test]
fn deleted_file_keeps_id_and_recovers_on_reload_or_overlay() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Reborn.kt");
    std::fs::write(&path, "class Reborn").unwrap();

    let mut vfs = Vfs::new();
    let id = vfs.intern_file(&path, FileLanguage::Kotlin);
    vfs.load_file(id).unwrap();

    vfs.mark_deleted(id);
    assert!(vfs.is_deleted(id));
    assert!(vfs.content_hash(id).is_unknown());
    assert_eq!(vfs.lookup(&path), Some(id));
    assert_eq!(vfs.file_count(), 0);
    assert_eq!(vfs.all_files().count(), 0);
    assert!(vfs.snapshot_for_scanner().files.is_empty());

    // An overlay revives visibility while open; removing it reloads from disk.
    vfs.set_overlay(id, "class RebornOverlay".to_string());
    assert!(!vfs.is_deleted(id));
    assert_eq!(vfs.file_count(), 1);
    assert_eq!(vfs.all_files().collect::<Vec<_>>(), vec![id]);

    assert_eq!(vfs.remove_overlay(id).unwrap(), OverlayRemoval::Reloaded);
    assert!(!vfs.is_deleted(id));
    assert_eq!(vfs.content(id).as_ref(), "class Reborn");
    assert_eq!(vfs.file_count(), 1);
}

#[test]
fn notify_disk_change_deleted_defers_state_mutation_to_pipeline() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Once.java");
    std::fs::write(&path, "class Once {}").unwrap();

    let mut vfs = Vfs::new();
    let id = vfs.intern_file(&path, FileLanguage::Java);
    vfs.load_file(id).unwrap();

    let event = vfs.notify_disk_change(&path, ChangeKind::Deleted);
    assert!(matches!(
        event,
        Some(ChangeEvent::Disk(RawFileEvent {
            kind: ChangeKind::Deleted,
            ..
        }))
    ));
    assert!(
        !vfs.is_deleted(id),
        "notify_disk_change must not mark deleted before pipeline processing"
    );
}

#[test]
fn lazy_interning_reuses_identity_and_keeps_editor_text_authoritative() {
    let mut vfs = Vfs::new();
    let path = Vfs::canonical_path(std::path::Path::new("Lazy.java"));
    let id = vfs.intern_known_canonical(path.clone(), FileLanguage::Java, None);
    let read = vfs.disk_reader().decode_bytes(&path, b"class Old {}");
    vfs.install(id, read);
    assert!(vfs.has_loaded_text(id));
    let lazy_hash = ContentHash::of("class New {}");
    assert_eq!(
        vfs.intern_lazy(&path, FileLanguage::Java, lazy_hash, None)
            .unwrap(),
        id
    );
    assert!(!vfs.has_loaded_text(id));
    assert!(!vfs.is_unread(id));
    assert_eq!(vfs.content_hash(id), lazy_hash);
    assert!(vfs.set_overlay(id, "class Editor {}"));
    let updated = ContentHash::of("class Disk {}");
    assert_eq!(
        vfs.intern_lazy(&path, FileLanguage::Java, updated, None)
            .unwrap(),
        id
    );
    assert!(vfs.has_loaded_text(id));
    assert_eq!(vfs.content(id).as_ref(), "class Editor {}");
    assert_eq!(vfs.content_hash(id), updated);
    assert_eq!(vfs.overlay_files().collect::<Vec<_>>(), [id]);
}

#[test]
fn removing_overlay_through_secondary_view_restores_shared_disk_content() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("A.kt");
    std::fs::write(&path, "class A").unwrap();
    let mut vfs = Vfs::new();
    let file = vfs.intern_file(&path, FileLanguage::Kotlin);
    vfs.load_file(file).unwrap();
    let view = vfs.add_view(file);
    assert!(vfs.set_overlay(view, "class Editor"));
    assert_eq!(vfs.content_hash(view), ContentHash::of("class A"));
    assert_eq!(vfs.content_hash(file), ContentHash::of("class A"));
    assert_eq!(vfs.overlay_files().collect::<Vec<_>>(), [file]);
    std::fs::write(&path, "class Saved").unwrap();
    assert_eq!(vfs.remove_overlay(view).unwrap(), OverlayRemoval::Reloaded);
    assert_eq!(vfs.content(file).as_ref(), "class Saved");
    assert_eq!(vfs.content(view).as_ref(), "class Saved");
    assert!(!vfs.has_overlay(file));
    assert!(!vfs.has_overlay(view));
}

#[test]
fn edit_reads_reject_binary_and_lossy_input_but_allow_explicit_large_text() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("A.java");
    let vfs = Vfs::new().with_max_file_size(1);
    for bytes in [b"a\0b".as_slice(), b"\xff", b"ab\xc3"] {
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(
            vfs.read_for_edit(&path).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData,
            "{bytes:?}"
        );
    }
    let text = b"class A {}";
    std::fs::write(&path, text).unwrap();
    let source = vfs.read_for_edit(&path).unwrap();
    assert_eq!(source.text.as_bytes(), text);
    assert_eq!(source.encode(&source.text).unwrap(), text);
    assert_eq!(
        vfs.disk_reader().read(&path).unwrap(),
        vlie_vfs::DiskRead::TooLarge
    );
}
