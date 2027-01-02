// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::panic::{AssertUnwindSafe, catch_unwind};

use tempfile::TempDir;
use vlie_core::{FileId, SnapshotIdentityNamespace};

use std::path::PathBuf;
use vlie_vfs::{FileLanguage, Vfs};

#[test]
fn sparse_validated_snapshot_keeps_sparse_entry_storage_and_ascending_order() {
    let tmp = TempDir::new().unwrap();
    let specs = [
        (tmp.path().join("D.java"), FileId::new(900)),
        (tmp.path().join("A.java"), FileId::new(10)),
        (tmp.path().join("C.java"), FileId::new(250)),
        (tmp.path().join("B.java"), FileId::new(50)),
    ];
    for (path, _) in &specs {
        std::fs::write(path, "class X {}").unwrap();
    }
    let namespace =
        SnapshotIdentityNamespace::validate(specs.len(), specs.iter().map(|(_, id)| *id)).unwrap();

    let mut vfs = Vfs::new();
    vfs.reserve_snapshot_namespace(&namespace);
    for (path, id) in &specs {
        let allocated = vfs.intern_file_with_id(path, FileLanguage::Java, Some(*id));
        assert_eq!(allocated, *id);
    }

    // Views share the primary entry without adding entry slots or scanner
    // duplicates; deleted tombstones stay out of live iterators.
    let view = vfs.add_view(FileId::new(250));
    assert_eq!(view, FileId::new(901));
    vfs.mark_deleted(FileId::new(50));
    assert!(vfs.set_overlay(FileId::new(900), "class DOverlay {}"));

    assert_eq!(vfs.file_path(view), vfs.file_path(FileId::new(250)));
    assert_eq!(vfs.file_of(view), FileId::new(250));

    // The owner storage contract separately verifies its exact physical
    // map length. Through the VFS, installing text via a view must update
    // the same physical entry that the scanner and primary identity use.
    let primary = FileId::new(250);
    let disk_read = vfs.disk_reader().decode_bytes(&specs[2].0, b"class C {}");
    vfs.install(view, disk_read);
    assert_eq!(vfs.disk_content(primary).as_deref(), Some("class C {}"));
    assert_eq!(vfs.disk_content(view).as_deref(), Some("class C {}"));
    assert_eq!(
        vfs.content_hash(primary),
        vlie_core::ContentHash::of("class C {}")
    );
    assert_eq!(vfs.content_hash(view), vfs.content_hash(primary));
    assert!(vfs.disk_content(FileId::new(900)).is_none());

    let expected_ids = vec![FileId::new(10), FileId::new(250), FileId::new(900)];
    assert_eq!(vfs.all_files().collect::<Vec<_>>(), expected_ids);

    let snapshot = vfs.snapshot_for_scanner();
    let scanned_ids: Vec<FileId> = snapshot.files.iter().map(|f| f.file).collect();
    assert_eq!(scanned_ids, expected_ids);
    assert!(snapshot.files[1].decoded_known);
    assert_eq!(snapshot.files[1].hash, vfs.content_hash(view));
    let scanned_paths: Vec<PathBuf> = snapshot.files.iter().map(|f| f.path.clone()).collect();
    assert_eq!(
        scanned_paths,
        vec![
            Vfs::canonical_path(&specs[1].0),
            Vfs::canonical_path(&specs[2].0),
            Vfs::canonical_path(&specs[0].0),
        ]
    );
    let open_flags: Vec<bool> = snapshot.files.iter().map(|f| f.open).collect();
    assert_eq!(open_flags, vec![false, false, true]);
}

#[test]
fn unreserved_and_reserved_preferred_ids_never_advance_allocator() {
    let tmp = TempDir::new().unwrap();
    let mut vfs = Vfs::new();
    for (idx, bad) in [
        FileId::INVALID,
        FileId::new(FileId::RESERVED_BIT),
        FileId::new(FileId::RESERVED_BIT | 42),
        FileId::new(500_000_000),
        FileId::new(10),
    ]
    .into_iter()
    .enumerate()
    {
        let path = tmp.path().join(format!("F{idx}.java"));
        std::fs::write(&path, "class F {}").unwrap();
        let allocated = vfs.intern_file_with_id(&path, FileLanguage::Java, Some(bad));
        assert_eq!(allocated, FileId::new(idx as u32));
    }
    assert_eq!(vfs.file_count(), 5);
    assert_eq!(
        vfs.intern_file(tmp.path().join("Next.java"), FileLanguage::Java),
        FileId::new(5)
    );
}

