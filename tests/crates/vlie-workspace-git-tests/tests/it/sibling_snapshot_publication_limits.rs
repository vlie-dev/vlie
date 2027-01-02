// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use vlie_salsa::VlieDatabase;

use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use vlie_core::{FileId, SnapshotIdentityError, SnapshotIdentityNamespace};
use vlie_vfs::{FileLanguage, SourceEncoding, Vfs};
use vlie_workspace::interner::TenantId;
use vlie_workspace::interner::{ContentInterner, InternerPartition};
use vlie_workspace_git::{SiblingBase, attach::snapshot::*};

#[test]
fn publish_rejects_unrepresentable_file_count_and_compacts_build_and_refresh() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let survivor_path = root.join("Survivor.java");
    fs::write(&survivor_path, "class Survivor {}\n").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let many_ids: Vec<FileId> = (0..2001).map(FileId::new).collect();
    let ns = SnapshotIdentityNamespace::validate(2001, many_ids).unwrap();
    vfs.reserve_snapshot_namespace(&ns);
    let live_id =
        vfs.intern_file_with_id(&survivor_path, FileLanguage::Java, Some(FileId::new(2000)));
    assert_eq!(live_id, FileId::new(2000));
    vfs.load_file(live_id).unwrap();

    let interner = ContentInterner::new();
    let partition =
        InternerPartition::new(TenantId::LOCAL, vlie_project_model::repo_group_id(&root));
    let entry = interner.intern(
        partition,
        vfs.content_hash(live_id),
        vlie_core::Language::Java,
        vfs.disk_content(live_id).unwrap(),
    );
    let mut interned_by_id = FxHashMap::default();
    interned_by_id.insert(live_id, Arc::clone(&entry));

    // 1. `build_sibling_base` compacts extreme sparse survivors without
    //    mutating the live VFS.
    let meta = FileMetaSnapshot {
        path_versions: BTreeMap::new(),
        path_modules: BTreeMap::new(),
        path_compilations: BTreeMap::new(),
        classpath_incomplete: FxHashSet::default(),
        trusted: FxHashSet::default(),
    };
    let built = build_sibling_base(SiblingBaseBuild {
        root: root.clone(),
        model_fingerprint: 0,
        vfs: &vfs,
        files_indexed: &[live_id],
        interned_by_id: &interned_by_id,
        meta: &meta,
        copy_keepers_rel: FxHashSet::default(),
        generated_roots_rel: Vec::new(),
        scan_template: None,
    })
    .expect("compacted build snapshot must publish");
    assert_eq!(vfs.lookup(&survivor_path), Some(FileId::new(2000)));
    assert!(built.validate_identities().is_ok());
    assert_eq!(built.files()[0].file_id, FileId::new(0));

    // 2. `refresh_sibling_base` compacts the same sparse survivor without
    //    mutating the live VFS.
    let (refreshed, _retention) = refresh_sibling_base(
        &mut db,
        &vfs,
        RefreshSiblingBaseArgs {
            root: &root,
            model_fingerprint: 0,
            files_indexed: &[live_id],
            copy_keepers: &BTreeSet::new(),
            generated_roots_rel: Vec::new(),
            interner: &interner,
            partition,
        },
    );
    let refreshed = refreshed.expect("compacted refresh snapshot must publish");
    assert_eq!(vfs.lookup(&survivor_path), Some(FileId::new(2000)));
    assert!(refreshed.validate_identities().is_ok());
    assert_eq!(refreshed.files()[0].file_id, FileId::new(0));

    // 3. Unrepresentable count (`files.len() > max_file_count`) is
    //    explicitly rejected and omitted instead of publishing an invalid
    //    snapshot.
    let mut oversized_files = Vec::new();
    let mut oversized_paths = Vec::new();
    for idx in 0..3 {
        oversized_paths.push(PathBuf::from(format!("F{idx}.java")));
        oversized_files.push(SiblingFile {
            file_id: FileId::new(idx as u32),
            language: FileLanguage::Java,
            encoding: SourceEncoding::default(),
            hash: vfs.content_hash(live_id),
            undecodable: None,
            disk_mtime: None,
            interned: Arc::clone(&entry),
            version: None,
            module: None,
            compilation: None,
            classpath_incomplete: false,
            trusted: false,
        });
    }
    assert_eq!(
        normalize_snapshot_file_ids_with_max(&mut oversized_files, 2),
        Err(SnapshotIdentityError::FileCountOutOfRange {
            file_count: 3,
            max: 2,
        })
    );
    let unpublishable = SiblingBase::test_snapshot(root, oversized_paths, oversized_files);
    assert!(publish_sibling_base_with_max(unpublishable, 2).is_none());
}

