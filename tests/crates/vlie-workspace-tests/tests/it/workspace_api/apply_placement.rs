// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::support::{java_module, project};
use std::path::{Path, PathBuf};
use vlie_salsa::Db;
use vlie_salsa::VlieDatabase;
use vlie_vfs::Vfs;
use vlie_workspace::bootstrap_workspace;

/// REQ-9760: with a synced model, a file only convention detection finds,
/// as in a module only an inactive profile lists, is outside the default
/// build, and a synced module's file is in it.
#[test]
fn a_file_no_synced_module_claims_is_outside_the_default_build() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("pom.xml"), "<project/>").unwrap();
    for (dir, class) in [
        ("core/src/main/java", "Core"),
        ("fuzz/src/main/java", "Fuzz"),
    ] {
        let src = tmp.path().join(dir);
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(
            src.join(format!("{class}.java")),
            format!("class {class} {{}}"),
        )
        .unwrap();
    }
    std::fs::write(tmp.path().join("fuzz/pom.xml"), "<project/>").unwrap();
    let config = project(vec![vlie_project_model::ModuleConfig {
        dependency_refs: Vec::new(),
        id: ":core".to_string(),
        display_name: None,
        path: Some("core".to_string()),
        source_roots: vec![vlie_project_model::SourceRootConfig {
            path: "core/src/main/java".to_string(),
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
    }]);
    vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let build = db
        .default_build()
        .expect("the bootstrap sets the default build");
    let mut seen = Vec::new();
    for &id in &report.files_indexed {
        let text = db.lookup_file(id).unwrap().content(&db).to_string();
        if text.starts_with("class ") {
            seen.push((text, build.builds(&db, id)));
        }
    }
    seen.sort();
    assert_eq!(
        seen,
        [
            ("class Core {}".to_string(), true),
            ("class Fuzz {}".to_string(), false)
        ]
    );
}

/// REQ-9903: a file its root's excludes name, which the build's compiler
/// skips, is outside the default build, and its siblings are in it.
#[test]
fn a_file_its_root_excludes_is_outside_the_default_build() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("pom.xml"), "<project/>").unwrap();
    let src = tmp.path().join("src");
    std::fs::create_dir_all(src.join("p")).unwrap();
    std::fs::write(src.join("module-info.java"), "module m {}").unwrap();
    std::fs::write(src.join("p/Kept.java"), "class Kept {}").unwrap();
    let config = project(vec![vlie_project_model::ModuleConfig {
        dependency_refs: Vec::new(),
        id: ":m".to_string(),
        display_name: None,
        path: Some(".".to_string()),
        source_roots: vec![vlie_project_model::SourceRootConfig {
            path: "src".to_string(),
            kind: "source".to_string(),
            language: Some("java".to_string()),
            generated: false,
            package_prefix: None,
            excludes: vec!["module-info.java".to_string()],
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
    }]);
    vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let build = db
        .default_build()
        .expect("the bootstrap sets the default build");
    let mut seen = Vec::new();
    for &id in &report.files_indexed {
        let text = db.lookup_file(id).unwrap().content(&db).to_string();
        if text.starts_with("class ") || text.starts_with("module ") {
            seen.push((text, build.builds(&db, id)));
        }
    }
    seen.sort();
    assert_eq!(
        seen,
        [
            ("class Kept {}".to_string(), true),
            ("module m {}".to_string(), false)
        ]
    );
}

/// REQ-9760: a re-index after a sync that newly claims a file puts it in
/// the default build, as the new model states.
#[test]
fn a_file_a_new_sync_claims_joins_the_default_build() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("pom.xml"), "<project/>").unwrap();
    for (dir, class) in [
        ("core/src/main/java", "Core"),
        ("fuzz/src/main/java", "Fuzz"),
    ] {
        let src = tmp.path().join(dir);
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(
            src.join(format!("{class}.java")),
            format!("class {class} {{}}"),
        )
        .unwrap();
    }
    std::fs::write(tmp.path().join("fuzz/pom.xml"), "<project/>").unwrap();
    let module = |name: &str| vlie_project_model::ModuleConfig {
        dependency_refs: Vec::new(),
        id: format!(":{name}"),
        display_name: None,
        path: Some(name.to_string()),
        source_roots: vec![vlie_project_model::SourceRootConfig {
            path: format!("{name}/src/main/java"),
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
    };
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    vlie_sync_core::write_project_config(tmp.path(), &project(vec![module("core")])).unwrap();
    bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    vlie_sync_core::write_project_config(
        tmp.path(),
        &project(vec![module("core"), module("fuzz")]),
    )
    .unwrap();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let build = db
        .default_build()
        .expect("the bootstrap sets the default build");
    let mut seen = Vec::new();
    for &id in &report.files_indexed {
        let text = db.lookup_file(id).unwrap().content(&db).to_string();
        if text.starts_with("class ") {
            seen.push((text, build.builds(&db, id)));
        }
    }
    seen.sort();
    assert_eq!(
        seen,
        [
            ("class Core {}".to_string(), true),
            ("class Fuzz {}".to_string(), true)
        ]
    );
}

/// ADR-0570: a file on the module's `-sourcepath` that no compiled root
/// holds joins the workspace after the compiled files, in the module and
/// in no compilation, and is recorded as a source path file; a file both
/// hold stays compiled.
#[test]
fn a_source_path_file_joins_the_module_and_no_compilation() {
    let tmp = tempfile::TempDir::new().unwrap();
    let compiled = tmp.path().join("app/src/main/java");
    let source_path = tmp.path().join("app/sp/p");
    std::fs::create_dir_all(&compiled).unwrap();
    std::fs::create_dir_all(&source_path).unwrap();
    std::fs::write(compiled.join("Main.java"), "class Main { p.A a; }").unwrap();
    std::fs::write(source_path.join("A.java"), "package p; public class A {}").unwrap();
    let mut module = java_module("app", None, None);
    if let Some(compiler) = module.compiler.as_mut() {
        compiler.java_compiler_args = vec!["-sourcepath".into(), "sp".into()];
    }
    vlie_sync_core::write_project_config(tmp.path(), &project(vec![module])).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let id_of = |name: &str| {
        report
            .files_indexed
            .iter()
            .copied()
            .find(|&id| vfs.file_path(id).ends_with(name))
            .unwrap()
    };
    let (main, a) = (id_of("Main.java"), id_of("A.java"));
    let paths = db.source_paths().expect("the source paths are recorded");
    assert!(paths.files(&db).contains(&a));
    assert!(!paths.files(&db).contains(&main));
    assert_eq!(paths.entries_of(&db, main).map(|e| e.len()), Some(1));
    let assignments = db.module_assignments().unwrap();
    assert_eq!(assignments.module_of(&db, a).as_deref(), Some("app"));
    let compilations = db.file_compilations().unwrap();
    assert!(compilations.compilation_of(&db, a).is_none());
    assert!(compilations.compilation_of(&db, main).is_some());
    let files = db.workspace().unwrap().files(&db).to_vec();
    let position = |id| files.iter().position(|&f| f == id).unwrap();
    assert!(position(main) < position(a));
}

/// A compilation whose own javac arguments name another source path than
/// its module's looks its classes up on it, as a Maven execution that
/// compiles the module descriptor alone does beside a default compilation
/// whose `-sourcepath` names no directory.
#[test]
fn a_file_reads_its_compilations_own_source_path() {
    let tmp = tempfile::TempDir::new().unwrap();
    let sources = tmp.path().join("app/src");
    std::fs::create_dir_all(sources.join("p")).unwrap();
    std::fs::write(sources.join("p/Main.java"), "package p; class Main {}").unwrap();
    std::fs::write(sources.join("module-info.java"), "module m {}").unwrap();
    let args = |entry: &str| vec!["-sourcepath".to_string(), entry.to_string()];
    let mut module = java_module("app", None, None);
    module.source_roots[0].path = "app/src".into();
    if let Some(compiler) = module.compiler.as_mut() {
        compiler.java_compiler_args = args("none");
    }
    let compilation = |name: &str, own: Option<Vec<String>>, filter: (&[&str], &[&str])| {
        let patterns = |list: &[&str]| list.iter().map(|p| p.to_string()).collect();
        vlie_project_model::CompilationConfig {
            name: name.into(),
            source_roots: vec!["app/src".into()],
            scopes: vec!["main".into()],
            depends_on: Vec::new(),
            target_platform: Default::default(),
            kmp_depends_on: Vec::new(),
            kmp_variants: None,
            kmp_metadata_visibility: None,
            kmp_default_source_set: false,
            friend_module_compilations: Vec::new(),
            friend_compilations: Vec::new(),
            kotlin_compiler_args: None,
            java_release: None,
            java_source: None,
            java_compiler_args: own,
            java_compiler_command_line: false,
            java_home: None,
            java_output: None,
            other_outputs: Vec::new(),
            classpath: Vec::new(),
            source_filter: Some(vlie_project_model::SourceFilter {
                includes: patterns(filter.0),
                excludes: patterns(filter.1),
            }),
            classpath_incomplete: false,
            generated_sources_incomplete: false,
        }
    };
    module.compilations = vec![
        compilation("main", None, (&[], &["module-info.java"])),
        compilation("java9", Some(args("src")), (&["module-info.java"], &[])),
    ];
    vlie_sync_core::write_project_config(tmp.path(), &project(vec![module])).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let entries_of = |name: &str| {
        let file = report
            .files_indexed
            .iter()
            .copied()
            .find(|&id| vfs.file_path(id).ends_with(name))
            .unwrap();
        db.source_paths().unwrap().entries_of(&db, file).unwrap()
    };
    let ends = |entries: Vec<smol_str::SmolStr>, end: &str| {
        assert_eq!(entries.len(), 1);
        assert!(entries[0].ends_with(end), "{entries:?}");
    };
    ends(entries_of("Main.java"), "app/none");
    ends(entries_of("module-info.java"), "app/src");
}

/// ADR-0615: a file compiles with its compilation's own javac options
/// where the model records them, so a test task that passes no
/// `--module-path` gives its files none though `main`'s, which the module
/// carries, passes one.
#[test]
fn a_file_compiles_with_its_compilations_own_options() {
    let tmp = tempfile::TempDir::new().unwrap();
    for (dir, file) in [("main", "Main.java"), ("test", "MainTest.java")] {
        let root = tmp.path().join(format!("app/src/{dir}/java"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(file), format!("class {dir} {{}}")).unwrap();
    }
    let main_args = vec!["--module-path".to_string(), "m.jar".to_string()];
    let mut module = java_module("app", None, None);
    let mut test_root = module.source_roots[0].clone();
    test_root.path = "app/src/test/java".into();
    test_root.kind = "test".into();
    module.source_roots.push(test_root);
    if let Some(compiler) = module.compiler.as_mut() {
        compiler.java_compiler_args.clone_from(&main_args);
    }
    let compilation = |name: &str, args: Vec<String>| vlie_project_model::CompilationConfig {
        name: name.into(),
        source_roots: vec![format!("app/src/{name}/java")],
        scopes: vec![name.into()],
        depends_on: Vec::new(),
        target_platform: Default::default(),
        kmp_depends_on: Vec::new(),
        kmp_variants: None,
        kmp_metadata_visibility: None,
        kmp_default_source_set: false,
        friend_module_compilations: Vec::new(),
        friend_compilations: Vec::new(),
        kotlin_compiler_args: None,
        java_release: None,
        java_source: None,
        java_compiler_args: Some(args),
        java_compiler_command_line: false,
        java_home: None,
        java_output: None,
        other_outputs: Vec::new(),
        classpath: Vec::new(),
        source_filter: None,
        classpath_incomplete: false,
        generated_sources_incomplete: false,
    };
    // `test` alone runs processors, from a processor path the build
    // names relative to the module, where javac runs.
    let processors = tmp.path().join("app/procs");
    std::fs::create_dir_all(&processors).unwrap();
    let test_args = vec!["-processorpath".to_string(), "procs".to_string()];
    module.compilations = vec![
        compilation("main", main_args),
        compilation("test", test_args),
    ];
    vlie_sync_core::write_project_config(tmp.path(), &project(vec![module])).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let id_of = |name: &str| {
        report
            .files_indexed
            .iter()
            .copied()
            .find(|&id| vfs.file_path(id).ends_with(name))
            .unwrap()
    };
    let module_path = |name: &str| {
        vlie_salsa::javac_options_of(&db, id_of(name))
            .module_path
            .clone()
    };
    assert_eq!(module_path("Main.java"), [tmp.path().join("app/m.jar")]);
    assert_eq!(
        vlie_salsa::javac_options_of(&db, id_of("Main.java")).missing_path_elements,
        [PathBuf::from("m.jar")]
    );
    assert!(module_path("MainTest.java").is_empty());
    let processor_path = |name: &str| {
        vlie_salsa::javac_options_of(&db, id_of(name))
            .processor_path
            .clone()
    };
    assert_eq!(processor_path("Main.java"), None);
    assert_eq!(
        processor_path("MainTest.java"),
        Some(vec![processors.clone()])
    );
    let options = db.compiler_options().unwrap();
    let archives: Vec<&Path> = options
        .processor_archives(&db)
        .iter()
        .map(|a| a.path.as_path())
        .collect();
    assert_eq!(archives, [processors.as_path()]);
}
