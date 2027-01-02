// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::support::{module_with_roots, project, write_java};
use rustc_hash::FxHashSet;
use std::path::{Path, PathBuf};
use vlie_salsa::VlieDatabase;
use vlie_vfs::{FileLanguage, Vfs};
use vlie_workspace::bootstrap_workspace;

#[test]
fn bootstrap_marks_unsynced_build_sources_and_catch_all_incomplete() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
    let src_main_java = tmp.path().join("src/main/java");
    std::fs::create_dir_all(&src_main_java).unwrap();
    std::fs::write(src_main_java.join("Main.java"), "class Main {}").unwrap();
    // Only reached via the catch-all, unlike Main.java above — must be
    // marked classpath-incomplete so classpath-dependent diagnostics get
    // suppressed for it downstream (see `vlie-analysis::all_diagnostics`).
    std::fs::write(tmp.path().join("Scratch.java"), "class Scratch {}").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let main = vfs.lookup(&src_main_java.join("Main.java")).unwrap();
    let scratch = vfs.lookup(&tmp.path().join("Scratch.java")).unwrap();
    let completeness = db.classpath_completeness().unwrap();
    assert!(completeness.is_incomplete(&db, main));
    assert!(completeness.is_incomplete(&db, scratch));

    let model = project(vec![module_with_roots(
        "app",
        &[("src/main/java", false)],
        &[],
    )]);
    vlie_sync_core::write_project_config(tmp.path(), &model).unwrap();
    bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    let completeness = db.classpath_completeness().unwrap();
    assert!(!completeness.is_incomplete(&db, main));
    assert!(completeness.is_incomplete(&db, scratch));
}

/// Regression test: an already-synced project model (`.vlie/project.json`,
/// written by `vlie sync` or the check-corpus tooling) must be consulted
/// alongside convention-based guessing — a non-standard source directory
/// (a custom Gradle `sourceSets` layout like `src/main/java21`, which the
/// directory-existence convention heuristic has no way to discover)
/// resolves correctly when the sync already named it.
#[test]
fn workspace_descriptor_follows_the_synced_build_system() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
    std::fs::write(root.join("build.gradle.kts"), "").unwrap();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(root.join(".vlie/project.json"), serde_json::json!({"version": 2, "build_system": "maven", "modules": [{"id": ":app", "path": ".", "source_roots": [{"path": "src/main/java", "kind": "source", "language": "java"}], "dependencies": []}]}).to_string()).unwrap();
    write_java(root, "src/main/java/A.java", "class A {}");
    let mut db = vlie_salsa::VlieDatabase::new();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, root);
    let root_id = vlie_core::logical_path(&root.canonicalize().unwrap());
    let descriptors = db.compiler_options().unwrap().descriptors(&db);
    assert_eq!(descriptors.get(&root_id), Some(&root.join("pom.xml")));
}

