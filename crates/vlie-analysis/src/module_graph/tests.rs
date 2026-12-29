// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Module graph construction, resolution, and readability tests.

use std::collections::BTreeMap;
use std::path::PathBuf;

use vlie_common::{DiagnosticKind, Language};

use super::module_path::{path_modules, unnamed_module_resolved};
use super::*;

fn node(name: &str, requires: &[(&str, bool)]) -> ModuleNode {
    ModuleNode {
        name: SmolStr::new(name),
        file: FileId::new(0),
        requires: requires
            .iter()
            .map(|(n, transitive)| RequiresDir {
                name: SmolStr::new(n),
                transitive: *transitive,
            })
            .collect(),
        exports: Vec::new(),
        provides: Vec::new(),
        descriptors: Vec::new(),
        packages: Vec::new(),
        deprecation: None,
    }
}

/// REQ-6964: a qualified export names a module of a build module that
/// depends on the exporting one, which javac compiling the exporter
/// doesn't see, so J25034 reports it; with no edges stated, it is seen.
#[test]
fn a_dependent_build_modules_module_is_not_observable() {
    let not_found = |edges: bool| {
        let mut db = vlie_salsa::TestDb::new();
        let (core, core_id) = db.add_file_at(
            "core/module-info.java",
            "module core {\n    exports p to ext;\n}\n",
            Language::Java,
        );
        db.add_file_at(
            "core/p/A.java",
            "package p;\npublic class A {}\n",
            Language::Java,
        );
        let (_, ext_id) = db.add_file_at(
            "ext/module-info.java",
            "module ext {\n    requires core;\n}\n",
            Language::Java,
        );
        db.seal_workspace();
        let dependencies = if edges {
            std::collections::BTreeMap::from([
                (SmolStr::new(":core"), Vec::new()),
                (SmolStr::new(":ext"), vec![SmolStr::new(":core")]),
            ])
        } else {
            std::collections::BTreeMap::new()
        };
        let assignments = vlie_salsa::ModuleAssignments::new(
            db.db(),
            std::collections::BTreeMap::from([
                (core_id, SmolStr::new(":core")),
                (ext_id, SmolStr::new(":ext")),
            ]),
            dependencies,
        );
        db.db_mut().set_module_assignments(assignments);
        module_diagnostics(db.db(), core)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::QualifiedTargetModuleNotFound)
            .count()
    };
    assert_eq!(not_found(true), 1);
    assert_eq!(not_found(false), 0);
}

/// BUG-1019, REQ-6964: a sibling workspace module whose JPMS name comes
/// from a Maven plugin (`declared_modules`) rather than a compiled
/// `module-info.java` is observable along build dependency edges and
/// invisible to unrelated sibling modules.
#[test]
fn a_plugin_declared_sibling_module_is_observable_only_along_build_edges() {
    use salsa::Setter;

    let mut db = vlie_salsa::TestDb::new();
    let (consumer, consumer_id) = db.add_file_at(
        "consumer/module-info.java",
        "module consumer {\n    requires io.netty.buffer;\n}\n",
        Language::Java,
    );
    let (unrelated, unrelated_id) = db.add_file_at(
        "unrelated/module-info.java",
        "module unrelated {\n    requires io.netty.buffer;\n}\n",
        Language::Java,
    );
    let (_, buffer_id) = db.add_file_at(
        "buffer/io/netty/buffer/Buf.java",
        "package io.netty.buffer;\npublic class Buf {}\n",
        Language::Java,
    );
    db.seal_workspace();

    let assignments = vlie_salsa::ModuleAssignments::new(
        db.db(),
        std::collections::BTreeMap::from([
            (consumer_id, SmolStr::new(":consumer")),
            (unrelated_id, SmolStr::new(":unrelated")),
            (buffer_id, SmolStr::new(":buffer")),
        ]),
        std::collections::BTreeMap::from([
            (SmolStr::new(":consumer"), vec![SmolStr::new(":buffer")]),
            (SmolStr::new(":unrelated"), Vec::new()),
            (SmolStr::new(":buffer"), Vec::new()),
        ]),
    );
    assignments
        .set_declared_modules(db.db_mut())
        .to(std::collections::BTreeMap::from([(
            SmolStr::new(":buffer"),
            SmolStr::new("io.netty.buffer"),
        )]));
    db.db_mut().set_module_assignments(assignments);

    let missing = |sf| {
        module_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::ModuleNotFound)
            .count()
    };
    assert_eq!(missing(consumer), 0);
    assert_eq!(missing(unrelated), 1);
}

