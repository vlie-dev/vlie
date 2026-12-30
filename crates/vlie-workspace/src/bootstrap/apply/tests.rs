// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use crate::bootstrap::test_support::project;
use vlie_salsa::VlieDatabase;

#[test]
fn bootstrap_populates_workspace_from_plain_directory() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Foo.java"), "class Foo {}").unwrap();
    std::fs::write(tmp.path().join("Bar.kt"), "class Bar").unwrap();
    std::fs::write(tmp.path().join("README.md"), "not source").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    assert_eq!(report.files_indexed.len(), 2);
    assert_eq!(report.source_roots, vec![tmp.path().to_path_buf()]);

    let workspace = db.workspace().expect("workspace should be set");
    assert_eq!(workspace.files(&db).len(), 2);

    for &file_id in &report.files_indexed {
        let sf = db.lookup_file(file_id).expect("file should be interned");
        assert!(!sf.content(&db).is_empty());
    }
    assert_eq!(
        db.availability(),
        vlie_salsa::AvailabilityLevel::FullyParsed
    );
}

/// REQ-1032: reaching a file the database already holds, as a rescan of
/// overlapping roots or of a root with an open document does, updates
/// its one `SourceFile` in place instead of minting a second input.
#[test]
fn reinterning_a_held_file_keeps_its_one_source_file() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("Foo.java");
    std::fs::write(&path, "class Foo {}").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let file_id = vfs.lookup(&path).expect("the file is interned");
    let first = db.lookup_file(file_id).expect("the file has an input");

    std::fs::write(&path, "class Foo { int x; }").unwrap();
    bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    let second = db.lookup_file(file_id).expect("the file keeps its input");
    assert!(first == second, "the file keeps one input");
    assert_eq!(&*second.content(&db).to_string(), "class Foo { int x; }");
}

/// REQ-1032, REQ-1033: a scan that reaches a document an editor holds
/// open, as the language server's install does, updates the document's
/// one input in place with the editor's text, at the editor's `LOW`.
#[test]
fn rescanning_an_open_document_keeps_its_input_and_text() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("Foo.java");
    std::fs::write(&path, "class Foo {}").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let file_id = vfs.lookup(&path).expect("the file is interned");
    let first = db.lookup_file(file_id).expect("the file has an input");
    assert_eq!(db.file_durability(file_id), Some(salsa::Durability::MEDIUM));

    vfs.set_overlay(file_id, "class Foo { int open; }");
    bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    let second = db.lookup_file(file_id).expect("the file keeps its input");
    assert!(first == second, "the document keeps one input");
    assert_eq!(second.content(&db).to_string(), "class Foo { int open; }");
    assert_eq!(db.file_durability(file_id), Some(salsa::Durability::LOW));
}

/// A second workspace root adds its modules to the first's, instead of
/// replacing them, so a multi-root workspace keeps every file's module.
#[test]
fn a_second_root_keeps_the_first_roots_modules() {
    let synced = |dir: &Path, module: &str| {
        let src = dir.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(
            src.join(format!("{module}.java")),
            format!("class {module} {{}}"),
        )
        .unwrap();
        let config = vlie_project::ProjectConfig {
            model_features: 0,
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            build_files: None,
            jar_pool: Vec::new(),
            working_set: Vec::new(),
            version: 1,
            synced_at: None,
            build_system: None,
            modules: vec![vlie_project::ModuleConfig {
                dependency_refs: Vec::new(),
                id: format!(":{module}"),
                display_name: None,
                path: None,
                source_roots: vec![vlie_project::sync::SourceRootConfig {
                    path: "src".to_string(),
                    kind: "source".to_string(),
                    language: Some("java".to_string()),
                    generated: false,
                    package_prefix: None,
                    excludes: Vec::new(),
                }],
                dependencies: Vec::new(),
                module_deps: Vec::new(),
                compiler: None,
                compilations: Vec::new(),
                java_module: None,
                declared_java_module: None,
                coordinates: None,
                exported_classpath: Vec::new(),
                exported_classpath_incomplete: false,
                unresolved_dependencies: Vec::new(),
            }],
        };
        vlie_project::write_project_config(dir, &config).unwrap();
    };
    let first = tempfile::TempDir::new().unwrap();
    let second = tempfile::TempDir::new().unwrap();
    synced(first.path(), "A");
    synced(second.path(), "B");

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let a = bootstrap_workspace(&mut db, &mut vfs, first.path()).files_indexed;
    let b = bootstrap_workspace(&mut db, &mut vfs, second.path()).files_indexed;

    let assignments = db.module_assignments().unwrap();
    let module = |ids: &[FileId]| {
        ids.iter()
            .find(|&&id| vfs.language(id) == FileLanguage::Java)
            .and_then(|&id| assignments.module_of(&db, id))
    };
    assert_eq!(module(&a).as_deref(), Some(":A"));
    assert_eq!(module(&b).as_deref(), Some(":B"));
    let files = db.workspace().unwrap().files(&db).len();
    assert!(files >= 2, "both roots' files stay in the workspace");
}

