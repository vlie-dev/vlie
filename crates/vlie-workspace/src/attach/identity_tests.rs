// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Snapshot identity namespace validation, sparse snapshot attach, concurrent
//! attach, multi-root safety, and recovery tests.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_common::{FileId, SnapshotIdentityError, SnapshotIdentityNamespace};
use vlie_salsa::VlieDatabase;
use vlie_vfs::Vfs;

use super::snapshot::SiblingFile;
use super::{
    PreparedBody, RefreshSiblingBaseArgs, SiblingBase, apply_prepared_attach,
    attach_sibling_workspace, bootstrap_workspace_interned, prepare_sibling_attach,
    refresh_sibling_base,
};
use crate::bootstrap::{SeededScanEntry, apply_workspace_scan, scan_workspace};
use crate::interner::{ContentInterner, InternerPartition, TenantId};

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?} failed: {status}");
}

fn clone_base_with(
    base: &SiblingBase,
    mutate: impl FnOnce(&mut Vec<PathBuf>, &mut Vec<SiblingFile>),
) -> SiblingBase {
    let mut relative_paths = base.relative_paths.to_vec();
    let mut files: Vec<SiblingFile> = base
        .files
        .iter()
        .map(|f| SiblingFile {
            file_id: f.file_id,
            language: f.language,
            encoding: f.encoding.clone(),
            hash: f.hash,
            undecodable: f.undecodable.clone(),
            disk_mtime: f.disk_mtime,
            interned: Arc::clone(&f.interned),
            version: f.version,
            module: f.module.clone(),
            compilation: f.compilation.clone(),
            classpath_incomplete: f.classpath_incomplete,
            trusted: f.trusted,
        })
        .collect();
    mutate(&mut relative_paths, &mut files);
    SiblingBase {
        root: base.root.clone(),
        model_fingerprint: base.model_fingerprint,
        relative_paths: Arc::from(relative_paths),
        files,
        hashes: base.hashes.clone(),
        copy_keepers_rel: base.copy_keepers_rel.clone(),
        generated_roots_rel: base.generated_roots_rel.clone(),
        scan_template: None,
    }
}

fn setup_worktrees(tmp: &Path, file_count: usize, siblings: &[&str]) -> (PathBuf, Vec<PathBuf>) {
    let base_dir = tmp.join("base");
    fs::create_dir_all(base_dir.join("src/main/java/p")).unwrap();
    for i in 0..file_count {
        fs::write(
            base_dir.join(format!("src/main/java/p/C{i}.java")),
            format!("package p;\npublic class C{i} {{ int v = {i}; }}\n"),
        )
        .unwrap();
    }
    git(&base_dir, &["init", "-q"]);
    git(&base_dir, &["add", "-A"]);
    git(&base_dir, &["commit", "-qm", "init"]);

    let mut sibling_dirs = Vec::with_capacity(siblings.len());
    for name in siblings {
        let dir = tmp.join(name);
        git(
            &base_dir,
            &["worktree", "add", "-q", "--detach", dir.to_str().unwrap()],
        );
        sibling_dirs.push(dir);
    }
    (base_dir, sibling_dirs)
}