/// A file patched into `java.base` belongs to `java.base`, which reads
/// no other module, so its `package java.lang;` is no J25016, which the
/// same file in the unnamed module is.
#[test]
fn a_file_patched_into_a_module_belongs_to_it() {
    let Some(jdk) = vlie_gold::jdk_jar_entry() else {
        return;
    };
    let split_packages = |patched: bool| {
        let mut db = vlie_salsa::TestDb::new();
        let (sf, file_id) = db.add_file_at(
            "patch/java/lang/Object.java",
            "package java.lang;\nclass Object {}\n",
            Language::Java,
        );
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![jdk.clone()]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();
        if patched {
            let placement = vlie_salsa::ModulePlacement::Patch {
                name: SmolStr::new("java.base"),
            };
            let placements = vlie_salsa::ModulePlacements::new(
                db.db(),
                std::collections::BTreeMap::from([(file_id, placement)]),
            );
            vlie_salsa::Db::set_module_placements(db.db_mut(), placements);
        }
        module_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::PackageInOtherModule)
            .count()
    };
    assert_eq!(split_packages(false), 1);
    assert_eq!(split_packages(true), 0);
}

/// REQ-7913: of two archives that are both module `auto`, a compilation
/// reads the one its class view reads first, so `requires transitive
/// auto` names the explicit module its classpath lists and gives no
/// J25043, though the pool holds an automatic `auto` before it, as
/// jetty's holds `jakarta.servlet` 5 beside the 6 its ee10 modules read.
#[test]
fn a_required_archive_module_is_the_one_the_compilation_reads() {
    if vlie_gold::jdk_jar_entry().is_none() {
        return;
    }
    let fixture = "// ===== file: modulepath/auto/pa/A.java =====\n\
                   package pa;\npublic class A {}\n\
                   // ===== file: modulepath/explicit/module-info.java =====\n\
                   module auto { exports pa; }\n\
                   // ===== file: modulepath/explicit/pa/A.java =====\n\
                   package pa;\npublic class A {}\n";
    let files = vlie_common::split_multi_file_fixture(fixture, Language::Java);
    let jars = vlie_gold::module_path::build_jars(&files).unwrap();
    let explicit = jars
        .iter()
        .find(|jar| jar.path.ends_with("explicit.jar"))
        .unwrap()
        .path
        .clone();
    let transitive_automatic = |archives: Option<Vec<PathBuf>>| {
        let mut db = vlie_salsa::TestDb::new();
        let (sf, file_id) = db.add_file_at(
            "m/module-info.java",
            "module m { requires transitive auto; }\n",
            Language::Java,
        );
        let pool: Arc<[vlie_salsa::JarEntry]> = Arc::from(jars.clone());
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), pool);
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();
        if let Some(archives) = archives {
            let id = vlie_salsa::CompilationId {
                module: SmolStr::new(":m"),
                name: SmolStr::new("main"),
            };
            let compilation = vlie_salsa::Compilation {
                archives: Some(Arc::from(archives)),
                depends_on: Vec::new(),
                platform: None,
                patches: Default::default(),
                ..Default::default()
            };
            let compilations = vlie_salsa::FileCompilations::new(
                db.db(),
                std::collections::BTreeMap::from([(file_id, id.clone())]),
                std::collections::BTreeMap::from([(id, compilation)]),
            );
            vlie_salsa::Db::set_file_compilations(db.db_mut(), compilations);
        }
        module_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::RequiresTransitiveAutomaticModule)
            .count()
    };
    assert_eq!(
        transitive_automatic(None),
        1,
        "the pool's first is automatic"
    );
    assert_eq!(
        transitive_automatic(Some(vec![explicit])),
        0,
        "the compilation reads the explicit module first"
    );
}