#[test]
fn allocator_refuses_occupied_preferred_primary_and_view_ids() {
    let tmp = TempDir::new().unwrap();
    let a = tmp.path().join("A.java");
    let b = tmp.path().join("B.java");
    let c = tmp.path().join("C.java");
    for path in [&a, &b, &c] {
        std::fs::write(path, "class X {}").unwrap();
    }
    let mut vfs = Vfs::new();
    let primary_a = vfs.intern_file(&a, FileLanguage::Java);
    let primary_b = vfs.intern_file(&b, FileLanguage::Java);
    let view_a = vfs.add_view(primary_a);
    assert_eq!(
        (primary_a, primary_b, view_a),
        (FileId::new(0), FileId::new(1), FileId::new(2))
    );

    // Existing primary and view IDs are below the monotonic allocator.
    // Neither may be reused for another path even when explicitly preferred.
    let primary_c = vfs.intern_file_with_id(&c, FileLanguage::Java, Some(primary_b));
    assert_eq!(primary_c, FileId::new(3));
    let d = tmp.path().join("D.java");
    let primary_d = vfs.intern_file_with_id(&d, FileLanguage::Java, Some(view_a));
    assert_eq!(primary_d, FileId::new(4));
    assert_eq!(vfs.lookup(&a), Some(primary_a));
    assert_eq!(vfs.lookup(&b), Some(primary_b));
    assert_eq!(vfs.file_of(view_a), primary_a);
    assert_eq!(vfs.file_path(view_a), vfs.file_path(primary_a));
}

#[test]
fn unregistered_identity_has_no_views_and_cannot_create_one() {
    let mut vfs = Vfs::new();
    let unknown = FileId::new(72);
    assert_eq!(vfs.ids_of(unknown), [unknown]);
    assert_eq!(vfs.file_of(unknown), unknown);
    assert!(vfs.file_path(unknown).as_os_str().is_empty());
    assert!(catch_unwind(AssertUnwindSafe(|| vfs.add_view(unknown))).is_err());
    let file = vfs.intern_known_canonical("A.java".into(), FileLanguage::Java, None);
    assert_eq!(file, FileId::new(0));
    assert_eq!(vfs.add_view(file), FileId::new(1));
}

#[test]
fn canonical_tombstone_keeps_identity_and_subtree_walk_uses_components() {
    let root = Vfs::canonical_path(std::path::Path::new("source-root"));
    let src = root.join("src");
    let a = src.join("A.java");
    let b = root.join("src2/B.kt");
    let mut vfs = Vfs::new();
    let aid = vfs.intern_known_canonical(a.clone(), FileLanguage::Java, None);
    let bid = vfs.intern_known_canonical(b.clone(), FileLanguage::Kotlin, None);
    assert_eq!(vfs.files_at_or_under(&src).collect::<Vec<_>>(), [aid]);
    assert_eq!(vfs.files_at_or_under(&root).count(), 2);
    assert_eq!(vfs.files_at_or_under(&b).collect::<Vec<_>>(), [bid]);
    vfs.mark_deleted(aid);
    assert_eq!(
        vfs.intern_known_canonical(a.clone(), FileLanguage::Java, Some(bid)),
        aid
    );
    assert_eq!(vfs.lookup_canonical(&a), Some(aid));
    assert!(vfs.is_deleted(aid));
    assert!(vfs.files_at_or_under(&src).next().is_none());
    assert!(vfs.set_overlay(aid, "class Restored {}"));
    assert_eq!(vfs.files_at_or_under(&src).collect::<Vec<_>>(), [aid]);
}

#[test]
fn reserving_a_smaller_snapshot_namespace_cannot_rewind_live_allocations() {
    let mut vfs = Vfs::new();
    let namespace = SnapshotIdentityNamespace::validate(1, [FileId::new(50)]).unwrap();
    vfs.reserve_snapshot_namespace(&namespace);
    let a = vfs.intern_known_canonical("A.kt".into(), FileLanguage::Kotlin, None);
    assert_eq!(a, FileId::new(51));
    let smaller = SnapshotIdentityNamespace::validate(1, [FileId::new(2)]).unwrap();
    vfs.reserve_snapshot_namespace(&smaller);
    assert_eq!(vfs.add_view(a), FileId::new(52));
}
