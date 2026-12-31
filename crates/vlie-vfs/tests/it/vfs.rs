// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration tests for [`vlie_vfs::Vfs`] public behavior.

use std::path::PathBuf;

use rustc_hash::FxHashSet;
use tempfile::TempDir;
use vlie_vfs::{ChangeEvent, ChangeKind, FileId, FileLanguage, OverlayRemoval, Vfs};

#[test]
fn vfs_intern_and_lookup() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("test.txt");

    std::fs::write(&path, "hello").unwrap();
    let id = vfs.intern_file(&path, FileLanguage::Unknown);

    assert_eq!(vfs.lookup(&path), Some(id));
    assert_eq!(vfs.file_count(), 1);
}

/// A deleted file is still found by the path the client names it by,
/// through a symlinked directory, so its deletion reaches the VFS.
#[cfg(unix)]
#[test]
fn a_deleted_file_is_found_through_a_symlinked_directory() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();
    let real = tmp.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let link = tmp.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let path = link.join("A.java");
    std::fs::write(&path, "class A {}").unwrap();
    let id = vfs.intern_file(&path, FileLanguage::Java);
    std::fs::remove_file(&path).unwrap();
    assert_eq!(vfs.lookup(&path), Some(id));
}

/// Two symlinks to one file, and the file itself, are one file: one
/// `FileId`, one entry, one content.
#[cfg(unix)]
#[test]
fn two_file_symlinks_to_one_target_share_one_file_id() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();
    let target = tmp.path().join("A.java");
    std::fs::write(&target, "class A {}").unwrap();
    let first = tmp.path().join("first.java");
    let second = tmp.path().join("second.java");
    std::os::unix::fs::symlink(&target, &first).unwrap();
    std::os::unix::fs::symlink(&target, &second).unwrap();

    let id = vfs.intern_file(&target, FileLanguage::Java);
    assert_eq!(vfs.intern_file(&first, FileLanguage::Java), id);
    assert_eq!(vfs.intern_file(&second, FileLanguage::Java), id);

    assert_eq!(vfs.lookup(&target), Some(id));
    assert_eq!(vfs.lookup(&first), Some(id));
    assert_eq!(vfs.lookup(&second), Some(id));
    assert_eq!(vfs.file_count(), 1);
    vfs.load_file(id).unwrap();
    assert_eq!(vfs.content(id).as_ref(), "class A {}");
}

/// The symlink interned first names the same entry the target does.
#[cfg(unix)]
#[test]
fn a_file_symlink_interned_before_its_target_shares_the_targets_file_id() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();
    let target = tmp.path().join("A.java");
    std::fs::write(&target, "class A {}").unwrap();
    let link = tmp.path().join("link.java");
    std::os::unix::fs::symlink(&target, &link).unwrap();

    let id = vfs.intern_file(&link, FileLanguage::Java);
    assert_eq!(vfs.intern_file(&target, FileLanguage::Java), id);
    assert_eq!(vfs.file_count(), 1);
}

#[test]
fn vfs_overlay() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("test.txt");

    std::fs::write(&path, "original").unwrap();
    let id = vfs.intern_file(&path, FileLanguage::Unknown);

    vfs.set_overlay(id, "modified");
    assert_eq!(vfs.content(id).as_ref(), "modified");
    assert!(vfs.has_overlay(id));
}

#[test]
fn vfs_remove_overlay() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("test.txt");

    std::fs::write(&path, "original").unwrap();
    let id = vfs.intern_file(&path, FileLanguage::Unknown);

    vfs.set_overlay(id, "modified".to_string());
    let removed = vfs.remove_overlay(id).unwrap();
    assert!(matches!(removed, OverlayRemoval::Reloaded(_)));
    assert!(!vfs.has_overlay(id));
}

#[test]
fn file_language_from_extension() {
    assert_eq!(FileLanguage::from_extension("java"), FileLanguage::Java);
    assert_eq!(FileLanguage::from_extension("kt"), FileLanguage::Kotlin);
    assert_eq!(
        FileLanguage::from_extension("kts"),
        FileLanguage::KotlinScript
    );
    assert_eq!(FileLanguage::from_extension("groovy"), FileLanguage::Groovy);
    assert_eq!(
        FileLanguage::from_extension("unknown"),
        FileLanguage::Unknown
    );
}

