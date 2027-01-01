// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use crate::bootstrap::test_support::project;
use vlie_salsa::VlieDatabase;

/// REQ-1008, REQ-7029: deduplication compares what the VFS reader
/// decodes, with the byte sequences it couldn't map: identical bytes
/// that two encodings decode differently are two files, so are
/// different undecodable bytes that leave the same text, and different
/// bytes that decode alike, a BOM and none, are one.
#[test]
fn deduplication_compares_decoded_text_and_undecodable_bytes() {
    let tmp = tempfile::TempDir::new().unwrap();
    let write = |name: &str, bytes: &[u8]| {
        let path = tmp.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    };
    let owner = |reader: &vlie_vfs::DiskReader, first: &Path, second: &Path| {
        let mut seen = FxHashMap::default();
        assert!(
            earlier_copy_owner(
                &crate::layout::SourceFingerprint::read(reader, first),
                first,
                None,
                &mut seen,
                &None
            )
            .is_none()
        );
        earlier_copy_owner(
            &crate::layout::SourceFingerprint::read(reader, second),
            second,
            None,
            &mut seen,
            &None,
        )
        .is_some()
    };

    let latin = tmp.path().join("latin");
    std::fs::create_dir(&latin).unwrap();
    let mut reader = Vfs::new().disk_reader();
    reader.set_source_encodings([(
        latin.clone(),
        vlie_vfs::SourceEncoding::javac(Some("ISO-8859-1")),
    )]);
    let bytes = b"class A { String s = \"\xe9\"; }";
    let (plain, in_latin) = (write("A.java", bytes), latin.join("A.java"));
    std::fs::write(&in_latin, bytes).unwrap();
    assert!(
        !owner(&reader, &plain, &in_latin),
        "two encodings, two files"
    );

    let reader = Vfs::new().disk_reader();
    let (ff, fe) = (
        write("Ff.java", b"class A { String s = \"\xff\"; }"),
        write("Fe.java", b"class A { String s = \"\xfe\"; }"),
    );
    assert!(!owner(&reader, &ff, &fe), "different undecodable bytes");

    let (bare, bom) = (
        write("Bare.java", b"class B {}"),
        write("Bom.java", b"\xef\xbb\xbfclass B {}"),
    );
    assert!(owner(&reader, &bare, &bom), "a BOM decodes away");
}

