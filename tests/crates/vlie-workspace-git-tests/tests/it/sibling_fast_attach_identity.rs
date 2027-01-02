// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_core::{FileId, SnapshotIdentityNamespace};
use vlie_salsa::VlieDatabase;
use vlie_vfs::{FileLanguage, Vfs};

use super::sibling_snapshot_recovery::{clone_base_with, setup_worktrees};
use vlie_workspace::interner::{ContentInterner, InternerPartition, TenantId};
use vlie_workspace_git::prepare_sibling_attach;
use vlie_workspace_git::{apply_prepared_attach, bootstrap_workspace_interned};

#[test]
fn valid_sparse_sibling_snapshot_uses_fast_attach_and_preserves_identities() {
    let tmp = tempfile::tempdir().unwrap();
    let (base_dir, siblings) = setup_worktrees(tmp.path(), 4, &["sib-b"]);
    let interner = ContentInterner::new();
    let partition = InternerPartition::new(
        TenantId::LOCAL,
        vlie_project_model::repo_group_id(&base_dir),
    );

    let mut db_a = VlieDatabase::new();
    let mut vfs_a = Vfs::new();
    let report_a =
        bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
    let base_a = report_a.sibling_base.expect("valid base");
    assert!(base_a.has_scan_template());

    let mut base_trees_by_rel = FxHashMap::default();
    for (idx, file) in base_a.files().iter().enumerate() {
        let sf = db_a.lookup_file(file.file_id).unwrap();
        base_trees_by_rel.insert(
            base_a.relative_paths()[idx].clone(),
            Arc::clone(sf.content(&db_a)),
        );
    }

    let sparse_ids = [
        FileId::new(2),
        FileId::new(19),
        FileId::new(140),
        FileId::new(600),
    ];
    let sparse_base = clone_base_with(&base_a, |_, files| {
        for (file, id) in files.iter_mut().zip(sparse_ids) {
            file.file_id = id;
        }
    });
    assert!(sparse_base.has_scan_template());
    assert!(sparse_base.validate_identities().is_ok());

    let mut db_b = VlieDatabase::new();
    let mut vfs_b = Vfs::new();
    let reader_b = vfs_b.disk_reader();
    let prepared = prepare_sibling_attach(
        &siblings[0],
        &reader_b,
        Some(&sparse_base),
        &interner,
        partition,
        || {},
    );
    assert!(
        prepared.is_fast(),
        "valid sparse snapshot with scan_template must execute fast rebase attach"
    );
    let report_b = apply_prepared_attach(&mut db_b, &mut vfs_b, prepared, &interner);
    assert_eq!(report_b.delta_files, Some(0));
    assert_eq!(report_b.interned_hits, 4);
    assert_eq!(report_b.disk_reads, 0);
    assert_eq!(report_b.bootstrap.files_indexed, sparse_ids);
    assert_eq!(vfs_b.all_files().collect::<Vec<_>>(), sparse_ids);

    for (idx, &id) in report_b.bootstrap.files_indexed.iter().enumerate() {
        let sf_b = db_b.lookup_file(id).unwrap();
        let base_text = &base_trees_by_rel[&sparse_base.relative_paths()[idx]];
        assert!(Arc::ptr_eq(base_text, sf_b.content(&db_b)));
    }

    // Fresh post-reservation allocation must start strictly past 600.
    let extra_path = siblings[0].join("src/main/java/p/Fresh.java");
    fs::write(&extra_path, "package p; class Fresh {}").unwrap();
    let fresh_id = vfs_b.intern_file(&extra_path, FileLanguage::Java);
    assert_eq!(fresh_id, FileId::new(601));
}