#[test]
fn vfs_multiple_files() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();

    let path1 = tmp.path().join("a.txt");
    let path2 = tmp.path().join("b.txt");
    std::fs::write(&path1, "a").unwrap();
    std::fs::write(&path2, "b").unwrap();

    let id1 = vfs.intern_file(&path1, FileLanguage::Unknown);
    let id2 = vfs.intern_file(&path2, FileLanguage::Unknown);

    assert_ne!(id1, id2);
    assert_eq!(vfs.file_count(), 2);

    let files: Vec<_> = vfs.all_files().collect();
    assert_eq!(files.len(), 2);
}

#[test]
fn vfs_load_file() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("test.java");

    std::fs::write(&path, "public class Main {}").unwrap();
    let id = vfs.intern_file(&path, FileLanguage::Java);

    vfs.load_file(id).unwrap();

    let content = vfs.content(id);
    assert_eq!(content.as_ref(), "public class Main {}");
}

#[test]
fn vfs_load_file_nonexistent() {
    let mut vfs = Vfs::new();
    let id = vfs.intern_file(
        std::path::Path::new("/nonexistent/file.java"),
        FileLanguage::Java,
    );

    let result = vfs.load_file(id);
    assert!(result.is_err() || vfs.content(id).as_ref().is_empty());
}

#[test]
fn vfs_content_hash() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("test.txt");

    std::fs::write(&path, "content").unwrap();
    let id = vfs.intern_file(&path, FileLanguage::Unknown);

    vfs.load_file(id).unwrap();

    let hash = vfs.content_hash(id);
    assert!(!hash.is_unknown());
}

#[test]
fn vfs_language() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Main.java");

    std::fs::write(&path, "public class Main {}").unwrap();
    let id = vfs.intern_file(&path, FileLanguage::Java);

    assert_eq!(vfs.language(id), FileLanguage::Java);
}

#[test]
fn vfs_has_overlay() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("test.txt");

    std::fs::write(&path, "original").unwrap();
    let id = vfs.intern_file(&path, FileLanguage::Unknown);

    assert!(!vfs.has_overlay(id));
    vfs.set_overlay(id, "modified".to_string());
    assert!(vfs.has_overlay(id));
}

#[test]
fn vfs_overlay_takes_precedence_over_disk() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("test.txt");

    std::fs::write(&path, "original").unwrap();
    let id = vfs.intern_file(&path, FileLanguage::Unknown);

    vfs.load_file(id).unwrap();
    vfs.set_overlay(id, "overlay".to_string());

    assert_eq!(vfs.content(id).as_ref(), "overlay");
}

#[test]
fn vfs_remove_overlay_reverts_to_disk() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("test.txt");

    std::fs::write(&path, "original").unwrap();
    let id = vfs.intern_file(&path, FileLanguage::Unknown);

    vfs.load_file(id).unwrap();
    vfs.set_overlay(id, "modified".to_string());
    assert!(matches!(
        vfs.remove_overlay(id).unwrap(),
        OverlayRemoval::Reloaded(_)
    ));

    assert!(!vfs.has_overlay(id));
    assert_eq!(vfs.content(id).as_ref(), "original");
}

#[test]
fn vfs_populate_from_walk() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();

    let file1 = tmp.path().join("a.txt");
    let file2 = tmp.path().join("b.txt");
    let file3 = tmp.path().join("c.java");
    std::fs::write(&file1, "a").unwrap();
    std::fs::write(&file2, "b").unwrap();
    std::fs::write(&file3, "public class C {}").unwrap();

    let files = vec![
        (file1, FileLanguage::Unknown),
        (file2, FileLanguage::Unknown),
        (file3, FileLanguage::Java),
    ];

    let ids = vfs.populate_from_walk(files);
    assert_eq!(ids.len(), 3);
    assert_eq!(vfs.file_count(), 3);
}