#[test]
fn malformed_sibling_snapshots_are_rejected_and_recovered_via_cold_discovery() {
    let tmp = tempfile::tempdir().unwrap();
    let (base_dir, siblings) = setup_worktrees(tmp.path(), 4, &["sib-b", "sib-c"]);
    let interner = ContentInterner::new();
    let partition = InternerPartition::new(TenantId::LOCAL, vlie_project::repo_group_id(&base_dir));

    let mut db_a = VlieDatabase::new();
    let mut vfs_a = Vfs::new();
    let report_a =
        bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
    assert_eq!(report_a.bootstrap.files_indexed.len(), 4);

    let too_sparse = SnapshotIdentityNamespace::max_id_exclusive(4);
    let corrupted_cases: Vec<(&str, SiblingBase)> = vec![
        (
            "invalid FileId::INVALID",
            clone_base_with(&report_a.sibling_base, |_, files| {
                files[0].file_id = FileId::INVALID;
            }),
        ),
        (
            "reserved high-bit FileId",
            clone_base_with(&report_a.sibling_base, |_, files| {
                files[1].file_id = FileId::new(FileId::RESERVED_BIT | 3);
            }),
        ),
        (
            "out of supported snapshot range",
            clone_base_with(&report_a.sibling_base, |_, files| {
                files[2].file_id = FileId::new(SnapshotIdentityNamespace::MAX_FILE_ID + 1);
            }),
        ),
        (
            "overly sparse relative to file_count",
            clone_base_with(&report_a.sibling_base, |_, files| {
                files[3].file_id = FileId::new(too_sparse);
            }),
        ),
        (
            "duplicate preferred FileId",
            clone_base_with(&report_a.sibling_base, |_, files| {
                files[1].file_id = files[0].file_id;
            }),
        ),
        (
            "mismatched paths and files lengths",
            clone_base_with(&report_a.sibling_base, |paths, _| {
                paths.pop();
            }),
        ),
        (
            "duplicate relative path",
            clone_base_with(&report_a.sibling_base, |paths, _| {
                paths[1] = paths[0].clone();
            }),
        ),
    ];

    for (label, corrupt) in corrupted_cases {
        let mut db_b = VlieDatabase::new();
        let mut vfs_b = Vfs::new();
        let report_b = attach_sibling_workspace(
            &mut db_b,
            &mut vfs_b,
            &corrupt,
            &siblings[0],
            &interner,
            partition,
        );
        assert_eq!(
            report_b.delta_files, None,
            "corrupted snapshot ({label}) must fall back to cold discovery"
        );
        assert_eq!(report_b.interned_hits, 0, "case: {label}");
        assert_eq!(report_b.disk_reads, 4, "case: {label}");
        assert_eq!(report_b.bootstrap.files_indexed.len(), 4, "case: {label}");
        assert_eq!(
            report_b.bootstrap.files_indexed,
            (0..4).map(FileId::new).collect::<Vec<_>>(),
            "recovered snapshot must allocate fresh compact IDs ({label})"
        );
        assert!(
            report_b.sibling_base.validate_identities().is_ok(),
            "rebuilt snapshot must validate ({label})"
        );

        // Populate ItemTrees on the recovered session, then confirm a third
        // sibling attaches warmly against the rebuilt snapshot.
        let mut trees_b = FxHashMap::default();
        for &id in &report_b.bootstrap.files_indexed {
            let sf = db_b.lookup_file(id).unwrap();
            trees_b.insert(id, vlie_def::queries::item_tree(&db_b, sf).clone());
        }

        let mut db_c = VlieDatabase::new();
        let mut vfs_c = Vfs::new();
        let reader_c = vfs_c.disk_reader();
        let prepared_c = prepare_sibling_attach(
            &siblings[1],
            &reader_c,
            Some(&report_b.sibling_base),
            &interner,
            partition,
            || {},
        );
        assert!(
            matches!(prepared_c.body, PreparedBody::Fast(_)),
            "recovered snapshot must enable warm fast attach ({label})"
        );
        let report_c = apply_prepared_attach(&mut db_c, &mut vfs_c, prepared_c, &interner);
        assert_eq!(report_c.delta_files, Some(0), "case: {label}");
        assert_eq!(report_c.interned_hits, 4, "case: {label}");
        assert_eq!(report_c.disk_reads, 0, "case: {label}");
        for &id in &report_c.bootstrap.files_indexed {
            let sf_c = db_c.lookup_file(id).unwrap();
            let tree_c = vlie_def::queries::item_tree(&db_c, sf_c).clone();
            assert!(
                Arc::ptr_eq(&trees_b[&id], &tree_c),
                "rebuilt snapshot must share ItemTrees zero-copy ({label})"
            );
        }
    }
}

#[test]
fn valid_sparse_sibling_snapshot_preserves_identities_and_compilation_views() {
    let tmp = tempfile::tempdir().unwrap();
    let (base_dir, siblings) = setup_worktrees(tmp.path(), 4, &["sib-b"]);
    let interner = ContentInterner::new();
    let partition = InternerPartition::new(TenantId::LOCAL, vlie_project::repo_group_id(&base_dir));

    let mut db_a = VlieDatabase::new();
    let mut vfs_a = Vfs::new();
    let report_a =
        bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);

    // Construct a valid sparse snapshot within `max_id_exclusive(4) = 1088`
    // (as produced after views, deletions, and temporary clones).
    let sparse_ids = [
        FileId::new(2),
        FileId::new(19),
        FileId::new(140),
        FileId::new(600),
    ];
    let sparse_base = clone_base_with(&report_a.sibling_base, |_, files| {
        for (file, id) in files.iter_mut().zip(sparse_ids) {
            file.file_id = id;
        }
    });
    assert!(sparse_base.validate_identities().is_ok());

    let mut db_b = VlieDatabase::new();
    let mut vfs_b = Vfs::new();
    let report_b = attach_sibling_workspace(
        &mut db_b,
        &mut vfs_b,
        &sparse_base,
        &siblings[0],
        &interner,
        partition,
    );
    assert_eq!(report_b.delta_files, Some(0));
    assert_eq!(report_b.interned_hits, 4);
    assert_eq!(report_b.disk_reads, 0);
    assert_eq!(report_b.bootstrap.files_indexed, sparse_ids);
    assert_eq!(vfs_b.all_files().collect::<Vec<_>>(), sparse_ids);

    // Adding a compilation view must allocate past the reserved namespace and
    // preserve stable primary/view mapping.
    let view = vfs_b.add_view(sparse_ids[1]);
    assert_eq!(view, FileId::new(601));
    assert_eq!(vfs_b.file_of(view), sparse_ids[1]);
    assert_eq!(vfs_b.ids_of(sparse_ids[1]), vec![sparse_ids[1], view]);
    assert_eq!(vfs_b.file_path(view), vfs_b.file_path(sparse_ids[1]));
}