#[test]
fn bootstrap_uses_an_already_synced_project_models_non_standard_source_root() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
    let custom_src = tmp.path().join("src/main/java21");
    std::fs::create_dir_all(&custom_src).unwrap();
    std::fs::write(custom_src.join("Main.java"), "class Main {}").unwrap();
    // The conventional location exists too, but is empty — it must not
    // manufacture a duplicate or spurious second file.
    let conventional_src = tmp.path().join("src/main/java");
    std::fs::create_dir_all(&conventional_src).unwrap();

    let config = vlie_project_model::ProjectConfig {
        model_features: 0,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        jar_pool: Vec::new(),
        working_set: Vec::new(),
        version: 1,
        synced_at: None,
        build_system: Some("gradle".to_string()),
        modules: vec![vlie_project_model::ModuleConfig {
            dependency_refs: Vec::new(),
            id: ":".to_string(),
            display_name: None,
            path: None,
            source_roots: vec![vlie_project_model::SourceRootConfig {
                path: "src/main/java21".to_string(),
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
    vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    // The whole-workspace-root catch-all (see `resolve_modules`'s doc
    // comment) also picks up `build.gradle` itself (recognized as
    // Groovy source) — this test only cares that the synced module's
    // own non-standard source root resolved its one real Java file,
    // and that it was not duplicated with the (empty) conventional one.
    let java_contents: Vec<String> = report
        .files_indexed
        .iter()
        .filter(|&&id| vfs.language(id) == FileLanguage::Java)
        .map(|&id| db.lookup_file(id).unwrap().content(&db).to_string())
        .collect();
    assert_eq!(java_contents, vec!["class Main {}".to_string()]);
}

/// Regression test: a *partial* sync — a large multi-module reactor
/// where most submodules failed dependency resolution and the synced
/// project model names only the few that succeeded — must not *lose*
/// source coverage the convention heuristic would still have found by
/// simply walking the directory tree. Preferring the synced model
/// wholesale (rather than union-ing it with convention detection) once
/// dropped the vast majority of a real multi-module Maven project's own
/// submodules this way, since only two of dozens had resolved.
#[test]
fn bootstrap_unions_a_partial_sync_with_convention_detected_modules() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("pom.xml"), "<project></project>").unwrap();

    // The module a partial sync *did* resolve.
    let synced_module = tmp.path().join("module-a");
    std::fs::create_dir_all(synced_module.join("src/main/java")).unwrap();
    std::fs::write(synced_module.join("src/main/java/A.java"), "class A {}").unwrap();

    // A sibling module the sync never resolved at all (absent from
    // project.json), but which convention detection can still find via
    // its own `pom.xml` + standard layout.
    let unsynced_module = tmp.path().join("module-b");
    std::fs::create_dir_all(unsynced_module.join("src/main/java")).unwrap();
    std::fs::write(unsynced_module.join("pom.xml"), "<project></project>").unwrap();
    std::fs::write(unsynced_module.join("src/main/java/B.java"), "class B {}").unwrap();

    let config = vlie_project_model::ProjectConfig {
        model_features: 0,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        jar_pool: Vec::new(),
        working_set: Vec::new(),
        version: 1,
        synced_at: None,
        build_system: Some("maven".to_string()),
        modules: vec![vlie_project_model::ModuleConfig {
            dependency_refs: Vec::new(),
            id: "module-a".to_string(),
            display_name: None,
            path: Some("module-a".to_string()),
            source_roots: vec![vlie_project_model::SourceRootConfig {
                path: "module-a/src/main/java".to_string(),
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
    vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    let contents: FxHashSet<String> = report
        .files_indexed
        .iter()
        .map(|&id| db.lookup_file(id).unwrap().content(&db).to_string())
        .collect();
    assert_eq!(
        contents,
        ["class A {}".to_string(), "class B {}".to_string()]
            .into_iter()
            .collect::<FxHashSet<_>>(),
        "both the synced module and the convention-only module must be indexed"
    );
}

/// A compilation whose module depends on its own project, as a Gradle
/// test suite's `implementation(project(project.path))` does, reads that
/// module's `main`, though its model records no `depends_on`.
#[test]
fn a_module_dependency_on_itself_is_its_main_compilation() {
    let tmp = tempfile::TempDir::new().unwrap();
    for (dir, class) in [
        ("src/main/java", "Main"),
        ("src/demo/java", "Demo"),
        ("src/fixtures/java", "Fixture"),
    ] {
        let src = tmp.path().join(dir);
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(
            src.join(format!("{class}.java")),
            format!("class {class} {{}}"),
        )
        .unwrap();
    }
    let compilation = |name: &str, root: &str, scope: &str| vlie_project_model::CompilationConfig {
        name: name.to_string(),
        source_roots: vec![root.to_string()],
        scopes: vec![scope.to_string()],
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
        java_compiler_args: None,
        java_compiler_command_line: false,
        java_home: None,
        java_output: None,
        other_outputs: Vec::new(),
        classpath: Vec::new(),
        source_filter: None,
        classpath_incomplete: false,
        generated_sources_incomplete: false,
    };
    let root = |path: &str| vlie_project_model::SourceRootConfig {
        path: path.to_string(),
        kind: "source".to_string(),
        language: Some("java".to_string()),
        generated: false,
        package_prefix: None,
        excludes: Vec::new(),
    };
    let module = vlie_project_model::ModuleConfig {
        dependency_refs: Vec::new(),
        id: ":".to_string(),
        display_name: None,
        path: None,
        source_roots: vec![
            root("src/main/java"),
            root("src/demo/java"),
            root("src/fixtures/java"),
        ],
        dependencies: Vec::new(),
        module_deps: [
            // `main` reading its own project is no edge to itself.
            ("compile", None),
            ("demoTests", None),
            ("demoTests", Some("fixtures")),
            // A compilation the module doesn't have is no edge.
            ("demoTests", Some("absent")),
        ]
        .into_iter()
        .map(|(scope, compilation)| vlie_project_model::ModuleDepConfig {
            id: ":".to_string(),
            scope: scope.to_string(),
            exported: false,
            compilation: compilation.map(str::to_string),
        })
        .collect(),
        compiler: None,
        compilations: vec![
            compilation("main", "src/main/java", "compile"),
            compilation("demoTests", "src/demo/java", "demoTests"),
            compilation("fixtures", "src/fixtures/java", "fixtures"),
        ],
        java_module: None,
        declared_java_module: None,
        coordinates: None,
        exported_classpath: Vec::new(),
        exported_classpath_incomplete: false,
        unresolved_dependencies: Vec::new(),
    };
    vlie_sync_core::write_project_config(tmp.path(), &project(vec![module])).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let compilations = db.file_compilations().expect("compilations are recorded");
    let id = |name: &str| vlie_salsa::CompilationId {
        module: ":".into(),
        name: name.into(),
    };
    let table = compilations.compilations(&db);
    assert_eq!(
        table[&id("demoTests")].depends_on,
        [id("main"), id("fixtures")]
    );
    assert!(table[&id("main")].depends_on.is_empty());
    assert!(table[&id("fixtures")].depends_on.is_empty());
}

/// REQ-7930: a compilation whose build passes its dependencies to javac on the
/// module path, as elasticsearch's x-pack plugins do for `main` alone,
/// reads those archives, though its recorded class path names none of
/// them and its module's test compilation lists them.
#[test]
fn a_compilation_reads_the_archives_its_module_path_names() {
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
    let root = |path: &str, kind: &str| vlie_project_model::SourceRootConfig {
        path: path.to_string(),
        kind: kind.to_string(),
        language: Some("java".to_string()),
        generated: false,
        package_prefix: None,
        excludes: Vec::new(),
    };
    let dependency = |path: &str, scope: &str| vlie_project_model::DependencyConfig {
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
    let compilation = |name: &str,
                       roots: &[&str],
                       classpath: Vec<vlie_project_model::ClasspathItem>,
                       args: Option<Vec<String>>| {
        vlie_project_model::CompilationConfig {
            name: name.to_string(),
            source_roots: roots.iter().map(|r| r.to_string()).collect(),
            scopes: vec![name.to_string()],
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
            java_compiler_args: args,
            java_compiler_command_line: false,
            java_home: None,
            java_output: None,
            other_outputs: Vec::new(),
            classpath,
            source_filter: None,
            classpath_incomplete: false,
            generated_sources_incomplete: false,
        }
    };
    let archive = |index| vlie_project_model::ClasspathItem::Archive { index };
    let module = vlie_project_model::ModuleConfig {
        dependency_refs: (0..3)
            .map(|index| vlie_project_model::DependencyRef {
                index,
                scope: "test".to_string(),
            })
            .collect(),
        id: ":esql".to_string(),
        display_name: None,
        path: None,
        source_roots: vec![
            root("src/main/java", "source"),
            root("src/test/java", "test"),
        ],
        dependencies: Vec::new(),
        module_deps: Vec::new(),
        compiler: None,
        compilations: vec![
            compilation(
                "main",
                &["src/main/java"],
                vec![archive(0)],
                Some(vec![
                    "--add-modules=ALL-MODULE-PATH".to_string(),
                    "--module-path=/libs/lucene-core.jar:/libs/mods".to_string(),
                ]),
            ),
            compilation(
                "test",
                &["src/test/java"],
                vec![archive(0), archive(1), archive(2)],
                None,
            ),
        ],
        java_module: None,
        declared_java_module: None,
        coordinates: None,
        exported_classpath: Vec::new(),
        exported_classpath_incomplete: false,
        unresolved_dependencies: Vec::new(),
    };
    let mut config = project(vec![module]);
    config.jar_pool = vec![
        dependency("/libs/jts.jar", "compile"),
        dependency("/libs/lucene-core.jar", "test"),
        dependency("/libs/mods/hppc.jar", "test"),
    ];
    vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let compilations = db.file_compilations().expect("compilations are recorded");
    let main = vlie_salsa::CompilationId {
        module: ":esql".into(),
        name: "main".into(),
    };
    assert_eq!(
        compilations.compilations(&db)[&main].archives.as_deref(),
        Some(
            &[
                PathBuf::from("/libs/lucene-core.jar"),
                PathBuf::from("/libs/mods/hppc.jar"),
                PathBuf::from("/libs/jts.jar"),
            ][..]
        )
    );
}

/// A synced Maven model claims the core module but leaves the nested
/// examples listed only in its inactive profile outside the build.
fn write_inactive_examples_model(root: &Path) {
    let write = |relative: &str, text: &str| {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "pom.xml",
        "<project><packaging>pom</packaging><modules><module>core</module></modules>\
         <profiles><profile><id>examples</id><modules><module>examples</module></modules>\
         </profile></profiles></project>",
    );
    write("core/pom.xml", "<project/>");
    write(
        "examples/pom.xml",
        "<project><packaging>pom</packaging><modules><module>first</module>\
         <module>second</module></modules></project>",
    );
    write("examples/first/pom.xml", "<project/>");
    write("examples/second/pom.xml", "<project/>");
    write(
        ".vlie/project.json",
        r#"{"version": 4, "build_system": "maven", "modules": [{
            "id": ":core", "path": "core",
            "compiler": {"kotlin_language_version": "2.0"},
            "source_roots": [
                {"path": "core/src/main/kotlin", "kind": "source", "language": "kotlin"},
                {"path": "core/src/test/kotlin", "kind": "test", "language": "kotlin"}
            ],
            "compilations": [
                {"name": "main", "source_roots": ["core/src/main/kotlin"], "scopes": ["compile"]},
                {"name": "test", "source_roots": ["core/src/test/kotlin"], "scopes": ["test"]}
            ]
        }]}"#,
    );
}

/// REQ-9760, REQ-5802: nested modules of an inactive Maven profile stay
/// indexed for navigation. Their same-named Kotlin classifiers cannot
/// produce errors or collide with a classifier in the default build.
/// Kotlinc 2.4.20 at language level 2.0 accepts the independent
/// main and test compilations, including the same-named Record classes,
/// and rejects each pair of colliding declarations compiled together.
#[test]
fn inactive_nested_kotlin_examples_do_not_redeclare_classifiers() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    write_inactive_examples_model(&root);

    let files = [
        (
            "core/src/main/kotlin/demo/Record.kt",
            "package demo\ndata class Record(val id: Int)",
            true,
        ),
        (
            "core/src/test/kotlin/demo/RecordTest.kt",
            "package demo\nclass RecordTest { fun value() = 0 }",
            true,
        ),
        (
            "core/src/test/kotlin/demo/Record.kt",
            "package demo\ndata class Record(val label: String)",
            true,
        ),
        (
            "examples/first/src/main/kotlin/demo/Record.kt",
            "package demo\ndata class Record(val title: String)",
            false,
        ),
        (
            "examples/second/src/main/kotlin/demo/Record.kt",
            "package demo\ndata class Record(val count: Long)",
            false,
        ),
        (
            "examples/first/src/test/kotlin/demo/RecordTest.kt",
            "package demo\nclass RecordTest { fun value() = 1 }",
            false,
        ),
        (
            "examples/second/src/test/kotlin/demo/RecordTest.kt",
            "package demo\nclass RecordTest { fun value() = 2 }",
            false,
        ),
    ];
    // Both pairs are genuine redeclarations within their own scope.
    // Only the default build's pair contributes errors to the report.
    let collisions = [
        (
            "core/src/main/kotlin/demo/First.kt",
            "package demo\nclass Collision",
            true,
        ),
        (
            "core/src/main/kotlin/demo/Second.kt",
            "package demo\nclass Collision(val number: Int)",
            true,
        ),
        (
            "examples/first/src/main/kotlin/demo/First.kt",
            "package demo\nclass DormantCollision",
            false,
        ),
        (
            "examples/first/src/main/kotlin/demo/Second.kt",
            "package demo\nclass DormantCollision(val number: Int)",
            false,
        ),
    ];
    for (relative, text, _) in files.into_iter().chain(collisions) {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, &root);
    assert!(
        report.model_warning.is_none(),
        "unexpected model warning: {:?}",
        report.model_warning
    );
    db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    let build = db.default_build().expect("default build recorded");
    for (path, _, built) in files {
        let id = vfs.lookup(&root.join(path)).expect("source indexed");
        assert_eq!(build.builds(&db, id), built, "{path}");
        let source = db.lookup_file(id).expect("source registered");
        let diagnostics = vlie_analysis::all_diagnostics(&db, source);
        assert!(
            !diagnostics.iter().any(|d| {
                d.kind == vlie_diagnostics::DiagnosticKind::KClassifierRedeclaration
                    || (!built && d.kind.default_severity() == vlie_diagnostics::Severity::Error)
            }),
            "{path}: {diagnostics:?}"
        );
    }
    for (path, _, built) in collisions {
        let id = vfs.lookup(&root.join(path)).expect("source indexed");
        let source = db.lookup_file(id).expect("source registered");
        assert_eq!(build.builds(&db, id), built, "{path}");
        let semantic = vlie_analysis::semantic_diagnostics(&db, source);
        assert!(
            semantic
                .iter()
                .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KClassifierRedeclaration),
            "{path}: {semantic:?}"
        );
        let diagnostics = vlie_analysis::all_diagnostics(&db, source);
        assert_eq!(
            diagnostics
                .iter()
                .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KClassifierRedeclaration),
            built,
            "{path}: {diagnostics:?}"
        );
        if !built {
            assert!(
                !diagnostics
                    .iter()
                    .any(|d| d.kind.default_severity() == vlie_diagnostics::Severity::Error),
                "{path}: {diagnostics:?}"
            );
        }
    }
}

/// The recorded Maven model is the external build tool's captured input.
/// No sync, compiler process, or source scan is needed to exercise these
/// workspace bootstrap decisions.
fn modular_maven_capture(root: &Path) -> PathBuf {
    write_java(
        root,
        "src/main/java/module-info.java",
        "module app { requires library; requires absent; }",
    );
    std::fs::create_dir_all(root.join("plain/src/main/java")).unwrap();
    let jar = root.join("library-1.0.jar");
    let mut archive = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
    archive
        .start_file("api/Type.class", zip::write::SimpleFileOptions::default())
        .unwrap();
    archive.finish().unwrap();

    let modules = [("app", "src/main/java"), ("plain", "plain/src/main/java")]
        .into_iter()
        .map(|(name, source)| {
            let mut module = module_with_roots(name, &[(source, false)], &[]);
            module
                .dependency_refs
                .push(vlie_project_model::DependencyRef {
                    index: 0,
                    scope: "compile".into(),
                });
            module
        })
        .collect();
    let mut config = project(modules);
    config.jar_pool.push(vlie_project_model::DependencyConfig {
        id: "g:library:1.0".into(),
        group: "g".into(),
        artifact: "library".into(),
        version: "1.0".into(),
        classifier: None,
        path: jar.to_string_lossy().into_owned(),
        source_path: None,
        scope: "compile".into(),
        direct: true,
    });
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        serde_json::to_vec(&config).unwrap(),
    )
    .unwrap();
    jar
}

/// REQ-6964: the captured model reaches the installed compiler options.
/// The same archive is kept off the module path for a nonmodular sibling.
#[test]
fn a_modular_maven_compilation_infers_its_module_path() {
    use vlie_salsa::{CompilationId, TestDb};
    use vlie_workspace::bootstrap::{
        WorkspaceInputs, install_workspace_inputs, model::resolve_synced_modules,
    };

    let tmp = tempfile::tempdir().unwrap();
    let jar = modular_maven_capture(tmp.path());
    let modules = resolve_synced_modules(tmp.path()).expect("captured Maven modules");
    let mut fixture = TestDb::new();
    let (_, app) = fixture.add_java("class Use {}");
    let (_, plain) = fixture.add_java("class Plain {}");
    let files = [(app, ":app"), (plain, ":plain")];
    install_workspace_inputs(
        fixture.db_mut(),
        &Vfs::new(),
        WorkspaceInputs {
            workspace_root: tmp.path(),
            workspace_descriptor: None,
            modules: &modules,
            file_ids: &[app, plain],
            keepers: Default::default(),
            overrides: Default::default(),
            default_versions: Default::default(),
            assignments: files
                .iter()
                .map(|(file, module)| (*file, (*module).into()))
                .collect(),
            module_dependencies: Default::default(),
            by_file: files
                .iter()
                .map(|(file, module)| {
                    (
                        *file,
                        CompilationId {
                            module: (*module).into(),
                            name: "main".into(),
                        },
                    )
                })
                .collect(),
            incomplete: Default::default(),
            unbuilt: Default::default(),
            placements: Default::default(),
            source_path_roots: Default::default(),
            on_source_path: Default::default(),
            captured: None,
        },
    );
    let db = fixture.db();
    assert!(db.compiler_options().is_some());
    assert_eq!(vlie_salsa::javac_options_of(db, app).module_path, [jar]);
    assert!(
        vlie_salsa::javac_options_of(db, plain)
            .module_path
            .is_empty()
    );
}

/// Classpath bootstrap accepts the captured Maven dependency, even when
/// two compilations read it, without warning or duplicating the archive.
#[test]
fn a_modular_maven_dependency_bootstraps_without_warnings() {
    let tmp = tempfile::tempdir().unwrap();
    let jar = modular_maven_capture(tmp.path());
    let mut db = VlieDatabase::new();
    let warnings = vlie_workspace::bootstrap_classpath(&mut db, tmp.path());
    assert!(warnings.is_empty(), "{warnings:?}");
    let classpath = db.classpath().expect("classpath installed");
    assert_eq!(
        classpath
            .jars(&db)
            .iter()
            .filter(|entry| entry.path == jar)
            .count(),
        1
    );
}
