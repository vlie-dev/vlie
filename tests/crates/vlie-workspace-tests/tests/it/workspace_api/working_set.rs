// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use vlie_salsa::VlieDatabase;
use vlie_vfs::Vfs;

use vlie_workspace::{apply_workspace_scan, bootstrap_workspace, scan_workspace};

fn write_java(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn model_with(modules: &[(&str, &str)], working_set: &[&str]) -> vlie_project_model::ProjectConfig {
    let entries: Vec<_> = modules
        .iter()
        .map(|(id, src)| {
            serde_json::json!({
                "id": id,
                "source_roots": [{"path": src, "kind": "source", "language": "java"}]
            })
        })
        .collect();
    serde_json::from_value(serde_json::json!({
        "version": 4,
        "build_system": "gradle",
        "working_set": working_set,
        "modules": entries,
    }))
    .unwrap()
}

/// REQ-9907: without a project model or with an empty `working_set`, the
/// captured selection is unrestricted and includes both named modules and
/// unclaimed catch-all sources.
#[test]
fn working_set_is_unrestricted_without_model_or_with_empty_patterns() {
    let tmp = tempfile::TempDir::new().unwrap();
    write_java(tmp.path(), "core/src/A.java", "class A {}");
    write_java(tmp.path(), "scratch/Extra.java", "class Extra {}");

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    assert!(report.working_set.is_unrestricted());
    assert!(report.working_set.patterns().is_empty());
    assert!(report.working_set.matched_modules().is_none());
    assert!(report.working_set.includes_module(Some(":core")));
    assert!(report.working_set.includes_module(None));

    let config = model_with(&[(":core", "core/src")], &[]);
    vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let scan = scan_workspace(tmp.path(), &vfs.disk_reader());
    assert!(scan.working_set().is_unrestricted());
    let report = apply_workspace_scan(&mut db, &mut vfs, scan);
    assert!(report.working_set.is_unrestricted());
    assert!(report.working_set.patterns().is_empty());
    assert!(report.working_set.matched_modules().is_none());

    let assignments = db.module_assignments().unwrap();
    let extra = vfs.lookup(&tmp.path().join("scratch/Extra.java")).unwrap();
    assert_eq!(assignments.module_of(&db, extra), None);
    assert_eq!(report.file_modules.module_of(extra), Some(None));
    assert!(report.working_set.includes_module(None));
}

/// REQ-9907: a nonempty `working_set` captures its patterns and matched
/// module IDs through `WorkspaceScan` and `BootstrapReport`, including
/// matched modules while excluding unmatched modules and unclaimed
/// catch-all sources.
#[test]
fn working_set_captures_matching_patterns_and_excludes_unclaimed_sources() {
    let tmp = tempfile::TempDir::new().unwrap();
    write_java(tmp.path(), "core-api/src/Api.java", "class Api {}");
    write_java(tmp.path(), "core-impl/src/Impl.java", "class Impl {}");
    write_java(tmp.path(), "web/src/Web.java", "class Web {}");
    write_java(tmp.path(), "scratch/Extra.java", "class Extra {}");

    let config = model_with(
        &[
            (":core:api", "core-api/src"),
            (":core:impl", "core-impl/src"),
            (":web", "web/src"),
        ],
        &[":core:*"],
    );
    vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let scan = scan_workspace(tmp.path(), &vfs.disk_reader());
    assert!(!scan.working_set().is_unrestricted());
    assert_eq!(scan.working_set().patterns(), &[":core:*".to_owned()]);
    let report = apply_workspace_scan(&mut db, &mut vfs, scan);

    assert!(!report.working_set.is_unrestricted());
    assert_eq!(report.working_set.patterns(), &[":core:*".to_owned()]);
    let mut matched: Vec<&str> = report.working_set.matched_modules().unwrap().collect();
    matched.sort_unstable();
    assert_eq!(matched, vec![":core:api", ":core:impl"]);

    let assignments = db.module_assignments().unwrap();
    let api = vfs
        .lookup(&tmp.path().join("core-api/src/Api.java"))
        .unwrap();
    let impl_file = vfs
        .lookup(&tmp.path().join("core-impl/src/Impl.java"))
        .unwrap();
    let web = vfs.lookup(&tmp.path().join("web/src/Web.java")).unwrap();
    let extra = vfs.lookup(&tmp.path().join("scratch/Extra.java")).unwrap();

    assert_eq!(report.file_modules.module_of(api), Some(Some(":core:api")));
    assert_eq!(
        report.file_modules.module_of(impl_file),
        Some(Some(":core:impl"))
    );
    assert_eq!(report.file_modules.module_of(web), Some(Some(":web")));
    assert_eq!(report.file_modules.module_of(extra), Some(None));

    assert!(
        report
            .working_set
            .includes_module(assignments.module_of(&db, api).as_deref())
    );
    assert!(
        report
            .working_set
            .includes_module(assignments.module_of(&db, impl_file).as_deref())
    );
    assert!(
        !report
            .working_set
            .includes_module(assignments.module_of(&db, web).as_deref())
    );
    assert_eq!(assignments.module_of(&db, extra), None);
    assert!(
        !report
            .working_set
            .includes_module(assignments.module_of(&db, extra).as_deref())
    );
}

/// REQ-9907: a nonempty `working_set` whose patterns match no module stays
/// distinct from unrestricted and excludes every module and catch-all file.
#[test]
fn working_set_distinguishes_nonempty_unmatched_patterns_from_unrestricted() {
    let tmp = tempfile::TempDir::new().unwrap();
    write_java(tmp.path(), "core/src/Core.java", "class Core {}");
    write_java(tmp.path(), "scratch/Extra.java", "class Extra {}");

    let config = model_with(&[(":core", "core/src")], &[":missing:*"]);
    vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    assert!(!report.working_set.is_unrestricted());
    assert_eq!(report.working_set.patterns(), &[":missing:*".to_owned()]);
    assert_eq!(
        report
            .working_set
            .matched_modules()
            .unwrap()
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    let assignments = db.module_assignments().unwrap();
    let core = vfs.lookup(&tmp.path().join("core/src/Core.java")).unwrap();
    let extra = vfs.lookup(&tmp.path().join("scratch/Extra.java")).unwrap();
    assert!(
        !report
            .working_set
            .includes_module(assignments.module_of(&db, core).as_deref())
    );
    assert!(
        !report
            .working_set
            .includes_module(assignments.module_of(&db, extra).as_deref())
    );
}

/// Root-local ownership distinguishes unknown and catch-all file IDs even
/// when neither has a named module.
#[test]
fn root_modules_distinguishes_unowned_and_unclaimed_files() {
    let named = vlie_salsa::FileId::new(1);
    let unclaimed = vlie_salsa::FileId::new(2);
    let absent = vlie_salsa::FileId::new(3);
    let root = vlie_workspace::RootModules::from_map(
        [(named, Some(":core".into())), (unclaimed, None)]
            .into_iter()
            .collect(),
    );
    assert_eq!(root.module_of(named), Some(Some(":core")));
    assert_eq!(root.module_of(unclaimed), Some(None));
    assert_eq!(root.module_of(absent), None);
    assert_eq!(
        vlie_workspace::RootModules::default().module_of(named),
        None
    );
}