#[test]
fn seeded_workspace_scan_rejects_malformed_preferred_ids_and_allocates_fresh() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/A.java"), "class A {}\n").unwrap();
    fs::write(root.join("src/B.java"), "class B {}\n").unwrap();

    let interner = ContentInterner::new();
    let partition = InternerPartition::new(TenantId::LOCAL, vlie_project::repo_group_id(&root));

    for bad_pair in [
        [FileId::INVALID, FileId::new(1)],
        [FileId::new(FileId::RESERVED_BIT), FileId::new(1)],
        [FileId::new(3), FileId::new(3)],
        [
            FileId::new(0),
            FileId::new(SnapshotIdentityNamespace::max_id_exclusive(2)),
        ],
    ] {
        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let mut scan = scan_workspace(&root, &vfs.disk_reader());
        assert_eq!(scan.discovered.len(), 2);
        for ((path, _, read), bad_id) in scan.discovered.iter().zip(bad_pair) {
            let Ok(vlie_vfs::DiskRead::Loaded { content, hash, .. }) = read else {
                panic!("expected loaded source");
            };
            let entry = interner.intern(
                partition,
                *hash,
                vlie_common::Language::Java,
                Arc::clone(content),
            );
            scan.seeded.insert(
                path.clone(),
                SeededScanEntry {
                    preferred_id: Some(bad_id),
                    interned: entry,
                    known_canonical: true,
                },
            );
        }
        let report = apply_workspace_scan(&mut db, &mut vfs, scan);
        assert_eq!(
            report.files_indexed,
            vec![FileId::new(0), FileId::new(1)],
            "invalid preferred pair {bad_pair:?} must fall back to fresh dense IDs"
        );
    }
}