#[test]
fn exported_ids_preserve_valid_sparse_values_and_compact_invalid_values() {
    let text: Arc<str> = Arc::from("class C {}");
    let hash = vlie_core::ContentHash::of(&text);
    let interner = ContentInterner::new();
    let partition = InternerPartition::new(
        TenantId::LOCAL,
        vlie_project_model::repo_group_id(std::path::Path::new("")),
    );
    let interned = interner.intern(partition, hash, vlie_core::Language::Java, text);
    let file = |file_id| SiblingFile {
        file_id,
        language: FileLanguage::Java,
        encoding: SourceEncoding::default(),
        hash,
        undecodable: None,
        disk_mtime: None,
        interned: Arc::clone(&interned),
        version: None,
        module: None,
        compilation: None,
        classpath_incomplete: false,
        trusted: false,
    };
    let max = SnapshotIdentityNamespace::max_id_exclusive(2);
    let last_valid = FileId::new(max - 1);
    let mut files = [file(last_valid), file(FileId::new(0))];
    assert!(normalize_snapshot_file_ids_with_max(&mut files, 2).is_ok());
    assert_eq!(
        files.each_ref().map(|file| file.file_id),
        [last_valid, FileId::new(0)]
    );
    for bad_id in [
        FileId::INVALID,
        last_valid,
        FileId::new(max),
        FileId::new(FileId::RESERVED_BIT),
    ] {
        let mut files = [file(last_valid), file(bad_id)];
        assert!(normalize_snapshot_file_ids_with_max(&mut files, 2).is_ok());
        assert_eq!(
            files.each_ref().map(|file| file.file_id),
            [FileId::new(0), FileId::new(1)]
        );
        assert!(
            files
                .iter()
                .all(|file| Arc::ptr_eq(&file.interned, &interned))
        );
    }
    assert!(matches!(
        normalize_snapshot_file_ids_with_max(&mut files, 1),
        Err(SnapshotIdentityError::FileCountOutOfRange {
            file_count: 2,
            max: 1
        })
    ));
    assert_eq!(
        files.each_ref().map(|file| file.file_id),
        [last_valid, FileId::new(0)]
    );
}

#[test]
fn refreshed_snapshot_uses_disk_content_even_with_an_editor_overlay() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let path = root.join("Source.java");
    let disk = "class Source { int disk; }";
    let overlay = "class Source { int unsaved; }";
    fs::write(&path, disk).unwrap();
    let mut vfs = Vfs::new();
    let mut db = VlieDatabase::new();
    let id = vfs.intern_file(&path, FileLanguage::Java);
    vfs.load_file(id).unwrap();
    assert!(vfs.set_overlay(id, overlay));
    let interner = ContentInterner::new();
    let partition =
        InternerPartition::new(TenantId::LOCAL, vlie_project_model::repo_group_id(&root));
    let (snapshot, _retention) = refresh_sibling_base(
        &mut db,
        &vfs,
        RefreshSiblingBaseArgs {
            root: &root,
            model_fingerprint: 0,
            files_indexed: &[id],
            copy_keepers: &BTreeSet::new(),
            generated_roots_rel: Vec::new(),
            interner: &interner,
            partition,
        },
    );
    let snapshot = snapshot.unwrap();
    assert_eq!(snapshot.relative_paths(), [PathBuf::from("Source.java")]);
    let file = &snapshot.files()[0];
    assert_eq!(file.interned.content().as_ref(), disk);
    assert_eq!(file.hash, vlie_core::ContentHash::of(disk));
    assert_ne!(file.hash, vlie_core::ContentHash::of(overlay));
    assert!(vfs.has_overlay(id));
}
