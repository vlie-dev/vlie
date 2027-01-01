// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_core::{FileId, SnapshotIdentityNamespace};
use vlie_salsa::VlieDatabase;
use vlie_vfs::Vfs;

use vlie_workspace_git::attach::snapshot::SiblingFile;
use vlie_workspace_git::{
    SiblingBase, apply_prepared_attach, attach_sibling_workspace, bootstrap_workspace_interned,
};
use vlie_workspace_git::prepare_sibling_attach;
use vlie_workspace::interner::{ContentInterner, InternerPartition};
use vlie_workspace::interner::TenantId;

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

pub(crate) fn clone_base_with(
    base: &SiblingBase,
    mutate: impl FnOnce(&mut Vec<PathBuf>, &mut Vec<SiblingFile>),
) -> SiblingBase {
    let mut relative_paths = base.relative_paths().to_vec();
    let mut files: Vec<SiblingFile> = base
        .files()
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
    base.test_with_tables(relative_paths, files)
}

pub(crate) fn setup_worktrees(
    tmp: &Path,
    file_count: usize,
    siblings: &[&str],
) -> (PathBuf, Vec<PathBuf>) {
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
    let partition = InternerPartition::new(
        TenantId::LOCAL,
        vlie_project_model::repo_group_id(&base_dir),
    );

    let mut db_a = VlieDatabase::new();
    let mut vfs_a = Vfs::new();
    let report_a =
        bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
    let base_a = report_a.sibling_base.expect("valid base");

    let too_sparse = SnapshotIdentityNamespace::max_id_exclusive(4);
    let corrupted_cases: Vec<(&str, SiblingBase)> = vec![
        (
            "invalid FileId::INVALID",
            clone_base_with(&base_a, |_, files| {
                files[0].file_id = FileId::INVALID;
            }),
        ),
        (
            "reserved high-bit FileId",
            clone_base_with(&base_a, |_, files| {
                files[1].file_id = FileId::new(FileId::RESERVED_BIT | 3);
            }),
        ),
        (
            "out of supported snapshot range",
            clone_base_with(&base_a, |_, files| {
                files[2].file_id = FileId::new(SnapshotIdentityNamespace::MAX_FILE_ID + 1);
            }),
        ),
        (
            "overly sparse relative to file_count",
            clone_base_with(&base_a, |_, files| {
                files[3].file_id = FileId::new(too_sparse);
            }),
        ),
        (
            "duplicate preferred FileId",
            clone_base_with(&base_a, |_, files| {
                files[1].file_id = files[0].file_id;
            }),
        ),
        (
            "mismatched paths and files lengths",
            clone_base_with(&base_a, |paths, _| {
                paths.pop();
            }),
        ),
        (
            "duplicate relative path",
            clone_base_with(&base_a, |paths, _| {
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
        assert_eq!(report_b.delta_files, None, "case: {label}");
        assert_eq!(report_b.interned_hits, 0, "case: {label}");
        assert_eq!(report_b.disk_reads, 4, "case: {label}");
        assert_eq!(
            report_b.bootstrap.files_indexed,
            (0..4).map(FileId::new).collect::<Vec<_>>(),
            "case: {label}"
        );
        let rebuilt_base = report_b.sibling_base.expect("rebuilt valid snapshot");
        assert!(rebuilt_base.validate_identities().is_ok(), "case: {label}");

        let mut trees_b = FxHashMap::default();
        for &id in &report_b.bootstrap.files_indexed {
            let sf = db_b.lookup_file(id).unwrap();
            trees_b.insert(id, vlie_item_tree::queries::item_tree(&db_b, sf).clone());
        }

        let mut db_c = VlieDatabase::new();
        let mut vfs_c = Vfs::new();
        let reader_c = vfs_c.disk_reader();
        let prepared_c = prepare_sibling_attach(
            &siblings[1],
            &reader_c,
            Some(&rebuilt_base),
            &interner,
            partition,
            || {},
        );
        assert!(
            prepared_c.is_fast(),
            "case: {label}"
        );
        let report_c = apply_prepared_attach(&mut db_c, &mut vfs_c, prepared_c, &interner);
        assert_eq!(report_c.delta_files, Some(0), "case: {label}");
        assert_eq!(report_c.interned_hits, 4, "case: {label}");
        assert_eq!(report_c.disk_reads, 0, "case: {label}");
        for &id in &report_c.bootstrap.files_indexed {
            let sf_c = db_c.lookup_file(id).unwrap();
            let tree_c = vlie_item_tree::queries::item_tree(&db_c, sf_c).clone();
            assert!(Arc::ptr_eq(&trees_b[&id], &tree_c), "case: {label}");
        }
    }
}

#[test]
fn sparse_sibling_attach_preserves_kotlin_multi_compilation_views_and_salsa_placement() {
    let tmp = tempfile::tempdir().unwrap();
    let base_dir = tmp.path().join("base");
    let sibling_dir = tmp.path().join("sibling");
    fs::create_dir_all(base_dir.join("src/commonMain/kotlin/p")).unwrap();
    fs::create_dir_all(base_dir.join("src/jvmMain/kotlin/p")).unwrap();
    fs::write(base_dir.join(".gitignore"), ".vlie/\n").unwrap();
    fs::write(
        base_dir.join("src/commonMain/kotlin/p/Shared.kt"),
        "package p\nclass Shared { fun value(): Int = 1 }\n",
    )
    .unwrap();
    fs::write(
        base_dir.join("src/jvmMain/kotlin/p/JvmOnly.kt"),
        "package p\nclass JvmOnly { fun use(s: Shared): Int = s.value() }\n",
    )
    .unwrap();
    git(&base_dir, &["init", "-q"]);
    git(&base_dir, &["add", "-A"]);
    git(&base_dir, &["commit", "-qm", "init"]);
    git(
        &base_dir,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            sibling_dir.to_str().unwrap(),
        ],
    );

    let write_kmp_model = |root: &Path| {
        let model: vlie_project_model::ProjectConfig = serde_json::from_value(serde_json::json!({
            "version": 4,
            "build_system": "gradle",
            "modules": [{
                "id": ":kmp",
                "source_roots": [
                    { "path": "src/commonMain/kotlin", "kind": "source", "language": "kotlin" },
                    { "path": "src/jvmMain/kotlin", "kind": "source", "language": "kotlin" }
                ],
                "compilations": [
                    { "name": "commonMain", "target_platform": "common", "source_roots": ["src/commonMain/kotlin"], "scopes": [] },
                    { "name": "jvmMain", "target_platform": "jvm", "kmp_depends_on": ["commonMain"], "source_roots": ["src/jvmMain/kotlin"], "scopes": [] }
                ]
            }]
        }))
        .unwrap();
        vlie_sync_core::write_project_config(root, &model).unwrap();
    };
    write_kmp_model(&base_dir);
    write_kmp_model(&sibling_dir);

    let interner = ContentInterner::new();
    let partition = InternerPartition::new(
        TenantId::LOCAL,
        vlie_project_model::repo_group_id(&base_dir),
    );

    let mut db_a = VlieDatabase::new();
    let mut vfs_a = Vfs::new();
    let report_a =
        bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
    let base_a = report_a.sibling_base.expect("valid kmp base");
    assert_eq!(base_a.file_count(), 2);

    // Give the two primary files valid sparse IDs (simulating prior views
    // and temporary-clone churn).
    let sparse_ids = [FileId::new(15), FileId::new(240)];
    let sparse_base = clone_base_with(&base_a, |_, files| {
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
        &sibling_dir,
        &interner,
        partition,
    );
    assert_eq!(report_b.delta_files, Some(0));
    assert_eq!(report_b.interned_hits, 2);
    assert_eq!(report_b.disk_reads, 0);

    let shared_primary = vfs_b
        .lookup(&sibling_dir.join("src/commonMain/kotlin/p/Shared.kt"))
        .unwrap();
    let jvm_primary = vfs_b
        .lookup(&sibling_dir.join("src/jvmMain/kotlin/p/JvmOnly.kt"))
        .unwrap();
    assert_eq!(shared_primary, FileId::new(15));
    assert_eq!(jvm_primary, FileId::new(240));

    // The shared Kotlin file must have a secondary compilation view in
    // `jvmMain` allocated strictly past the reserved sparse namespace.
    let shared_ids = vfs_b.ids_of(shared_primary);
    assert_eq!(
        shared_ids.len(),
        2,
        "expected primary + refining jvmMain view"
    );
    let shared_view = shared_ids[1];
    assert!(shared_view.index() > 240);
    assert_eq!(vfs_b.file_of(shared_view), shared_primary);
    assert_eq!(
        vfs_b.file_path(shared_view),
        vfs_b.file_path(shared_primary)
    );

    let compilations = db_b.file_compilations().expect("compilations");
    let by_file = compilations.by_file(&db_b);
    assert_eq!(by_file[&shared_primary].name.as_str(), "commonMain");
    assert_eq!(by_file[&shared_view].name.as_str(), "jvmMain");
    assert_eq!(by_file[&jvm_primary].name.as_str(), "jvmMain");

    // Primary and view Salsa inputs both exist and share the base's
    // interned `Arc<str>` text and `SharedContent`.
    let base_shared = db_a
        .lookup_file(
            vfs_a
                .lookup(&base_dir.join("src/commonMain/kotlin/p/Shared.kt"))
                .unwrap(),
        )
        .unwrap();
    let sf_primary = db_b.lookup_file(shared_primary).unwrap();
    let sf_view = db_b.lookup_file(shared_view).unwrap();
    assert!(Arc::ptr_eq(
        base_shared.content(&db_a),
        sf_primary.content(&db_b)
    ));
    assert!(Arc::ptr_eq(
        base_shared.content(&db_a),
        sf_view.content(&db_b)
    ));
    assert!(sf_primary.shared(&db_b).is_some());
    assert!(sf_view.shared(&db_b).is_some());
    assert_eq!(
        vlie_item_tree::queries::item_tree(&db_b, sf_primary).file,
        shared_primary
    );
    assert_eq!(
        vlie_item_tree::queries::item_tree(&db_b, sf_view).file,
        shared_view
    );
}

#[test]
fn concurrent_sibling_attach_handles_valid_sparse_fast_and_corrupted_snapshots() {
    let tmp = tempfile::tempdir().unwrap();
    let (base_dir, siblings) =
        setup_worktrees(tmp.path(), 6, &["sib-1", "sib-2", "sib-3", "sib-4"]);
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

    let sparse_ids = [
        FileId::new(1),
        FileId::new(9),
        FileId::new(25),
        FileId::new(80),
        FileId::new(200),
        FileId::new(512),
    ];
    let valid_sparse = Arc::new(clone_base_with(&base_a, |_, files| {
        for (file, id) in files.iter_mut().zip(sparse_ids) {
            file.file_id = id;
        }
    }));

    // 1. Four concurrent attaches against a valid sparse snapshot on the
    //    fast rebase path (`PreparedBody::Fast`).
    std::thread::scope(|scope| {
        let handles: Vec<_> = siblings
            .iter()
            .map(|dir| {
                let base = Arc::clone(&valid_sparse);
                let interner = &interner;
                scope.spawn(move || {
                    let mut db = VlieDatabase::new();
                    let mut vfs = Vfs::new();
                    let reader = vfs.disk_reader();
                    let prepared = prepare_sibling_attach(
                        dir,
                        &reader,
                        Some(&base),
                        interner,
                        partition,
                        || {},
                    );
                    assert!(prepared.is_fast());
                    let report = apply_prepared_attach(&mut db, &mut vfs, prepared, interner);
                    assert_eq!(report.delta_files, Some(0));
                    assert_eq!(report.interned_hits, 6);
                    assert_eq!(report.disk_reads, 0);
                    assert_eq!(report.bootstrap.files_indexed, sparse_ids);
                    assert!(report.sibling_base.is_some());
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
    });

    // 2. Four concurrent attaches against a corrupted snapshot recover cleanly.
    let corrupted = Arc::new(clone_base_with(&base_a, |_, files| {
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
                    let report = attach_sibling_workspace(
                        &mut db, &mut vfs, &base, dir, interner, partition,
                    );
                    assert_eq!(report.delta_files, None);
                    assert_eq!(report.interned_hits, 0);
                    assert_eq!(report.disk_reads, 6);
                    assert_eq!(
                        report.bootstrap.files_indexed,
                        (0..6).map(FileId::new).collect::<Vec<_>>()
                    );
                    assert!(report.sibling_base.is_some());
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
    });
}