#[test]
fn concurrent_sibling_attach_handles_valid_sparse_and_corrupted_snapshots() {
    let tmp = tempfile::tempdir().unwrap();
    let (base_dir, siblings) =
        setup_worktrees(tmp.path(), 6, &["sib-1", "sib-2", "sib-3", "sib-4"]);
    let interner = ContentInterner::new();
    let partition = InternerPartition::new(TenantId::LOCAL, vlie_project::repo_group_id(&base_dir));

    let mut db_a = VlieDatabase::new();
    let mut vfs_a = Vfs::new();
    let report_a =
        bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);

    let sparse_ids = [
        FileId::new(1),
        FileId::new(9),
        FileId::new(25),
        FileId::new(80),
        FileId::new(200),
        FileId::new(512),
    ];
    let valid_sparse = Arc::new(clone_base_with(&report_a.sibling_base, |_, files| {
        for (file, id) in files.iter_mut().zip(sparse_ids) {
            file.file_id = id;
        }
    }));

    // 1. Four concurrent attaches against a valid sparse snapshot.
    std::thread::scope(|scope| {
        let handles: Vec<_> = siblings
            .iter()
            .map(|dir| {
                let base = Arc::clone(&valid_sparse);
                let interner = &interner;
                scope.spawn(move || {
                    let mut db = VlieDatabase::new();
                    let mut vfs = Vfs::new();
                    let report =
                        attach_sibling_workspace(&mut db, &mut vfs, &base, dir, interner, partition);
                    assert_eq!(report.delta_files, Some(0));
                    assert_eq!(report.interned_hits, 6);
                    assert_eq!(report.disk_reads, 0);
                    assert_eq!(report.bootstrap.files_indexed, sparse_ids);
                    assert!(report.sibling_base.validate_identities().is_ok());
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
    });

    // 2. Four concurrent attaches against a corrupted snapshot recover cleanly.
    let corrupted = Arc::new(clone_base_with(&report_a.sibling_base, |_, files| {
        files[2].file_id = FileId::new(FileId::RESERVED_BIT | 99);
    }));
    std::thread::scope(|scope| {
        let handles: Vec<_> = siblings
            .iter()
            .map(|dir| {
                let base = Arc::clone(&corrupted);
                let interner = &interner;
                scope.spawn(move || {
                    let mut db = VlieDatabase::new();
                    let mut vfs = Vfs::new();
                    let report =
                        attach_sibling_workspace(&mut db, &mut vfs, &base, dir, interner, partition);
                    assert_eq!(report.delta_files, None);
                    assert_eq!(report.interned_hits, 0);
                    assert_eq!(report.disk_reads, 6);
                    assert_eq!(
                        report.bootstrap.files_indexed,
                        (0..6).map(FileId::new).collect::<Vec<_>>()
                    );
                    assert!(report.sibling_base.validate_identities().is_ok());
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
    });
}

#[test]
fn multi_root_attach_avoids_preferred_id_collisions_with_existing_root() {
    let tmp = tempfile::tempdir().unwrap();
    let root_one = tmp.path().join("root-one");
    fs::create_dir_all(root_one.join("src")).unwrap();
    fs::write(root_one.join("src/First.java"), "class First {}\n").unwrap();
    fs::write(root_one.join("src/Second.java"), "class Second {}\n").unwrap();

    let (base_two, siblings_two) = setup_worktrees(tmp.path(), 2, &["root-two"]);
    let interner = ContentInterner::new();
    let partition_two =
        InternerPartition::new(TenantId::LOCAL, vlie_project::repo_group_id(&base_two));

    let mut db_base = VlieDatabase::new();
    let mut vfs_base = Vfs::new();
    let report_base = bootstrap_workspace_interned(
        &mut db_base,
        &mut vfs_base,
        &base_two,
        &interner,
        partition_two,
    );
    assert_eq!(
        report_base.bootstrap.files_indexed,
        vec![FileId::new(0), FileId::new(1)]
    );

    // Multi-root session: Root 1 already occupies FileId(0) and FileId(1).
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report_one = crate::bootstrap::bootstrap_workspace(&mut db, &mut vfs, &root_one);
    assert_eq!(report_one.files_indexed, vec![FileId::new(0), FileId::new(1)]);

    // Attaching Root 2 against `report_base.sibling_base` (which prefers 0 and 1)
    // must keep Root 1's IDs intact and assign disjoint IDs to Root 2.
    let report_two = attach_sibling_workspace(
        &mut db,
        &mut vfs,
        &report_base.sibling_base,
        &siblings_two[0],
        &interner,
        partition_two,
    );
    let ids_one: FxHashSet<FileId> = report_one.files_indexed.iter().copied().collect();
    let ids_two: FxHashSet<FileId> = report_two.bootstrap.files_indexed.iter().copied().collect();
    assert_eq!(ids_two.len(), 2);
    assert!(ids_one.is_disjoint(&ids_two));
    assert!(vfs.file_path(FileId::new(0)).ends_with("First.java"));
    assert!(vfs.file_path(FileId::new(1)).ends_with("Second.java"));
}

#[test]
fn refresh_sibling_base_compacts_extreme_sparse_survivors_without_mutating_live_vfs() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let survivor_path = root.join("Survivor.java");
    fs::write(&survivor_path, "class Survivor {}\n").unwrap();

    // Simulate a long-running live session where thousands of earlier files
    // were deleted, leaving a single surviving file at FileId(2000).
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let many_ids: Vec<FileId> = (0..2001).map(FileId::new).collect();
    let ns = SnapshotIdentityNamespace::validate(2001, many_ids).unwrap();
    vfs.reserve_snapshot_namespace(&ns);
    let live_id = vfs.intern_file_with_id(
        &survivor_path,
        vlie_vfs::FileLanguage::Java,
        Some(FileId::new(2000)),
    );
    assert_eq!(live_id, FileId::new(2000));
    vfs.load_file(live_id).unwrap();
    assert_eq!(
        SnapshotIdentityNamespace::validate(1, [live_id]),
        Err(SnapshotIdentityError::ExceedsFileCountBound {
            id: live_id,
            file_count: 1,
            limit_exclusive: SnapshotIdentityNamespace::max_id_exclusive(1),
        })
    );

    let interner = ContentInterner::new();
    let partition = InternerPartition::new(TenantId::LOCAL, vlie_project::repo_group_id(&root));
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

    // Live VFS keeps its session-stable ID, while the published snapshot
    // compacts to a valid identity namespace.
    assert_eq!(vfs.lookup(&survivor_path), Some(FileId::new(2000)));
    assert!(refreshed.validate_identities().is_ok());
    assert_eq!(refreshed.files[0].file_id, FileId::new(0));
}