/// Of two module-path archives that are both module `dup`, the unnamed
/// module follows the `requires` of the one first on the module path,
/// as javac's module finder takes the first module of each name, though
/// the classpath pool lists the other first.
#[test]
fn the_first_module_path_module_of_a_name_decides_its_requires() {
    if vlie_gold::jdk_jar_entry().is_none() {
        return;
    }
    let fixture = "// ===== file: modulepath/adep/module-info.java =====\n\
                   module adep {}\n\
                   // ===== file: modulepath/bdep/module-info.java =====\n\
                   module bdep {}\n\
                   // ===== file: modulepath/dupa/module-info.java =====\n\
                   module dup { requires adep; }\n\
                   // ===== file: modulepath/dupb/module-info.java =====\n\
                   module dup { requires bdep; }\n";
    let files = vlie_common::split_multi_file_fixture(fixture, Language::Java);
    let jars = vlie_gold::module_path::build_jars(&files).unwrap();
    let jar = |name: &str| {
        jars.iter()
            .find(|jar| jar.path.ends_with(format!("{name}.jar")))
            .unwrap_or_else(|| panic!("the archive {name}.jar"))
            .path
            .clone()
    };
    let mut db = vlie_salsa::TestDb::new();
    db.add_file_at("src/A.java", "class A {}\n", Language::Java);
    let pool: Arc<[vlie_salsa::JarEntry]> = Arc::from(jars.clone());
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), pool);
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let module_path = [jar("adep"), jar("bdep"), jar("dupb"), jar("dupa")];
    let path = path_modules(db.db(), &module_path);
    let graph = ModuleGraph {
        modules: Arc::default(),
        has_named_module: false,
        jdk_modules: Arc::default(),
    };
    let options = vlie_salsa::JavacOptions {
        add_modules: vec![SmolStr::new("dup")],
        ..Default::default()
    };
    let resolved =
        unnamed_module_resolved(&graph, &options, &path, vlie_common::JavaVersion::LATEST);
    assert!(resolved.contains("bdep"), "resolved: {resolved:?}");
    assert!(!resolved.contains("adep"), "resolved: {resolved:?}");
}

/// `--add-reads a=b` reads as one more plain `requires b` of `a`, as
/// javac appends it to `a`'s directives: `a` reads `b` and what `b`
/// requires transitively, and an `--add-reads` of a module `a` reads
/// gives `a` nothing.
#[test]
fn add_reads_reads_as_a_plain_requires_of_its_module() {
    let graph = ModuleGraph {
        modules: Arc::from([
            node("a", &[("m", false)]),
            node("b", &[("t", true), ("p", false)]),
            node("m", &[]),
            node("t", &[]),
            node("p", &[]),
            node("x", &[]),
        ]),
        has_named_module: true,
        jdk_modules: Arc::default(),
    };
    let options = vlie_salsa::JavacOptions {
        add_reads: vec![
            (SmolStr::new("a"), vec![SmolStr::new("b")]),
            (SmolStr::new("m"), vec![SmolStr::new("x")]),
        ],
        ..Default::default()
    };
    let direct = &graph.modules[0].requires;
    let reads = |to: &str| graph.reads_through("a", direct, to, Some(&options));
    assert!(!graph.reads_through("a", direct, "b", None));
    assert!(reads("b"));
    assert!(reads("t"), "b requires t transitively");
    assert!(!reads("p"), "b's plain requires gives a nothing");
    assert!(!reads("x"), "m's --add-reads gives a nothing");
}

