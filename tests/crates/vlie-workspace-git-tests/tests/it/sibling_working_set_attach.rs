// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::Command;

use vlie_salsa::VlieDatabase;

use std::path::Path;
use vlie_vfs::Vfs;
use vlie_workspace::interner::TenantId;
use vlie_workspace::interner::{ContentInterner, InternerPartition};
use vlie_workspace_git::{
    apply_prepared_attach, bootstrap_workspace_interned, prepare_sibling_attach,
};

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

/// REQ-9907: fast sibling attach runs `try_fast_rebase_attach` and
/// propagates the target root's restricted `WorkingSet` and per-file
/// `RootModules` into `BootstrapReport`.
#[test]
fn fast_sibling_attach_preserves_target_working_set_and_file_modules() {
    let tmp = tempfile::tempdir().unwrap();
    let base_dir = tmp.path().join("base");
    let sibling_dir = tmp.path().join("sibling");
    fs::create_dir_all(base_dir.join("core/src")).unwrap();
    fs::create_dir_all(base_dir.join("web/src")).unwrap();
    fs::create_dir_all(base_dir.join("scratch")).unwrap();
    fs::write(base_dir.join(".gitignore"), ".vlie/\n").unwrap();
    fs::write(base_dir.join("core/src/Core.java"), "class Core {}\n").unwrap();
    fs::write(base_dir.join("web/src/Web.java"), "class Web {}\n").unwrap();
    fs::write(base_dir.join("scratch/Extra.java"), "class Extra {}\n").unwrap();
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

    let write_model = |root: &Path, working_set: &[&str]| {
        let model: vlie_project_model::ProjectConfig = serde_json::from_value(serde_json::json!({
            "version": 4,
            "build_system": "gradle",
            "working_set": working_set,
            "modules": [
                {"id": ":core", "source_roots": [{"path": "core/src", "kind": "source", "language": "java"}]},
                {"id": ":web", "source_roots": [{"path": "web/src", "kind": "source", "language": "java"}]}
            ]
        }))
        .unwrap();
        vlie_sync_core::write_project_config(root, &model).unwrap();
    };
    write_model(&base_dir, &[":web"]);
    write_model(&sibling_dir, &[":web"]);
    fs::write(
        sibling_dir.join("core/src/Core.java"),
        "class Core { int updated = 1; }\n",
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
    assert_eq!(report_a.bootstrap.working_set.patterns(), &[":web"]);

    let mut db_b = VlieDatabase::new();
    let mut vfs_b = Vfs::new();
    let reader_b = vfs_b.disk_reader();
    let prepared = prepare_sibling_attach(
        &sibling_dir,
        &reader_b,
        report_a.sibling_base.as_deref(),
        &interner,
        partition,
        || {},
    );
    assert!(
        prepared.is_fast(),
        "expected fast sibling attach path to run"
    );
    let report_b = apply_prepared_attach(&mut db_b, &mut vfs_b, prepared, &interner);
    assert!(!report_b.bootstrap.working_set.is_unrestricted());
    assert_eq!(report_b.bootstrap.working_set.patterns(), &[":web"]);
    assert_eq!(
        report_b
            .bootstrap
            .working_set
            .matched_modules()
            .unwrap()
            .collect::<Vec<_>>(),
        vec![":web"]
    );
    assert!(report_b.bootstrap.working_set.includes_module(Some(":web")));
    assert!(
        !report_b
            .bootstrap
            .working_set
            .includes_module(Some(":core"))
    );
    assert!(!report_b.bootstrap.working_set.includes_module(None));

    let core_id = vfs_b
        .lookup(&sibling_dir.join("core/src/Core.java"))
        .unwrap();
    let web_id = vfs_b.lookup(&sibling_dir.join("web/src/Web.java")).unwrap();
    let extra_id = vfs_b
        .lookup(&sibling_dir.join("scratch/Extra.java"))
        .unwrap();
    assert_eq!(
        report_b.bootstrap.file_modules.module_of(core_id),
        Some(Some(":core"))
    );
    assert_eq!(
        report_b.bootstrap.file_modules.module_of(web_id),
        Some(Some(":web"))
    );
    assert_eq!(
        report_b.bootstrap.file_modules.module_of(extra_id),
        Some(None)
    );
}

#[test]
fn prepared_scan_uncached_read_files_skips_interned_item_trees() {
    let tmp = tempfile::tempdir().unwrap();
    let base_dir = tmp.path().join("base");
    let sibling_dir = tmp.path().join("sibling");
    fs::create_dir_all(base_dir.join("src")).unwrap();
    fs::write(base_dir.join("src/A.java"), "class A {}\n").unwrap();
    fs::write(base_dir.join("src/B.java"), "class B {}\n").unwrap();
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
    // An added file in the sibling forces `PreparedBody::Scan` with seeded
    // unchanged entries from `report_a.sibling_base`.
    fs::write(sibling_dir.join("src/C.java"), "class C {}\n").unwrap();

    let interner = ContentInterner::new();
    let partition = InternerPartition::new(
        TenantId::LOCAL,
        vlie_project_model::repo_group_id(&base_dir),
    );
    let mut db_a = VlieDatabase::new();
    let mut vfs_a = Vfs::new();
    let report_a =
        bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
    // Populate ItemTree in interner for A.java only.
    let a_id = vfs_a.lookup(&base_dir.join("src/A.java")).unwrap();
    let sf_a = db_a.lookup_file(a_id).unwrap();
    let _ = vlie_item_tree::queries::item_tree(&db_a, sf_a);

    let vfs_b = Vfs::new();
    let reader = vfs_b.disk_reader();
    let prepared = prepare_sibling_attach(
        &sibling_dir,
        &reader,
        Some(report_a.sibling_base.as_deref().unwrap()),
        &interner,
        partition,
        || {},
    );
    assert!(!prepared.is_fast());
    let uncached = prepared.uncached_read_files();
    assert_eq!(uncached.len(), 2, "{uncached:?}");
    assert!(
        !uncached.iter().any(|f| f.path.ends_with("A.java")),
        "cached ItemTree entry must be omitted: {uncached:?}"
    );
}