#[test]
fn vfs_populate_from_walk_excludes() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();

    let src_file = tmp.path().join("Main.java");
    let target_file = tmp.path().join("target").join("Main.class");
    std::fs::write(&src_file, "public class Main {}").unwrap();
    std::fs::create_dir_all(target_file.parent().unwrap()).unwrap();
    std::fs::write(&target_file, "bytes").unwrap();

    let files = vec![
        (src_file, FileLanguage::Java),
        (target_file, FileLanguage::Unknown),
    ];

    let ids = vfs.populate_from_walk(files);
    assert_eq!(ids.len(), 1);
}

#[test]
fn vfs_notify_disk_change_modified() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("test.txt");

    std::fs::write(&path, "original").unwrap();
    vfs.intern_file(&path, FileLanguage::Unknown);

    let event = vfs.notify_disk_change(&path, ChangeKind::Modified);
    assert!(event.is_some());

    if let Some(ChangeEvent::Disk(raw)) = event {
        assert_eq!(raw.kind, ChangeKind::Modified);
    } else {
        panic!("expected Disk event");
    }
}

#[test]
fn vfs_notify_disk_change_deleted() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("test.txt");

    std::fs::write(&path, "content").unwrap();
    vfs.intern_file(&path, FileLanguage::Unknown);

    let event = vfs.notify_disk_change(&path, ChangeKind::Deleted);
    assert!(event.is_some());
}

#[test]
fn vfs_notify_disk_change_unknown_path() {
    let vfs = Vfs::new();
    let path = PathBuf::from("/nonexistent/path.txt");

    let event = vfs.notify_disk_change(&path, ChangeKind::Modified);
    assert!(event.is_none());
}

#[test]
fn vfs_notify_disk_change_ignored_when_overlay_active() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("test.txt");

    std::fs::write(&path, "original").unwrap();
    let id = vfs.intern_file(&path, FileLanguage::Unknown);

    vfs.set_overlay(id, "overlay content".to_string());

    let event = vfs.notify_disk_change(&path, ChangeKind::Modified);
    assert!(event.is_none());
}

#[test]
fn vfs_all_files_iterator() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();

    let path1 = tmp.path().join("a.txt");
    let path2 = tmp.path().join("b.txt");
    let path3 = tmp.path().join("c.txt");
    std::fs::write(&path1, "a").unwrap();
    std::fs::write(&path2, "b").unwrap();
    std::fs::write(&path3, "c").unwrap();

    vfs.intern_file(&path1, FileLanguage::Unknown);
    vfs.intern_file(&path2, FileLanguage::Unknown);
    vfs.intern_file(&path3, FileLanguage::Unknown);

    let files: Vec<_> = vfs.all_files().collect();
    assert_eq!(files.len(), 3);

    let unique: FxHashSet<_> = files.into_iter().collect();
    assert_eq!(unique.len(), 3);
}

#[test]
fn vfs_file_path() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("test.txt");

    std::fs::write(&path, "hello").unwrap();
    let id = vfs.intern_file(&path, FileLanguage::Unknown);

    let retrieved_path = vfs.file_path(id);
    let canonical_retrieved = retrieved_path.canonicalize().unwrap();
    let canonical_expected = path.canonicalize().unwrap();
    assert_eq!(canonical_retrieved, canonical_expected);
}

#[test]
fn vfs_snapshot_for_scanner() {
    let mut vfs = Vfs::new();
    let tmp = TempDir::new().unwrap();

    let path1 = tmp.path().join("a.txt");
    let path2 = tmp.path().join("b.txt");
    std::fs::write(&path1, "a").unwrap();
    std::fs::write(&path2, "b").unwrap();

    vfs.intern_file(&path1, FileLanguage::Unknown);
    vfs.intern_file(&path2, FileLanguage::Unknown);

    let snapshot = vfs.snapshot_for_scanner();
    assert_eq!(snapshot.files.len(), 2);
}

#[test]
fn vfs_content_unknown_file() {
    let mut vfs = Vfs::new();
    let content = vfs.content(FileId::new(9999));
    assert_eq!(content.as_ref(), "");
}

#[test]
fn vfs_language_unknown_file() {
    let vfs = Vfs::new();
    assert_eq!(vfs.language(FileId::new(9999)), FileLanguage::Unknown);
}

#[test]
fn vfs_hash_unknown_file() {
    let vfs = Vfs::new();
    assert!(vfs.content_hash(FileId::new(9999)).is_unknown());
}

