// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_salsa::VlieDatabase;
use vlie_vfs::Vfs;
use vlie_workspace::interner::{ContentInterner, InternerPartition, TenantId};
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
        .unwrap();
    assert!(status.success(), "git {args:?} failed: {status}");
}

#[test]
fn sibling_attach_shares_unchanged_texts_item_trees_and_reads_only_delta() {
    let tmp = tempfile::tempdir().unwrap();
    let base_dir = tmp.path().join("base");
    let sibling_dir = tmp.path().join("sibling");
    fs::create_dir_all(base_dir.join("src/main/java/p")).unwrap();
    for i in 0..20 {
        fs::write(
            base_dir.join(format!("src/main/java/p/C{i}.java")),
            format!("package p;\npublic class C{i} {{ int x = {i}; }}\n"),
        )
        .unwrap();
    }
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
    fs::write(
        sibling_dir.join("src/main/java/p/C3.java"),
        "package p;\npublic class C3 { int y = 99; }\n",
    )
    .unwrap();

    let interner = ContentInterner::new();
    let group = vlie_project_model::repo_group_id(&base_dir);
    assert_eq!(group, vlie_project_model::repo_group_id(&sibling_dir));
    let partition = InternerPartition::new(TenantId::LOCAL, group);

    let mut db_a = VlieDatabase::new();
    let mut vfs_a = Vfs::new();
    let report_a =
        bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
    assert_eq!(report_a.delta_files, None);
    assert_eq!(report_a.disk_reads, 20);
    // Populate ItemTrees in worktree A.
    let mut trees_a = FxHashMap::default();
    for &id in &report_a.bootstrap.files_indexed {
        let sf = db_a.lookup_file(id).unwrap();
        let tree = vlie_item_tree::queries::item_tree(&db_a, sf).clone();
        trees_a.insert(id, tree);
    }

    let mut db_b = VlieDatabase::new();
    let mut vfs_b = Vfs::new();
    let report_b = attach_sibling_workspace(
        &mut db_b,
        &mut vfs_b,
        report_a.sibling_base.as_deref().unwrap(),
        &sibling_dir,
        &interner,
        partition,
    );
    assert_eq!(report_b.delta_files, Some(1));
    assert_eq!(report_b.interned_hits, 19);
    assert_eq!(report_b.disk_reads, 1);

    let stats = interner.partition_stats(partition);
    assert_eq!(stats.live_entries, 21);
    assert_eq!(stats.shared_entries, 19);

    // Verify exact Arc<str> and Arc<ItemTree> pointer sharing for unchanged files,
    // and isolation for the modified file.
    let mut shared_text_count = 0;
    let mut shared_tree_count = 0;
    for &id in &report_b.bootstrap.files_indexed {
        let sf_b = db_b.lookup_file(id).unwrap();
        let sf_a = db_a.lookup_file(id).unwrap();
        let tree_b = vlie_item_tree::queries::item_tree(&db_b, sf_b).clone();
        if sf_b.path(&db_b).ends_with("C3.java") {
            assert!(!Arc::ptr_eq(sf_a.content(&db_a), sf_b.content(&db_b)));
            assert!(!Arc::ptr_eq(&trees_a[&id], &tree_b));
            assert!(sf_b.content(&db_b).contains("int y = 99"));
            assert!(sf_a.content(&db_a).contains("int x = 3"));
        } else {
            assert!(Arc::ptr_eq(sf_a.content(&db_a), sf_b.content(&db_b)));
            assert!(Arc::ptr_eq(&trees_a[&id], &tree_b));
            shared_text_count += 1;
            shared_tree_count += 1;
        }
    }
    assert_eq!(shared_text_count, 19);
    assert_eq!(shared_tree_count, 19);

    // Drop worktree B completely and verify unique entry is reclaimed.
    drop(report_b);
    drop(db_b);
    drop(vfs_b);
    assert_eq!(interner.prune(partition), 1);
    let after = interner.partition_stats(partition);
    assert_eq!(after.live_entries, 20);
    assert_eq!(after.shared_entries, 0);
}