/// `--add-reads a=ALL-UNNAMED` lets `a` read every resolved module, as javac 25
/// accepts `a` using an exported type of a module it doesn't require;
/// another module's `--add-reads` of it gives `a` nothing.
#[test]
fn add_reads_of_all_unnamed_reads_only_resolved_modules() {
    let graph = ModuleGraph {
        modules: Arc::from([node("a", &[]), node("b", &[]), node("c", &[])]),
        has_named_module: true,
        jdk_modules: Arc::from([JdkModule {
            name: "java.sql".into(),
            requires: Vec::new(),
            exports: Vec::new(),
            packages: vec!["java.sql".into()],
            deprecation: None,
            not_resolved_by_default: false,
        }]),
    };
    let direct = &graph.modules[0].requires;
    let mut all_unnamed = vlie_salsa::JavacOptions {
        add_reads: vec![(SmolStr::new("a"), vec![SmolStr::new("ALL-UNNAMED")])],
        ..Default::default()
    };
    assert!(graph.reads_through("a", direct, "b", Some(&all_unnamed)));
    assert!(graph.reads_through("a", direct, "c", Some(&all_unnamed)));
    assert!(!graph.reads_through("a", direct, "java.sql", Some(&all_unnamed)));
    all_unnamed.add_modules.push("java.sql".into());
    assert!(graph.reads_through("a", direct, "java.sql", Some(&all_unnamed)));
    let other = vlie_salsa::JavacOptions {
        add_reads: vec![(SmolStr::new("c"), vec![SmolStr::new("ALL-UNNAMED")])],
        ..Default::default()
    };
    assert!(!graph.reads_through("a", direct, "b", Some(&other)));
}

/// ADR-0410 outcome 1: JLS 7.7.1 readability over a cycle, a transitive
/// chain and a plain two-step chain.
#[test]
fn reads_follows_only_requires_transitive_past_the_first_edge() {
    let graph = ModuleGraph {
        modules: Arc::from([
            node("a", &[("b", false), ("t", false)]),
            node("b", &[("c", false)]),
            node("c", &[]),
            node("t", &[("u", true)]),
            node("u", &[("v", true)]),
            node("v", &[]),
            node("x", &[("y", false)]),
            node("y", &[("x", true)]),
        ]),
        has_named_module: true,
        jdk_modules: Arc::default(),
    };
    assert!(graph.reads("a", "a"));
    assert!(graph.reads("a", "java.base"));
    assert!(graph.reads("a", "b"));
    assert!(
        !graph.reads("a", "c"),
        "a plain requires doesn't carry b's reads"
    );
    assert!(graph.reads("a", "u"));
    assert!(graph.reads("a", "v"), "requires transitive chains");
    assert!(graph.reads("x", "x"));
    assert!(graph.reads("x", "y"));
    assert!(
        graph.reads("a", "unknown"),
        "a module with no descriptor is a missing fact"
    );
}

/// REQ-2805: a cycle of `requires transitive` edges past the first edge
/// ends the walk, which still finds every module the cycle carries and
/// none it doesn't reach.
#[test]
fn reads_terminates_on_a_transitive_cycle() {
    let graph = ModuleGraph {
        modules: Arc::from([
            node("a", &[("b", false)]),
            node("b", &[("c", true)]),
            node("c", &[("b", true)]),
            node("d", &[]),
        ]),
        has_named_module: true,
        jdk_modules: Arc::default(),
    };
    assert!(graph.reads("a", "b"));
    assert!(graph.reads("a", "c"), "b's transitive c is read through b");
    assert!(
        !graph.reads("a", "d"),
        "a module no edge reaches stays unread"
    );
    assert!(graph.reads("c", "b") && graph.reads("b", "c"));
}

