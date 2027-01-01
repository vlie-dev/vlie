// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration tests for snapshot identity namespace safety across multi-root
//! attachment and end-to-end disk change propagation after attach and recovery.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use rustc_hash::FxHashSet;
use vlie_core::FileId;
use vlie_salsa::VlieDatabase;
use vlie_vfs::{ChangeKind, FileDurability, RawFileEvent, Vfs};
use vlie_workspace::{
    ContentInterner, InternerPartition, TenantId, apply_disk_changes, bootstrap_workspace,
};
use vlie_workspace_git::{attach_sibling_workspace, bootstrap_workspace_interned};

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
        .expect("spawn git");
    assert!(status.success(), "git {args:?} failed: {status}");
}

fn setup_worktrees(tmp: &Path, file_count: usize, siblings: &[&str]) -> (PathBuf, Vec<PathBuf>) {
    let base_dir = tmp.join("base");
    fs::create_dir_all(base_dir.join("src/main/java/p")).expect("create source directory");
    for i in 0..file_count {
        fs::write(
            base_dir.join(format!("src/main/java/p/C{i}.java")),
            format!("package p;\npublic class C{i} {{ int v = {i}; }}\n"),
        )
        .expect("write java fixture");
    }
    git(&base_dir, &["init", "-q"]);
    git(&base_dir, &["add", "-A"]);
    git(&base_dir, &["commit", "-qm", "init"]);

    let mut sibling_dirs = Vec::with_capacity(siblings.len());
    for name in siblings {
        let dir = tmp.join(name);
        git(
            &base_dir,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                dir.to_str().expect("utf-8 worktree path"),
            ],
        );
        sibling_dirs.push(dir);
    }
    (base_dir, sibling_dirs)
}

/// REQ-8253: attaching a second workspace root into a shared VFS never lets
/// preferred snapshot IDs collide with an earlier root's live IDs.
#[test]
fn multi_root_attach_avoids_preferred_id_collisions_with_existing_root() {
    let tmp = tempfile::tempdir().unwrap();
    let root_one = tmp.path().join("root-one");
    fs::create_dir_all(root_one.join("src")).unwrap();
    fs::write(root_one.join("src/First.java"), "class First {}\n").unwrap();
    fs::write(root_one.join("src/Second.java"), "class Second {}\n").unwrap();

    let (base_two, siblings_two) = setup_worktrees(tmp.path(), 2, &["root-two"]);
    let interner = ContentInterner::new();
    let partition_two = InternerPartition::new(
        TenantId::LOCAL,
        vlie_project_model::repo_group_id(&base_two),
    );

    let mut db_base = VlieDatabase::new();
    let mut vfs_base = Vfs::new();
    let report_base = bootstrap_workspace_interned(
        &mut db_base,
        &mut vfs_base,
        &base_two,
        &interner,
        partition_two,
    );
    let base_two_snapshot = report_base.sibling_base.expect("valid base");
    assert_eq!(
        report_base.bootstrap.files_indexed,
        vec![FileId::new(0), FileId::new(1)]
    );

    // Multi-root session: Root 1 already occupies FileId(0) and FileId(1).
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report_one = bootstrap_workspace(&mut db, &mut vfs, &root_one);
    assert_eq!(
        report_one.files_indexed,
        vec![FileId::new(0), FileId::new(1)]
    );

    // Attaching Root 2 against `base_two_snapshot` (which prefers 0 and 1)
    // keeps Root 1 intact and assigns disjoint IDs to Root 2.
    let report_two = attach_sibling_workspace(
        &mut db,
        &mut vfs,
        &base_two_snapshot,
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

/// REQ-8259: after attaching a sibling worktree (including shared-source
/// multi-compilation views), disk modifications validated by the VFS propagate
/// end to end to every corresponding Salsa `SourceFile` input.
#[test]
fn disk_edits_propagate_to_salsa_after_sibling_attach_with_views() {
    let tmp = tempfile::tempdir().unwrap();
    let base_dir = tmp.path().join("base");
    let sibling_dir = tmp.path().join("sibling");
    fs::create_dir_all(base_dir.join("src/commonMain/kotlin/p")).unwrap();
    fs::create_dir_all(base_dir.join("src/jvmMain/kotlin/p")).unwrap();
    fs::write(base_dir.join(".gitignore"), ".vlie/\n").unwrap();
    fs::write(
        base_dir.join("src/commonMain/kotlin/p/Shared.kt"),
        "package p\nclass Shared { fun v(): Int = 1 }\n",
    )
    .unwrap();
    fs::write(
        base_dir.join("src/jvmMain/kotlin/p/JvmOnly.kt"),
        "package p\nclass JvmOnly\n",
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

    let mut db_b = VlieDatabase::new();
    let mut vfs_b = Vfs::new();
    let report_b = attach_sibling_workspace(
        &mut db_b,
        &mut vfs_b,
        &base_a,
        &sibling_dir,
        &interner,
        partition,
    );
    assert_eq!(report_b.interned_hits, 2);

    let shared_path = sibling_dir.join("src/commonMain/kotlin/p/Shared.kt");
    let primary = vfs_b.lookup(&shared_path).unwrap();
    let ids = vfs_b.ids_of(primary);
    assert_eq!(
        ids.len(),
        2,
        "expected primary and jvmMain compilation view"
    );

    // Modify the shared file on disk and propagate through VFS validation into
    // Salsa; both primary and view must receive the updated content while base
    // worktree A stays isolated.
    let updated = "package p\nclass Shared { fun v(): Int = 42 }\n";
    fs::write(&shared_path, updated).unwrap();
    let validation = vfs_b.validate_disk_events(
        &[RawFileEvent {
            path: shared_path,
            kind: ChangeKind::Modified,
        }],
        |_| FileDurability::Medium,
    );
    assert_eq!(validation.changes.len(), 1);
    let summary = apply_disk_changes(&mut db_b, &vfs_b, validation.changes);
    assert_eq!(summary.modified, ids);
    for &id in &ids {
        let sf = db_b.lookup_file(id).unwrap();
        assert_eq!(sf.content(&db_b).as_ref(), updated);
    }
    let base_primary = vfs_a
        .lookup(&base_dir.join("src/commonMain/kotlin/p/Shared.kt"))
        .unwrap();
    assert!(
        db_a.lookup_file(base_primary)
            .unwrap()
            .content(&db_a)
            .contains("= 1")
    );
}