#[test]
fn sibling_attach_discovers_target_only_generated_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let base_dir = tmp.path().join("base");
    let sibling_dir = tmp.path().join("sibling");
    fs::create_dir_all(base_dir.join("src/main/java/p")).unwrap();
    fs::write(base_dir.join(".gitignore"), "target/\n").unwrap();
    fs::write(
        base_dir.join("src/main/java/p/Main.java"),
        "package p; class Main {}\n",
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
    fs::create_dir_all(sibling_dir.join("target/generated-sources/p")).unwrap();
    fs::write(
        sibling_dir.join("target/generated-sources/p/Gen.java"),
        "package p; class Gen {}\n",
    )
    .unwrap();

    let interner = ContentInterner::new();
    let partition = InternerPartition::new(
        TenantId::LOCAL,
        vlie_project_model::repo_group_id(&base_dir),
    );

    let mut db_a = VlieDatabase::new();
    let mut vfs_a = Vfs::new();
    let report_a =
        bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
    assert_eq!(report_a.bootstrap.files_indexed.len(), 1);

    let mut db_b = VlieDatabase::new();
    let mut vfs_b = Vfs::new();
    let report_b = attach_sibling_workspace(
        &mut db_b,
        &mut vfs_b,
        report_a.sibling_base.as_deref().unwrap(),
        &sibling_dir,
        &interner,
        partition,
    );
    assert_eq!(report_b.bootstrap.files_indexed.len(), 2);
    assert_eq!(report_b.interned_hits, 1);
    assert_eq!(report_b.disk_reads, 1);
}

#[test]
fn sibling_attach_handles_added_and_deleted_files_without_rereading_unchanged() {
    let tmp = tempfile::tempdir().unwrap();
    let base_dir = tmp.path().join("base");
    let sibling_dir = tmp.path().join("sibling");
    fs::create_dir_all(base_dir.join("src/main/java/p")).unwrap();
    for i in 0..10 {
        fs::write(
            base_dir.join(format!("src/main/java/p/C{i}.java")),
            format!("package p;\npublic class C{i} {{}}\n"),
        )
        .unwrap();
    }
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
    fs::remove_file(sibling_dir.join("src/main/java/p/C2.java")).unwrap();
    fs::write(
        sibling_dir.join("src/main/java/p/Added.java"),
        "package p;\npublic class Added {}\n",
    )
    .unwrap();

    let interner = ContentInterner::new();
    let partition = InternerPartition::new(
        TenantId::LOCAL,
        vlie_project_model::repo_group_id(&base_dir),
    );

    let mut db_a = VlieDatabase::new();
    let mut vfs_a = Vfs::new();
    let report_a =
        bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
    let mut trees_a = FxHashMap::default();
    for &id in &report_a.bootstrap.files_indexed {
        let sf = db_a.lookup_file(id).unwrap();
        trees_a.insert(id, vlie_item_tree::queries::item_tree(&db_a, sf).clone());
    }

    let mut db_b = VlieDatabase::new();
    let mut vfs_b = Vfs::new();
    let report_b = attach_sibling_workspace(
        &mut db_b,
        &mut vfs_b,
        report_a.sibling_base.as_deref().unwrap(),
        &sibling_dir,
        &interner,
        partition,
    );
    assert_eq!(report_b.delta_files, Some(2));
    assert_eq!(report_b.interned_hits, 9);
    assert_eq!(report_b.disk_reads, 1);
    assert_eq!(report_b.bootstrap.files_indexed.len(), 10);

    let mut shared_trees = 0;
    for &id in &report_b.bootstrap.files_indexed {
        let sf_b = db_b.lookup_file(id).unwrap();
        if sf_b.path(&db_b).ends_with("Added.java") {
            continue;
        }
        let tree_b = vlie_item_tree::queries::item_tree(&db_b, sf_b).clone();
        assert!(
            Arc::ptr_eq(&trees_a[&id], &tree_b),
            "unchanged file preserved FileId and Arc<ItemTree>"
        );
        shared_trees += 1;
    }
    assert_eq!(shared_trees, 9);
}

#[test]
fn sibling_attach_indexes_file_committed_in_base_after_base_loaded() {
    let tmp = tempfile::tempdir().unwrap();
    let base_dir = tmp.path().join("base");
    let sibling_dir = tmp.path().join("sibling");
    fs::create_dir_all(base_dir.join("src")).unwrap();
    for i in 0..6 {
        fs::write(
            base_dir.join(format!("src/C{i}.java")),
            format!("public class C{i} {{}}\n"),
        )
        .unwrap();
    }
    git(&base_dir, &["init", "-q"]);
    git(&base_dir, &["add", "-A"]);
    git(&base_dir, &["commit", "-qm", "init"]);

    let interner = ContentInterner::new();
    let partition = InternerPartition::new(
        TenantId::LOCAL,
        vlie_project_model::repo_group_id(&base_dir),
    );
    let mut db_a = VlieDatabase::new();
    let mut vfs_a = Vfs::new();
    let report_a =
        bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
    assert_eq!(report_a.bootstrap.files_indexed.len(), 6);

    // Commit a 7th file in base AFTER base's session loaded, then create a
    // linked worktree. Both base and sibling now contain C6.java identically
    // so `worktree_delta` reports it as unchanged, yet base's snapshot lacks it.
    fs::write(base_dir.join("src/C6.java"), "public class C6 {}\n").unwrap();
    git(&base_dir, &["add", "-A"]);
    git(&base_dir, &["commit", "-qm", "add C6"]);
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

    let mut db_b = VlieDatabase::new();
    let mut vfs_b = Vfs::new();
    let report_b = attach_sibling_workspace(
        &mut db_b,
        &mut vfs_b,
        report_a.sibling_base.as_deref().unwrap(),
        &sibling_dir,
        &interner,
        partition,
    );
    assert_eq!(report_b.bootstrap.files_indexed.len(), 7);
    assert_eq!(report_b.interned_hits, 6);
    assert_eq!(report_b.disk_reads, 1);
    assert!(vfs_b.lookup(&sibling_dir.join("src/C6.java")).is_some());
}