/// REQ-2820: a file the change pipeline creates after the workspace
/// bootstrap belongs to the module a file of its logical path does when
/// the bootstrap interns it.
#[test]
fn a_file_created_later_belongs_to_the_module_a_bootstrap_file_does() {
    const DESCRIPTOR: &str = "m/module-info.java";
    const PATH: &str = "m/p/A.java";
    const TEXT: &str = "package p;\npublic class A {}\n";
    let owner_name = |db: &vlie_salsa::TestDb, file: SourceFile| {
        let graph = module_graph(db.db());
        graph
            .owner(db.db(), file)
            .map(|(module, _)| graph.modules[module].name.clone())
    };

    let mut bootstrap = vlie_salsa::TestDb::new();
    bootstrap.add_file_at(DESCRIPTOR, "module m {}\n", Language::Java);
    let (at_bootstrap, _) = bootstrap.add_file_at(PATH, TEXT, Language::Java);
    bootstrap.seal_workspace();

    let mut later = vlie_salsa::TestDb::new();
    later.add_file_at(DESCRIPTOR, "module m {}\n", Language::Java);
    later.seal_workspace();
    let file_id = FileId::new(1);
    later.apply_vfs_changes(&[vlie_salsa::VfsChange::Create {
        file_id,
        content: Arc::from(TEXT),
        language: Language::Java,
        path: SmolStr::new(PATH),
        durability: salsa::Durability::LOW,
        undecodable: None,
    }]);
    let created = later.db().lookup_file(file_id).unwrap();

    assert_eq!(
        owner_name(&bootstrap, at_bootstrap),
        Some(SmolStr::new("m"))
    );
    assert_eq!(
        owner_name(&later, created),
        owner_name(&bootstrap, at_bootstrap)
    );
}

/// REQ-9714: Java 8 compilations have no JPMS module encapsulation, so
/// unnamed-module references to `sun.nio.ch.DirectBuffer` emit zero
/// J04009/J04010/J04002/J04003/J04011 errors under `-source 8` while the
/// same file under Java 25 reports `J04010`.
#[test]
fn java_8_compilation_suppresses_unnamed_and_named_module_visibility() {
    let Some(jdk) = vlie_gold::jdk_jar_entry() else {
        vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let run = |java_version: u8| {
        let mut db = vlie_salsa::TestDb::new();
        let (sf, file_id) = db.add_file_at(
            "src/Use.java",
            "import sun.nio.ch.DirectBuffer;\n\
             import sun.nio.ch.*;\n\
             class Use {\n\
                 DirectBuffer b;\n\
                 Class<?> c = sun.nio.ch.DirectBuffer.class;\n\
             }\n",
            Language::Java,
        );
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
        db.db_mut().set_classpath(classpath);
        let versions = vlie_salsa::LanguageVersions::new(
            db.db(),
            BTreeMap::from([(
                file_id,
                vlie_common::TargetVersions {
                    java: vlie_common::JavaVersion(java_version),
                    ..Default::default()
                },
            )]),
            vlie_common::TargetVersions::default(),
        );
        db.db_mut().set_language_versions(versions);
        db.seal_workspace();
        module_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| {
                matches!(
                    d.kind,
                    DiagnosticKind::TypeNotVisibleAcrossModule
                        | DiagnosticKind::PackageNotVisible
                        | DiagnosticKind::PackageNotReadFromUnnamed
                        | DiagnosticKind::PackageNotExportedToUnnamed
                        | DiagnosticKind::MemberOfUnreadModule
                )
            })
            .map(|d| d.kind)
            .collect::<Vec<_>>()
    };

    assert!(
        run(8).is_empty(),
        "Java 8 must suppress JPMS visibility diagnostics"
    );
    let at_25 = run(25);
    assert_eq!(
        at_25.len(),
        3,
        "expected 3 J04010 sites at Java 25: {at_25:?}"
    );
    assert!(
        at_25
            .iter()
            .all(|&k| k == DiagnosticKind::PackageNotExportedToUnnamed)
    );
}

