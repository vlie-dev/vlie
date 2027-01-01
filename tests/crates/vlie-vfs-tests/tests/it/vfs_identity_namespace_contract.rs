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

    assert_eq!(
        vfs.physical_entry_count(),
        4,
        "sparse map holds only physical files"
    );
    assert_eq!(vfs.file_path(view), vfs.file_path(FileId::new(250)));
    assert_eq!(vfs.file_of(view), FileId::new(250));

    let expected_ids = vec![FileId::new(10), FileId::new(250), FileId::new(900)];
    assert_eq!(vfs.all_files().collect::<Vec<_>>(), expected_ids);

    let snapshot = vfs.snapshot_for_scanner();
    let scanned_ids: Vec<FileId> = snapshot.files.iter().map(|f| f.file).collect();
    assert_eq!(scanned_ids, expected_ids);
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
    assert_eq!(vfs.physical_entry_count(), 5);
    assert_eq!(vfs.next_file_id_candidate(), 5);
}

#[test]
fn allocator_issues_max_once_and_panics_at_reserved_boundary() {
    let mut vfs = Vfs::new();
    vfs.test_set_file_id_candidate(FileId::MAX_INDEX);

    let last = vfs.test_allocate_id();
    assert_eq!(last, FileId::MAX);
    assert!(last.is_valid());
    assert_eq!(vfs.next_file_id_candidate(), FileId::RESERVED_BIT);

    // `vfs` is only inspected after the unwind for the atomic counter value,
    // which `alloc_id` checks before mutating anything.
    let exhausted = catch_unwind(AssertUnwindSafe(|| vfs.test_allocate_id()));
    assert!(
        exhausted.is_err(),
        "allocating past FileId::MAX must panic instead of issuing reserved IDs or wrapping"
    );
    assert_eq!(vfs.next_file_id_candidate(), FileId::RESERVED_BIT);
}

#[test]
fn allocator_skips_occupied_primary_and_view_candidates() {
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

    // Rewind the allocator to force the CAS loop across occupied primary
    // and compilation-view candidates.
    vfs.test_set_file_id_candidate(0);
    let primary_c = vfs.intern_file(&c, FileLanguage::Java);
    assert_eq!(primary_c, FileId::new(3));
    assert_eq!(vfs.next_file_id_candidate(), 4);
    assert_eq!(vfs.lookup(&a), Some(primary_a));
    assert_eq!(vfs.lookup(&b), Some(primary_b));
    assert_eq!(vfs.file_of(view_a), primary_a);
    assert_eq!(vfs.file_path(view_a), vfs.file_path(primary_a));
}
