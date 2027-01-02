// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a load reads the synced project model: from `.vlie/project.json`
//! alone, forward-compatibly, and falling back to convention detection when
//! the model doesn't load.

use vlie_salsa::VlieDatabase;

use std::path::Path;
use vlie_vfs::Vfs;
use vlie_workspace::{
    bootstrap::{ModuleRoots, apply_classpath, resolve_modules, scan_classpath},
    bootstrap_workspace,
};

/// Every root path the load gives its modules, relative to `root`.
fn root_paths(modules: &[ModuleRoots], root: &Path) -> Vec<String> {
    modules
        .iter()
        .flat_map(|m| &m.roots)
        .filter_map(|r| r.path.strip_prefix(root).ok())
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

/// A project at a new temporary root with a Maven layout whose `mvnw`
/// leaves `ran` behind if anything runs it.
fn project() -> tempfile::TempDir {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
    std::fs::create_dir_all(root.join("src/main/java")).unwrap();
    std::fs::write(root.join("src/main/java/A.java"), "class A {}").unwrap();
    vlie_test_support::write_executable(
        root.join("mvnw"),
        "#!/bin/sh\ntouch \"$(dirname \"$0\")/ran\"\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    tmp
}

/// REQ-1127: a model that doesn't parse, as a killed write or a hand edit
/// leaves it, gives the load no synced modules, and convention detection
/// supplies the roots instead.
#[test]
fn a_malformed_model_falls_back_to_convention_detection() {
    let tmp = project();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version": 2, "modules": [{"id": ":app", "sou"#,
    )
    .unwrap();
    let resolved = resolve_modules(&root);
    assert_eq!(resolved.synced_root_count, 0);
    assert!(
        root_paths(&resolved.modules, &root).contains(&"src/main/java".to_string()),
        "{:?}",
        root_paths(&resolved.modules, &root)
    );
    assert!(
        apply_classpath(
            &mut VlieDatabase::new(),
            scan_classpath(std::slice::from_ref(&root))
        )
        .is_empty()
    );

    let report = bootstrap_workspace(&mut VlieDatabase::default(), &mut Vfs::new(), &root);
    let warning = report.model_warning.expect("the load warns of the model");
    assert!(warning.contains("convention detection"), "{warning}");
    assert!(warning.contains("vlie sync --resync"), "{warning}");
}

/// REQ-1127: a model a newer sync wrote loads with every field this reader
/// knows.
#[test]
fn a_model_from_a_newer_schema_loads_its_modules() {
    let tmp = project();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version": 99, "a_later_field": [1], "modules": [
            {"id": ":app", "path": ".", "a_later_module_field": {},
             "source_roots": [{"path": "src/main/java", "kind": "source", "language": "java",
                               "a_later_root_field": 1}]}]}"#,
    )
    .unwrap();
    let resolved = resolve_modules(&root);
    let modules = &resolved.modules[..resolved.synced_root_count];
    assert_eq!(modules.len(), 1);
    assert_eq!(modules[0].id.as_deref(), Some(":app"));
    assert_eq!(root_paths(modules, &root), ["src/main/java"]);
    let warning = resolved
        .model_warning
        .expect("the load warns of the newer schema");
    assert!(warning.contains("schema version 99"), "{warning}");
    assert!(warning.contains("update Vlie"), "{warning}");
    assert!(warning.contains("vlie sync --resync"), "{warning}");
}

/// REQ-8722: a load of a synced project reads `.vlie/project.json` and runs
/// no build tool.
#[test]
fn a_load_of_a_synced_project_runs_no_build_tool() {
    let tmp = project();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version": 2, "build_system": "maven", "modules": [
            {"id": ":app", "path": ".",
             "source_roots": [{"path": "src/main/java", "kind": "source", "language": "java"}]}]}"#,
    )
    .unwrap();
    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    assert!(
        resolve_modules(&root).synced_root_count > 0,
        "the synced model loads"
    );
    let report = bootstrap_workspace(&mut db, &mut vfs, &root);
    assert_eq!(report.files_indexed.len(), 1);
    assert_eq!(report.model_warning, None);
    assert!(
        !root.join("ran").exists(),
        "the load ran the build's wrapper"
    );
}

/// The discovery owns model metadata through a later read, even when a
/// new model is published between discovery and the read.
#[test]
fn discovery_keeps_its_model_when_the_file_is_replaced() {
    let tmp = project();
    let root = tmp.path().canonicalize().unwrap();
    let path = root.join("src/main/java/A.java");
    let source = root.join(".vlie/project.json");
    let write_model = |module: &str| {
        std::fs::write(
            &source,
            serde_json::json!({"version": 2, "modules": [{
                "id": module, "path": ".", "source_roots": [{
                    "path": "src/main/java", "kind": "source", "language": "java"
                }]
            }]})
            .to_string(),
        )
        .unwrap();
    };
    write_model(":old");
    let reader = Vfs::new().disk_reader();
    let discovered = vlie_workspace::discover_workspace(&root, &reader);
    write_model(":new");
    let scanned = discovered.read(&reader, || {});
    assert_eq!(
        scanned
            .layout
            .module_at(&path, vlie_vfs::FileLanguage::Java),
        Some(Some(":old"))
    );
    let fresh = vlie_workspace::scan_workspace(&root, &reader);
    assert_eq!(
        fresh.layout.module_at(&path, vlie_vfs::FileLanguage::Java),
        Some(Some(":new"))
    );
    assert_ne!(scanned.model_fingerprint(), fresh.model_fingerprint());
}

/// A model that has no modules still walks convention roots and the
/// catch-all without inventing a build module.
#[test]
fn empty_model_keeps_recognized_convention_sources() {
    let tmp = project();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version":2,"modules":[]}"#,
    )
    .unwrap();
    let scan = vlie_workspace::scan_workspace(&root, &Vfs::new().disk_reader());
    assert!(scan.model_warning.is_none());
    assert!(
        scan.discovered
            .iter()
            .any(|(path, _, _)| path.ends_with("A.java"))
    );
    assert_eq!(resolve_modules(&root).synced_root_count, 0);
}