/// REQ-9784: in a workspace that declares named project modules with no
/// `--module-path`, an unattributed sibling file (outside every module's
/// root and with no `ModulePlacement`) is treated as a missing attribution
/// fact and reports no module visibility diagnostics.
#[test]
fn unattributed_file_in_named_module_workspace_preserves_missing_fact_rule() {
    let Some(jdk) = vlie_gold::jdk_jar_entry() else {
        vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let mut db = vlie_salsa::TestDb::new();
    db.add_file_at("mod_a/module-info.java", "module a {}\n", Language::Java);
    db.add_file_at(
        "mod_a/pa/A.java",
        "package pa;\npublic class A {}\n",
        Language::Java,
    );
    let (extra, _) = db.add_file_at(
        "extra/Use.java",
        "import sun.nio.ch.DirectBuffer;\n\
         import java.sql.Connection;\n\
         class Use { DirectBuffer b; Connection c; }\n",
        Language::Java,
    );
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let vis: Vec<_> = module_diagnostics(db.db(), extra)
        .iter()
        .filter(|d| {
            matches!(
                d.kind,
                DiagnosticKind::TypeNotVisibleAcrossModule
                    | DiagnosticKind::PackageNotVisible
                    | DiagnosticKind::PackageNotReadFromUnnamed
                    | DiagnosticKind::PackageNotExportedToUnnamed
                    | DiagnosticKind::MemberOfUnreadModule
            )
        })
        .cloned()
        .collect();
    assert!(
        vis.is_empty(),
        "unattributed sibling file must report no module visibility errors: {vis:?}"
    );
}

/// REQ-9784, REQ-9785: a file's own compilation and path decide its
/// module, not what the rest of the workspace declares. A file of a
/// recorded compilation that compiles no module is in the unnamed module
/// beside another compilation's named module, so its import of
/// `sun.nio.ch.DirectBuffer` is `J04010`; a file with no logical path is
/// of an unknown module even in a workspace that declares no module,
/// where the same file at a path is checked.
#[test]
fn a_files_own_compilation_and_path_decide_its_module() {
    let Some(jdk) = vlie_gold::jdk_jar_entry() else {
        vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    const USE: &str = "import sun.nio.ch.DirectBuffer;\nclass Use { DirectBuffer b; }\n";
    let not_exported = |db: &vlie_salsa::TestDb, file: SourceFile| {
        module_diagnostics(db.db(), file)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::PackageNotExportedToUnnamed)
            .count()
    };
    let with_jdk = |db: &mut vlie_salsa::TestDb| {
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();
    };

    let mut db = vlie_salsa::TestDb::new();
    let (_, descriptor_id) =
        db.add_file_at("lib/module-info.java", "module lib {}\n", Language::Java);
    let (app, app_id) = db.add_file_at("app/Use.java", USE, Language::Java);
    with_jdk(&mut db);
    let compilation = |module: &str| {
        (
            vlie_salsa::CompilationId {
                module: SmolStr::new(module),
                name: SmolStr::new("main"),
            },
            vlie_salsa::Compilation {
                archives: None,
                depends_on: Vec::new(),
                platform: None,
                patches: Default::default(),
                ..vlie_salsa::Compilation::default()
            },
        )
    };
    let (lib_compilation, app_compilation) = (compilation(":lib"), compilation(":app"));
    let compilations = vlie_salsa::FileCompilations::new(
        db.db(),
        BTreeMap::from([
            (descriptor_id, lib_compilation.0.clone()),
            (app_id, app_compilation.0.clone()),
        ]),
        BTreeMap::from([lib_compilation, app_compilation]),
    );
    vlie_salsa::Db::set_file_compilations(db.db_mut(), compilations);
    assert_eq!(
        not_exported(&db, app),
        1,
        "a class-path compilation beside a named module is the unnamed module's"
    );

    let at_path = |path: &str| {
        let mut db = vlie_salsa::TestDb::new();
        let (file, _) = db.add_file_at(path, USE, Language::Java);
        with_jdk(&mut db);
        not_exported(&db, file)
    };
    assert_eq!(at_path("src/Use.java"), 1, "a file at a path is checked");
    assert_eq!(at_path(""), 0, "a file with no logical path is unknown");
}

/// Files placed via `ModulePlacement::Patch { name }` belong to named
/// module `name`, not the unnamed module: a file patched into `java.base`
/// may access `sun.nio.ch.DirectBuffer` (same module) and reports `J04003`
/// (not `J04009`) when importing unread `java.sql.Connection`.
#[test]
fn patched_file_belongs_to_target_named_module_not_unnamed() {
    let Some(jdk) = vlie_gold::jdk_jar_entry() else {
        vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let mut db = vlie_salsa::TestDb::new();
    let (sf, file_id) = db.add_file_at(
        "patch/sun/nio/ch/Extra.java",
        "package sun.nio.ch;\n\
         import module java.sql;\n\
         import sun.nio.ch.DirectBuffer;\n\
         import java.sql.Connection;\n\
         class Extra { DirectBuffer b; Connection c; }\n",
        Language::Java,
    );
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
    db.db_mut().set_classpath(classpath);
    let placements = vlie_salsa::ModulePlacements::new(
        db.db(),
        BTreeMap::from([(
            file_id,
            vlie_salsa::ModulePlacement::Patch {
                name: SmolStr::new("java.base"),
            },
        )]),
    );
    vlie_salsa::Db::set_module_placements(db.db_mut(), placements);
    let versions = vlie_salsa::LanguageVersions::new(
        db.db(),
        BTreeMap::from([(
            file_id,
            vlie_common::TargetVersions {
                java: vlie_common::JavaVersion::V25,
                ..Default::default()
            },
        )]),
        vlie_common::TargetVersions::default(),
    );
    db.db_mut().set_language_versions(versions);
    db.seal_workspace();

    let kinds: Vec<_> = module_diagnostics(db.db(), sf)
        .iter()
        .map(|d| d.kind)
        .collect();
    assert_eq!(
        kinds,
        vec![
            DiagnosticKind::ImportModuleDoesNotRead,
            DiagnosticKind::PackageNotVisible,
        ],
        "patched java.base file must see sun.nio.ch and reject unread java.sql with J25012/J04003"
    );
}

/// javac's default roots for the unnamed module depend on the target
/// (`Modules.setupAllModules`, `Target.allApiModulesAreRoots`): from
/// Java 11 every system module exporting an API is a root; below it only
/// `java.se` and the API modules outside `java.*`, or every observable
/// system module when `java.se` isn't observable.
#[test]
fn unnamed_module_roots_follow_the_compilations_target() {
    let jdk = |name: &str, requires: &[&str], exports_api: bool| JdkModule {
        name: SmolStr::new(name),
        requires: requires
            .iter()
            .map(|r| RequiresDir {
                name: SmolStr::new(r),
                transitive: true,
            })
            .collect(),
        exports: exports_api
            .then(|| PackageDir {
                package: SmolStr::new(name),
                targets: Vec::new(),
            })
            .into_iter()
            .collect(),
        packages: vec![SmolStr::new(name)],
        deprecation: None,
        not_resolved_by_default: false,
    };
    let graph = |with_java_se: bool| ModuleGraph {
        modules: Arc::default(),
        has_named_module: false,
        jdk_modules: [
            jdk("java.base", &[], true),
            jdk("java.sql", &["java.base"], true),
            jdk("java.se", &["java.sql"], false),
            jdk("java.xml.bind", &[], true),
            jdk("jdk.httpserver", &[], true),
            jdk("jdk.internal.le", &[], false),
        ]
        .into_iter()
        .filter(|m| with_java_se || m.name != "java.se")
        .collect(),
    };
    let resolved = |with_java_se: bool, target: u8| {
        let mut names: Vec<SmolStr> = unnamed_module_resolved(
            &graph(with_java_se),
            &vlie_salsa::JavacOptions::default(),
            &ModulePath::default(),
            vlie_common::JavaVersion(target),
        )
        .into_iter()
        .collect();
        names.sort();
        names
    };

    assert_eq!(
        resolved(true, 10),
        ["java.base", "java.se", "java.sql", "jdk.httpserver"],
        "below 11, java.se and the non-java.* API modules are roots"
    );
    assert_eq!(
        resolved(true, 11),
        ["java.base", "java.sql", "java.xml.bind", "jdk.httpserver"],
        "from 11, every API module is a root, and java.se exports no API"
    );
    assert_eq!(
        resolved(false, 10),
        [
            "java.base",
            "java.sql",
            "java.xml.bind",
            "jdk.httpserver",
            "jdk.internal.le"
        ],
        "below 11 without java.se, every observable system module is a root"
    );
}