/// Two directories of a module source path whose descriptors are byte
/// for byte the same both stay in the workspace, because each declares
/// the module of its own directory, while two identical sources with no
/// placement are still read once.
#[test]
fn identical_descriptors_of_two_module_directories_both_stay() {
    let tmp = tempfile::TempDir::new().unwrap();
    for dir in ["m1x", "m2x"] {
        let src = tmp.path().join(dir);
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("module-info.java"), "module blah {}").unwrap();
    }
    for dir in ["a", "b"] {
        let src = tmp.path().join(dir).join("p");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("C.java"), "package p; class C {}").unwrap();
    }
    let module = |name: &str, placed: bool| vlie_project_model::ModuleConfig {
        dependency_refs: Vec::new(),
        id: format!(":{name}"),
        display_name: None,
        path: None,
        source_roots: vec![vlie_project_model::SourceRootConfig {
            path: name.to_string(),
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
        java_module: placed.then(|| vlie_project_model::JavaModulePlacement::SourcePath {
            name: name.to_string(),
        }),
        declared_java_module: None,
        coordinates: None,
        exported_classpath: Vec::new(),
        exported_classpath_incomplete: false,
        unresolved_dependencies: Vec::new(),
    };
    vlie_sync_core::write_project_config(
        tmp.path(),
        &project(vec![
            module("m1x", true),
            module("m2x", true),
            module("a", false),
            module("b", false),
        ]),
    )
    .unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let count = |suffix: &str| {
        report
            .files_indexed
            .iter()
            .filter(|&&id| vfs.file_path(id).ends_with(suffix))
            .count()
    };
    assert_eq!(count("module-info.java"), 2);
    assert_eq!(count("C.java"), 1);
}

/// A byte-identical source is read once only by a module that compiles
/// against the module keeping it, as guava-gwt republishes `:guava`'s
/// sources. Two module sets the model keeps apart, as guava's main and
/// `android/` reactors, each keep their copy, because each copy's names
/// mean its own module's classes.
#[test]
fn an_identical_source_is_shared_only_along_a_stated_edge() {
    let tmp = tempfile::TempDir::new().unwrap();
    for dir in ["a", "b", "c"] {
        let src = tmp.path().join(dir).join("p");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("C.java"), "package p; class C {}").unwrap();
    }
    let module = |name: &str, deps: &[&str]| vlie_project_model::ModuleConfig {
        dependency_refs: Vec::new(),
        id: format!(":{name}"),
        display_name: None,
        path: None,
        source_roots: vec![vlie_project_model::SourceRootConfig {
            path: name.to_string(),
            kind: "source".to_string(),
            language: Some("java".to_string()),
            generated: false,
            package_prefix: None,
            excludes: Vec::new(),
        }],
        dependencies: Vec::new(),
        module_deps: deps
            .iter()
            .map(|d| vlie_project_model::ModuleDepConfig {
                id: d.to_string(),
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
        module("a", &[]),
        module("b", &[]),
        module("c", &[":a"]),
    ]);
    config.module_edges_complete = Some(true);
    vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let kept: Vec<String> = report
        .files_indexed
        .iter()
        .map(|&id| vfs.file_path(id).to_string_lossy().into_owned())
        .filter(|p| p.ends_with("C.java"))
        .collect();
    assert_eq!(
        kept.len(),
        2,
        "a and b each keep a copy, c shares a's: {kept:?}"
    );
    assert!(kept.iter().any(|p| p.contains("/a/")));
    assert!(kept.iter().any(|p| p.contains("/b/")));
}

#[test]
fn identical_source_not_shared_across_test_only_edge_or_hidden_from_dependents() {
    let tmp = tempfile::TempDir::new().unwrap();
    for dir in ["j5/main", "j6/main", "j6/arch", "j6-engine/main"] {
        let p = tmp.path().join(dir).join("p");
        std::fs::create_dir_all(&p).unwrap();
    }
    std::fs::write(
        tmp.path().join("j5/main/p/AnalyzeClasses.java"),
        "package p; public @interface AnalyzeClasses {}",
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("j6/main/p/AnalyzeClasses.java"),
        "package p; public @interface AnalyzeClasses {}",
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("j6/arch/p/ArchRule.java"),
        "package p; class ArchRule {}",
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("j6-engine/main/p/Engine.java"),
        "package p; class Engine {}",
    )
    .unwrap();

    let mk_comp = |name: &str, root: &str, scopes: &[&str], depends_on: &[&str]| {
        vlie_project_model::CompilationConfig {
            name: name.to_string(),
            source_roots: vec![root.to_string()],
            scopes: scopes.iter().map(|s| (*s).to_string()).collect(),
            depends_on: depends_on.iter().map(|s| (*s).to_string()).collect(),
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
            java_compiler_args: None,
            java_compiler_command_line: false,
            java_home: None,
            java_output: None,
            other_outputs: Vec::new(),
            classpath: Vec::new(),
            source_filter: None,
            classpath_incomplete: false,
            generated_sources_incomplete: false,
        }
    };
    let mk_root = |path: &str, kind: &str| vlie_project_model::SourceRootConfig {
        path: path.to_string(),
        kind: kind.to_string(),
        language: Some("java".to_string()),
        generated: false,
        package_prefix: None,
        excludes: Vec::new(),
    };

    let j5 = vlie_project_model::ModuleConfig {
        dependency_refs: Vec::new(),
        id: ":junit5-api".to_string(),
        display_name: None,
        path: None,
        source_roots: vec![mk_root("j5/main", "source")],
        dependencies: Vec::new(),
        module_deps: Vec::new(),
        compiler: None,
        compilations: vec![mk_comp("main", "j5/main", &["compile"], &[])],
        java_module: None,
        declared_java_module: None,
        coordinates: None,
        exported_classpath: Vec::new(),
        exported_classpath_incomplete: false,
        unresolved_dependencies: Vec::new(),
    };
    let j6 = vlie_project_model::ModuleConfig {
        dependency_refs: Vec::new(),
        id: ":junit6-api".to_string(),
        display_name: None,
        path: None,
        source_roots: vec![mk_root("j6/main", "source"), mk_root("j6/arch", "test")],
        dependencies: Vec::new(),
        // Only `archTest` depends on `:junit5-api`, NOT `main`.
        module_deps: vec![vlie_project_model::ModuleDepConfig {
            id: ":junit5-api".to_string(),
            scope: "archTest".to_string(),
            exported: false,
            compilation: None,
        }],
        compiler: None,
        compilations: vec![
            mk_comp("main", "j6/main", &["compile"], &[]),
            mk_comp("archTest", "j6/arch", &["compile", "archTest"], &["main"]),
        ],
        java_module: None,
        declared_java_module: None,
        coordinates: None,
        exported_classpath: Vec::new(),
        exported_classpath_incomplete: false,
        unresolved_dependencies: Vec::new(),
    };
    let engine = vlie_project_model::ModuleConfig {
        dependency_refs: Vec::new(),
        id: ":junit6-engine".to_string(),
        display_name: None,
        path: None,
        source_roots: vec![mk_root("j6-engine/main", "source")],
        dependencies: Vec::new(),
        module_deps: vec![vlie_project_model::ModuleDepConfig {
            id: ":junit6-api".to_string(),
            scope: "compile".to_string(),
            exported: false,
            compilation: None,
        }],
        compiler: None,
        compilations: vec![mk_comp("main", "j6-engine/main", &["compile"], &[])],
        java_module: None,
        declared_java_module: None,
        coordinates: None,
        exported_classpath: Vec::new(),
        exported_classpath_incomplete: false,
        unresolved_dependencies: Vec::new(),
    };

    let mut config = project(vec![j5, j6, engine]);
    config.module_edges_complete = Some(true);
    vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    let kept: Vec<String> = report
        .files_indexed
        .iter()
        .map(|&id| vfs.file_path(id).to_string_lossy().into_owned())
        .filter(|p| p.ends_with("AnalyzeClasses.java"))
        .collect();
    assert_eq!(
        kept.len(),
        2,
        "an archTest-only edge must not deduplicate :junit6-api's main copy onto :junit5-api: {kept:?}"
    );

    let assignments = db.module_assignments().unwrap();
    let kept_modules: Vec<String> = report
        .files_indexed
        .iter()
        .copied()
        .filter(|&id| vfs.file_path(id).ends_with("AnalyzeClasses.java"))
        .filter_map(|id| assignments.module_of(&db, id).map(|m| m.to_string()))
        .collect();
    assert_eq!(
        kept_modules,
        vec![":junit5-api", ":junit6-api"],
        ":junit6-api must own its own AnalyzeClasses.java so :junit6-engine sees it"
    );
}

#[test]
fn excluded_copies_cannot_displace_admitted_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let output = tmp.path().join("build/classes");
    let sources = tmp.path().join("src");
    std::fs::create_dir_all(&output).unwrap();
    std::fs::create_dir_all(&sources).unwrap();
    for (name, text) in [("A.java", "class A {}"), ("B.kt", "class B")] {
        std::fs::write(output.join(name), text).unwrap();
        std::fs::write(sources.join(name), text).unwrap();
    }
    let reader = Vfs::new().disk_reader();
    let discovered = discover_workspace(tmp.path(), &reader);
    let expected = sources.canonicalize().unwrap();
    assert_eq!(
        discovered.source_files().collect::<Vec<_>>(),
        [expected.join("A.java"), expected.join("B.kt")]
    );
}