#[test]
fn sibling_attach_indexes_gitignored_source_present_only_in_sibling() {
    let tmp = tempfile::tempdir().unwrap();
    let base_dir = tmp.path().join("base");
    let sibling_dir = tmp.path().join("sibling");
    fs::create_dir_all(base_dir.join("src")).unwrap();
    fs::write(base_dir.join(".gitignore"), "src/Local.java\n").unwrap();
    for i in 0..6 {
        fs::write(
            base_dir.join(format!("src/C{i}.java")),
            format!("public class C{i} {{}}\n"),
        )
        .unwrap();
    }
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
    // Create an ignored source file only in the sibling worktree.
    fs::write(
        sibling_dir.join("src/Local.java"),
        "public class Local { int bad() { return \"nope\"; } }\n",
    )
    .unwrap();

    let interner = ContentInterner::new();
    let partition = InternerPartition::new(
        TenantId::LOCAL,
        vlie_project_model::repo_group_id(&base_dir),
    );
    let mut db_a = VlieDatabase::new();
    let mut vfs_a = Vfs::new();
    let report_a =
        bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
    assert_eq!(report_a.bootstrap.files_indexed.len(), 6);

    let mut db_b = VlieDatabase::new();
    let mut vfs_b = Vfs::new();
    let report_b = attach_sibling_workspace(
        &mut db_b,
        &mut vfs_b,
        report_a.sibling_base.as_deref().unwrap(),
        &sibling_dir,
        &interner,
        partition,
    );
    assert_eq!(report_b.bootstrap.files_indexed.len(), 7);
    assert_eq!(report_b.interned_hits, 6);
    assert_eq!(report_b.disk_reads, 1);
    assert!(vfs_b.lookup(&sibling_dir.join("src/Local.java")).is_some());
}

#[test]
fn sibling_attach_falls_back_when_two_modified_files_share_new_content() {
    let tmp = tempfile::tempdir().unwrap();
    let base_dir = tmp.path().join("base");
    let sibling_dir = tmp.path().join("sibling");
    fs::create_dir_all(base_dir.join("src/main/java/p")).unwrap();
    fs::write(
        base_dir.join("src/main/java/p/A.java"),
        "package p; class A {}\n",
    )
    .unwrap();
    fs::write(
        base_dir.join("src/main/java/p/B.java"),
        "package p; class B {}\n",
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

    let interner = ContentInterner::new();
    let partition = InternerPartition::new(
        TenantId::LOCAL,
        vlie_project_model::repo_group_id(&base_dir),
    );
    let mut db_a = VlieDatabase::new();
    let mut vfs_a = Vfs::new();
    let report_a =
        bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);

    // Both modified files in the sibling take the exact same new content.
    let shared = "package p; class Duplicate {}\n";
    fs::write(sibling_dir.join("src/main/java/p/A.java"), shared).unwrap();
    fs::write(sibling_dir.join("src/main/java/p/B.java"), shared).unwrap();

    let mut db_b = VlieDatabase::new();
    let mut vfs_b = Vfs::new();
    let report_b = attach_sibling_workspace(
        &mut db_b,
        &mut vfs_b,
        report_a.sibling_base.as_deref().unwrap(),
        &sibling_dir,
        &interner,
        partition,
    );

    // Compare against a fresh cold bootstrap of the sibling worktree.
    let mut db_cold = VlieDatabase::new();
    let mut vfs_cold = Vfs::new();
    let report_cold =
        vlie_workspace::bootstrap_workspace(&mut db_cold, &mut vfs_cold, &sibling_dir);
    assert_eq!(
        report_b.bootstrap.files_indexed.len(),
        report_cold.files_indexed.len()
    );
}