#[test]
fn shared_physical_source_root_across_modules_gives_each_module_a_view() {
    let tmp = tempfile::TempDir::new().unwrap();
    let shared = tmp.path().join("shared/p");
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::write(
        shared.join("Shared.java"),
        "package p; public class Shared {}",
    )
    .unwrap();
    let plugin_src = tmp.path().join("plugin/p");
    std::fs::create_dir_all(&plugin_src).unwrap();
    std::fs::write(
        plugin_src.join("Plugin.java"),
        "package p; class Plugin { Shared s; }",
    )
    .unwrap();

    let mk_module = |id: &str, roots: &[&str], deps: &[&str]| vlie_project::ModuleConfig {
        dependency_refs: Vec::new(),
        id: id.to_string(),
        display_name: None,
        path: None,
        source_roots: roots
            .iter()
            .map(|r| vlie_project::sync::SourceRootConfig {
                path: (*r).to_string(),
                kind: "source".to_string(),
                language: Some("java".to_string()),
                generated: false,
                package_prefix: None,
                excludes: Vec::new(),
            })
            .collect(),
        dependencies: Vec::new(),
        module_deps: deps
            .iter()
            .map(|d| vlie_project::sync::ModuleDepConfig {
                id: (*d).to_string(),
                scope: "compile".to_string(),
                exported: false,
                compilation: None,
            })
            .collect(),
        compiler: None,
        compilations: Vec::new(),
        java_module: None,
        declared_java_module: None,
        coordinates: None,
        exported_classpath: Vec::new(),
        exported_classpath_incomplete: false,
        unresolved_dependencies: Vec::new(),
    };

    let mut config = project(vec![
        mk_module(":gen", &["shared"], &[]),
        mk_module(":core", &["shared"], &[]),
        mk_module(":plugin", &["plugin"], &[":core"]),
    ]);
    config.module_edges_complete = Some(true);
    vlie_project::write_project_config(tmp.path(), &config).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    let assignments = db.module_assignments().unwrap();
    let shared_modules: Vec<String> = report
        .files_indexed
        .iter()
        .copied()
        .filter(|&id| vfs.file_path(id).ends_with("Shared.java"))
        .filter_map(|id| assignments.module_of(&db, id).map(|m| m.to_string()))
        .collect();
    assert_eq!(
        shared_modules,
        vec![":gen", ":core"],
        "each module compiling a shared physical source root must get its own view"
    );

    let compilations = db.file_compilations().unwrap();
    let shared_compilations: Vec<(String, String)> = report
        .files_indexed
        .iter()
        .copied()
        .filter(|&id| vfs.file_path(id).ends_with("Shared.java"))
        .filter_map(|id| {
            compilations
                .compilation_of(&db, id)
                .map(|c| (c.module.to_string(), c.name.to_string()))
        })
        .collect();
    assert_eq!(
        shared_compilations,
        vec![
            (":gen".to_string(), "main".to_string()),
            (":core".to_string(), "main".to_string()),
        ],
        "each module's view must carry its own CompilationId"
    );
}

/// ADR-0437: a synced module's source and test roots put their files in
/// its `main` and `test` compilations, `main` without the test-scoped
/// dependency, and the catch-all's files in no compilation.
#[test]
fn bootstrap_records_each_files_compilation() {
    let tmp = tempfile::TempDir::new().unwrap();
    for (dir, class) in [("src/main/java", "Main"), ("src/test/java", "MainTest")] {
        let src = tmp.path().join(dir);
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(
            src.join(format!("{class}.java")),
            format!("class {class} {{}}"),
        )
        .unwrap();
    }
    std::fs::write(tmp.path().join("Loose.java"), "class Loose {}").unwrap();
    let root = |path: &str, kind: &str| vlie_project::sync::SourceRootConfig {
        path: path.to_string(),
        kind: kind.to_string(),
        language: Some("java".to_string()),
        generated: false,
        package_prefix: None,
        excludes: Vec::new(),
    };
    let dependency = |path: &str, scope: &str| vlie_project::sync::DependencyConfig {
        id: path.to_string(),
        group: "g".to_string(),
        artifact: path.to_string(),
        version: "1".to_string(),
        classifier: None,
        path: path.to_string(),
        source_path: None,
        scope: scope.to_string(),
        direct: true,
    };
    let module = vlie_project::ModuleConfig {
        dependency_refs: Vec::new(),
        id: ":app".to_string(),
        display_name: None,
        path: None,
        source_roots: vec![
            root("src/main/java", "source"),
            root("src/test/java", "test"),
        ],
        dependencies: vec![
            dependency("/libs/guava.jar", "compile"),
            dependency("/libs/junit.jar", "test"),
        ],
        module_deps: Vec::new(),
        compiler: None,
        compilations: Vec::new(),
        java_module: None,
        declared_java_module: None,
        coordinates: None,
        exported_classpath: Vec::new(),
        exported_classpath_incomplete: false,
        unresolved_dependencies: Vec::new(),
    };
    vlie_project::write_project_config(tmp.path(), &project(vec![module])).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let compilations = db.file_compilations().expect("compilations are recorded");
    let of = |name: &str| {
        let id = report
            .files_indexed
            .iter()
            .copied()
            .find(|&id| vfs.file_path(id).ends_with(name))
            .unwrap();
        compilations
            .compilation_of(&db, id)
            .map(|c| (c.module.to_string(), c.name.to_string()))
    };
    assert_eq!(of("Main.java"), Some((":app".into(), "main".into())));
    assert_eq!(of("MainTest.java"), Some((":app".into(), "test".into())));
    assert_eq!(of("Loose.java"), None);

    let main = vlie_salsa::CompilationId {
        module: ":app".into(),
        name: "main".into(),
    };
    let test = vlie_salsa::CompilationId {
        module: ":app".into(),
        name: "test".into(),
    };
    let table = compilations.compilations(&db);
    assert_eq!(
        table[&main].archives.as_deref(),
        Some(&[PathBuf::from("/libs/guava.jar")][..])
    );
    assert_eq!(
        table[&test].archives.as_deref(),
        Some(
            &[
                PathBuf::from("/libs/guava.jar"),
                PathBuf::from("/libs/junit.jar")
            ][..]
        )
    );
    assert_eq!(table[&test].depends_on, [main]);
}