/// A view is a second id for one file, sharing its path, content and
/// overlay, while the path still looks up the file.
#[test]
fn a_view_shares_its_files_path_content_and_overlay() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Common.kt");
    std::fs::write(&path, "fun common() {}").unwrap();
    let mut vfs = Vfs::new();
    let file = vfs.intern_file(&path, FileLanguage::Kotlin);
    let view = vfs.add_view(file);
    vfs.load_file(view).unwrap();

    assert_ne!(view, file);
    assert_eq!(vfs.lookup(&path), Some(file));
    assert_eq!(vfs.file_path(view), vfs.file_path(file));
    assert_eq!(vfs.file_of(view), file);
    assert_eq!(vfs.ids_of(view), [file, view]);
    assert_eq!(&*vfs.content(view), "fun common() {}");
    assert_eq!(vfs.language(view), FileLanguage::Kotlin);

    vfs.set_overlay(file, "fun edited() {}");
    assert!(vfs.has_overlay(view));
    assert_eq!(&*vfs.content(view), "fun edited() {}");
}

/// REQ-8800, SPC-0140: reopening a deleted path through an overlay and then
/// hitting a non-absent reload error on close returns the entry to a live,
/// unloaded state so later watched deletions still enumerate it.
#[test]
fn remove_overlay_revives_deleted_entry_to_live_lazy_on_reload_error() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Revived.java");
    std::fs::write(&path, "class Revived {}").unwrap();

    let mut vfs = Vfs::new();
    let id = vfs.intern_file(&path, FileLanguage::Java);
    vfs.load_file(id).unwrap();

    std::fs::remove_file(&path).unwrap();
    vfs.mark_deleted(id);
    assert!(vfs.is_deleted(id));
    assert_eq!(vfs.file_count(), 0);

    // Reopen through overlay, then make the path unreadable (directory).
    vfs.set_overlay(id, "class Revived { int v; }".to_owned());
    assert!(!vfs.is_deleted(id));
    std::fs::create_dir(&path).unwrap();

    let err = vfs
        .remove_overlay(id)
        .expect_err("directory read must fail reload");
    assert_ne!(err.kind(), std::io::ErrorKind::NotFound);
    assert!(!vfs.has_overlay(id));
    assert!(!vfs.is_deleted(id));
    assert!(vfs.content_hash(id).is_unknown());
    assert_eq!(vfs.file_count(), 1);
    assert_eq!(vfs.all_files().collect::<Vec<_>>(), vec![id]);
    let snapshot = vfs.snapshot_for_scanner();
    assert_eq!(snapshot.files.len(), 1);
    assert_eq!(snapshot.files[0].file, id);
    assert!(snapshot.files[0].mtime.is_none());
}

/// Removing an overlay whose disk file exceeds `max_file_size` returns
/// `TooLarge` with an unknown hash and empty text, and recovers when shrunk.
#[test]
fn remove_overlay_too_large_clears_hash_and_recovers_when_shrunk() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Big.java");
    std::fs::write(&path, "class Big {}").unwrap();

    let mut vfs = Vfs::new().with_max_file_size(64);
    let id = vfs.intern_file(&path, FileLanguage::Java);
    vfs.load_file(id).unwrap();
    vfs.set_overlay(id, "class Big { int x; }".to_owned());

    let huge = format!("class Big {{ /* {} */ }}\n", "x".repeat(128));
    std::fs::write(&path, &huge).unwrap();
    assert!(matches!(
        vfs.remove_overlay(id).unwrap(),
        OverlayRemoval::TooLarge
    ));
    assert!(!vfs.has_overlay(id));
    assert!(!vfs.is_deleted(id));
    assert!(vfs.content_hash(id).is_unknown());
    assert_eq!(vfs.content(id).as_ref(), "");

    let small = "class Big { int ok; }\n";
    std::fs::write(&path, small).unwrap();
    vfs.load_file(id).unwrap();
    assert_eq!(vfs.content(id).as_ref(), small);
    assert_eq!(vfs.content_hash(id), vlie_common::ContentHash::of(small));
}