#[test]
fn fast_attach_compacts_published_snapshot_when_target_ids_exceed_bound() {
    let tmp = tempfile::tempdir().unwrap();
    let (base_dir, siblings) = setup_worktrees(tmp.path(), 2, &["sib-b"]);
    let interner = ContentInterner::new();
    let partition = InternerPartition::new(
        TenantId::LOCAL,
        vlie_project_model::repo_group_id(&base_dir),
    );

    let mut db_a = VlieDatabase::new();
    let mut vfs_a = Vfs::new();
    let report_a =
        bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
    let base_a = report_a.sibling_base.expect("valid base");
    assert!(base_a.has_scan_template());

    // Pre-populate target Vfs as in a multi-root session where an earlier
    // root already occupies IDs 0..1200 (exceeding `max_id_exclusive(2)`).
    let mut db_b = VlieDatabase::new();
    let mut vfs_b = Vfs::new();
    let other_root = tmp.path().join("other");
    fs::create_dir_all(&other_root).unwrap();
    let occupied = SnapshotIdentityNamespace::validate(1200, (0..1200).map(FileId::new)).unwrap();
    vfs_b.reserve_snapshot_namespace(&occupied);
    for i in 0..2 {
        let p = other_root.join(format!("Occupied{i}.java"));
        fs::write(&p, format!("class Occupied{i} {{}}")).unwrap();
        let id = vfs_b.intern_file_with_id(&p, FileLanguage::Java, Some(FileId::new(i)));
        assert_eq!(id, FileId::new(i));
    }

    let reader_b = vfs_b.disk_reader();
    let prepared = prepare_sibling_attach(
        &siblings[0],
        &reader_b,
        Some(&base_a),
        &interner,
        partition,
        || {},
    );
    assert!(prepared.is_fast());
    let report_b = apply_prepared_attach(&mut db_b, &mut vfs_b, prepared, &interner);

    // Live Vfs keeps disjoint high IDs (>= 1200) without disturbing Root 1,
    // while the published snapshot compacts its exported IDs to 0..2.
    assert_eq!(
        report_b.bootstrap.files_indexed,
        vec![FileId::new(1200), FileId::new(1201)]
    );
    let published = report_b
        .sibling_base
        .expect("fast attach must publish compacted valid snapshot");
    assert!(published.validate_identities().is_ok());
    assert_eq!(published.files()[0].file_id, FileId::new(0));
    assert_eq!(published.files()[1].file_id, FileId::new(1));
}

#[cfg(unix)]
#[test]
fn unreadable_generated_root_prevents_fast_attach() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let (base_dir, siblings) = setup_worktrees(tmp.path(), 2, &["sib-b"]);
    let interner = ContentInterner::new();
    let partition = InternerPartition::new(
        TenantId::LOCAL,
        vlie_project_model::repo_group_id(&base_dir),
    );
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace_interned(&mut db, &mut vfs, &base_dir, &interner, partition);
    let base = report.sibling_base.unwrap();
    let target = &siblings[0];
    let reader = Vfs::new().disk_reader();
    let prepare =
        || prepare_sibling_attach(target, &reader, Some(&base), &interner, partition, || {});
    assert!(prepare().is_fast());
    let generated = target.join("target/generated-sources");
    fs::create_dir_all(generated.parent().unwrap()).unwrap();
    // A circular path yields an I/O failure even for privileged test users.
    // The delta walk sees only a symlink with no source suffix; generated
    // source probing must separately reject it as unreadable.
    symlink("generated-sources", &generated).unwrap();
    let delta =
        vlie_workspace_git::worktree_delta(&base_dir, target, base.relative_paths()).unwrap();
    assert!(delta.added.is_empty() && delta.deleted.is_empty() && delta.modified.is_empty());
    assert!(fs::metadata(&generated).is_err());
    let prepared = prepare();
    assert!(!prepared.is_fast());
    assert_eq!(prepared.delta_files, Some(0));
    fs::remove_file(generated).unwrap();
    assert!(prepare().is_fast());
}

#[test]
fn prepared_fast_attach_reports_all_files_and_only_uncached_artifacts() {
    let tmp = tempfile::tempdir().unwrap();
    let (base_dir, siblings) = setup_worktrees(tmp.path(), 2, &["sib-b"]);
    let interner = ContentInterner::new();
    let partition = InternerPartition::new(
        TenantId::LOCAL,
        vlie_project_model::repo_group_id(&base_dir),
    );
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace_interned(&mut db, &mut vfs, &base_dir, &interner, partition);
    let base = report.sibling_base.unwrap();
    let cached = base.files()[0].file_id;
    let sf = db.lookup_file(cached).unwrap();
    let _tree = vlie_item_tree::queries::item_tree(&db, sf);
    let target = &siblings[0];
    let reader = Vfs::new().disk_reader();
    let mut total = None;
    let mut progress = 0;
    let prepared = vlie_workspace_git::prepare_sibling_attach_with_progress(
        target,
        &reader,
        Some(&base),
        &interner,
        partition,
        |count| total = Some(count),
        || progress += 1,
    );
    assert!(prepared.is_fast());
    assert_eq!(total, Some(2));
    assert_eq!(progress, 2);
    assert_eq!(prepared.file_count(), 2);
    let all = prepared.read_files();
    assert_eq!(all.len(), 2);
    let canonical = target.canonicalize().unwrap();
    for (file, read) in base.files().iter().zip(&all) {
        assert_eq!(file.hash, read.content_hash);
        assert!(vlie_core::path_from_logical(read.path.as_str()).starts_with(&canonical));
    }
    let uncached = prepared.uncached_read_files();
    assert_eq!(uncached, [all[1].clone()]);
}