#[test]
fn a_temporary_clone_never_reuses_ids_of_the_live_vfs() {
    let mut live = Vfs::new();
    let old = live.intern_file("A.java", FileLanguage::Java);
    let mut trial = live.clone();
    let added = trial.intern_file("Trial.java", FileLanguage::Java);
    let view = trial.add_view(added);
    drop(trial);
    let later = live.intern_file("Later.java", FileLanguage::Java);
    assert_ne!(later, old);
    assert_ne!(later, added);
    assert_ne!(later, view);
    assert!(live.lookup(std::path::Path::new("Trial.java")).is_none());

    // A second temporary clone can reuse the ID previously allocated on the
    // shared allocator without colliding with live files or views.
    let mut second_trial = live.clone();
    let reused = second_trial.intern_file_with_id("Trial.java", FileLanguage::Java, Some(added));
    assert_eq!(reused, added);
}

#[test]
fn preferred_id_never_collides_with_an_existing_compilation_view() {
    let tmp = TempDir::new().unwrap();
    let a = tmp.path().join("A.kt");
    let b = tmp.path().join("B.kt");
    std::fs::write(&a, "class A").unwrap();
    std::fs::write(&b, "class B").unwrap();

    let mut vfs = Vfs::new();
    let primary = vfs.intern_file(&a, FileLanguage::Kotlin);
    let view = vfs.add_view(primary);
    // Asking to intern another path under the view's ID must allocate a fresh
    // ID rather than overwriting or colliding with the view.
    let other = vfs.intern_file_with_id(&b, FileLanguage::Kotlin, Some(view));
    assert_ne!(other, primary);
    assert_ne!(other, view);
    assert_eq!(vfs.file_of(view), primary);
    assert_eq!(vfs.file_path(view), vfs.file_path(primary));
}

#[test]
fn concurrent_clones_allocate_disjoint_valid_file_ids() {
    let mut live = Vfs::new();
    let base = live.intern_file("Base.java", FileLanguage::Java);

    let allocated: Vec<FileId> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|worker| {
                let mut clone = live.clone();
                scope.spawn(move || {
                    let mut ids = Vec::new();
                    for i in 0..32 {
                        let id = clone
                            .intern_file(format!("Worker{worker}_{i}.java"), FileLanguage::Java);
                        let view = clone.add_view(id);
                        ids.push(id);
                        ids.push(view);
                    }
                    ids
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    });

    assert_eq!(allocated.len(), 4 * 32 * 2);
    let unique: FxHashSet<FileId> = allocated.iter().copied().collect();
    assert_eq!(unique.len(), allocated.len());
    assert!(!unique.contains(&base));
    assert!(unique.iter().all(|id| id.is_valid()));
}

/// REQ-1085: on sparse VFS storage, overlay edits targeting unregistered,
/// reserved, or unoccupied gap IDs leave the VFS unchanged, while an overlay on
/// a sparse primary or compilation view suppresses disk notifications.
#[test]
fn sparse_overlay_rejects_unregistered_ids_and_ignores_disk_events() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Sparse.java");
    std::fs::write(&path, "class Sparse {}").unwrap();

    let namespace = vlie_vfs::SnapshotIdentityNamespace::validate(1, [FileId::new(200)]).unwrap();
    let mut vfs = Vfs::new();
    vfs.reserve_snapshot_namespace(&namespace);
    let primary = vfs.intern_file_with_id(&path, FileLanguage::Java, Some(FileId::new(200)));
    assert_eq!(primary, FileId::new(200));
    let view = vfs.add_view(primary);

    for missing in [
        FileId::INVALID,
        FileId::new(FileId::RESERVED_BIT),
        FileId::new(199),
        FileId::new(202),
    ] {
        assert!(!vfs.set_overlay(missing, "class Ignored {}"));
        assert!(!vfs.has_overlay(missing));
    }
    assert_eq!(vfs.file_count(), 1);
    assert_eq!(vfs.all_files().collect::<Vec<_>>(), vec![primary]);

    assert!(vfs.set_overlay(view, "class Overlaid {}"));
    assert!(vfs.has_overlay(primary));
    assert!(vfs.has_overlay(view));
    assert!(
        vfs.notify_disk_change(&path, ChangeKind::Modified)
            .is_none()
    );
}
