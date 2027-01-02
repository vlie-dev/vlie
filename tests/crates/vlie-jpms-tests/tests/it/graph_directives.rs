// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What each `module-info.java` contributes to the module graph, and how
//! several descriptors of one module merge.

use smol_str::SmolStr;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use vlie_core::Language;
use vlie_jpms::{
    Deprecation, ModuleGraph, ModuleNode, PackageDir, ProvidesDir, RequiresDir, descriptor_modules,
    graph_with_jdk, module_graph,
};
use vlie_library_index::jdk_module_archive_for_platform;
use vlie_salsa::{ClasspathInput, PlatformArchive, SourcePaths, TestDb};

use crate::archives::{Archives, ClassFile, ModuleInfo};
use crate::graphs::{compile, depends, file_id};
use crate::project::Project;

fn requires(name: &str, transitive: bool) -> RequiresDir {
    RequiresDir {
        name: SmolStr::new(name),
        transitive,
    }
}

fn package(name: &str, targets: &[&str]) -> PackageDir {
    PackageDir {
        package: SmolStr::new(name),
        targets: targets.iter().map(SmolStr::new).collect(),
    }
}

fn provides(service: &str, impls: &[&str]) -> ProvidesDir {
    ProvidesDir {
        service: SmolStr::new(service),
        impls: impls.iter().map(SmolStr::new).collect(),
    }
}

fn module<'a>(graph: &'a ModuleGraph, name: &str) -> &'a ModuleNode {
    graph
        .modules
        .iter()
        .find(|module| module.name == name)
        .unwrap_or_else(|| panic!("no module {name}"))
}

#[test]
fn a_descriptor_gives_its_module_every_directive_in_order() {
    let source = "open module org.acme.app {\n\
                  requires java.sql;\n\
                  requires transitive org.lib;\n\
                  requires static tools;\n\
                  requires static transitive both;\n\
                  exports org.acme;\n\
                  exports org.acme.spi to b, c.d;\n\
                  opens org.acme.hidden;\n\
                  uses org.acme.S;\n\
                  provides org.acme.S with org.acme.A, org.acme.B;\n}\n";
    let project = Project::new(&[("p/app/module-info.java", source)]);
    let graph = module_graph(project.db.db());
    let node = module(&graph, "org.acme.app");
    let requires = vec![
        requires("java.sql", false),
        requires("org.lib", true),
        requires("tools", false),
        requires("both", true),
    ];
    let exports = vec![
        package("org.acme", &[]),
        package("org.acme.spi", &["b", "c.d"]),
    ];
    assert!(graph.has_named_module);
    assert_eq!(node.requires, requires);
    assert_eq!(node.exports, exports, "opens gives no export");
    assert_eq!(
        node.provides,
        [provides("org.acme.S", &["org.acme.A", "org.acme.B"])]
    );
    assert_eq!(node.deprecation, None);
    assert_eq!(node.file, file_id(&project, "p/app/module-info.java"));
    let [descriptor] = node.descriptors.as_slice() else {
        panic!("one descriptor: {:?}", node.descriptors);
    };
    assert_eq!(descriptor.file, node.file);
    assert_eq!(descriptor.root_dir, "p/app");
    assert_eq!(descriptor.compilation, None);
    assert!(!descriptor.test);
    assert_eq!(descriptor.requires, requires);
    assert_eq!(descriptor.exports, exports);
}

/// JLS 9.6.4.6: only `@Deprecated` deprecates, and only its `forRemoval =
/// true` element for removal.
#[test]
fn a_modules_deprecation_is_what_its_annotations_state() {
    let (plain, removal) = (Deprecation::Deprecated, Deprecation::ForRemoval);
    for (annotations, expected) in [
        ("", None),
        ("@Deprecated", Some(plain)),
        ("@Deprecated()", Some(plain)),
        ("@java.lang.Deprecated", Some(plain)),
        ("@Deprecated(since = \"9\")", Some(plain)),
        ("@Deprecated(forRemoval = false)", Some(plain)),
        ("@Deprecated(since = \"forRemoval = true\")", Some(plain)),
        ("@Deprecated(forRemoval = true)", Some(removal)),
        (
            "@Deprecated(since = \"9\", forRemoval /**/ = true)",
            Some(removal),
        ),
        ("@java.lang.Deprecated(forRemoval=true)", Some(removal)),
        ("@Deprecated @Deprecated(forRemoval = true)", Some(removal)),
        ("@Deprecated(forRemoval = true) @Deprecated", Some(removal)),
        ("@SuppressWarnings(\"Deprecated\")", None),
        ("@Marks(Deprecated.class)", None),
    ] {
        let source = format!("{annotations} module m {{}}\n");
        let project = Project::new(&[("m/module-info.java", &source)]);
        let graph = module_graph(project.db.db());
        assert_eq!(module(&graph, "m").deprecation, expected, "{annotations}");
    }
}

/// An edit in progress keeps the directives it doesn't break.
#[test]
fn a_malformed_descriptor_keeps_the_directives_it_states() {
    let a = || vec![requires("a", false)];
    for (source, modules) in [
        ("", vec![]),
        ("// module m {}\n", vec![]),
        ("package p;\n", vec![]),
        ("class A {}\n", vec![]),
        (
            "import java.util.*;\nmodule m { requires a; }\n",
            vec![("m", a())],
        ),
        ("module m { requires a;\n", vec![("m", a())]),
        ("module m { requires a; requires ; }\n", vec![("m", a())]),
        // `transitive` before `;` is the module's name (JLS 3.9).
        (
            "module m { requires a; requires transitive ; }\n",
            vec![(
                "m",
                vec![requires("a", false), requires("transitive", false)],
            )],
        ),
        (
            "module m { requires a; exports ; provides ; }\n",
            vec![("m", a())],
        ),
        ("module m { requires a; ; ; }\n", vec![("m", a())]),
        (
            "module a { requires a; }\nmodule b {}\n",
            vec![("a", a()), ("b", vec![])],
        ),
    ] {
        let project = Project::new(&[("m/module-info.java", source)]);
        let graph = module_graph(project.db.db());
        let found: Vec<_> = graph
            .modules
            .iter()
            .map(|m| (m.name.as_str(), m.requires.clone()))
            .collect();
        assert_eq!(found, modules, "{source}");
        assert_eq!(graph.has_named_module, !modules.is_empty(), "{source}");
        for node in graph.modules.iter() {
            assert!(node.exports.is_empty(), "{source}: {:?}", node.exports);
            assert!(node.provides.is_empty(), "{source}: {:?}", node.provides);
        }
    }
}

/// A descriptor repeating a directive states it twice, which the checks of
/// that descriptor report; no other module reads the module differently.
#[test]
fn a_repeated_directive_stays_in_its_own_descriptor() {
    let source = "module m { requires a; requires a; exports p; exports p; }\n";
    let project = Project::new(&[("m/module-info.java", source)]);
    let graph = module_graph(project.db.db());
    let node = module(&graph, "m");
    assert_eq!(node.descriptors[0].requires, vec![requires("a", false); 2]);
    assert_eq!(node.descriptors[0].exports, vec![package("p", &[]); 2]);
}

/// JLS 7.7: two descriptors of one name describe one module, whose readers
/// see each directive once, in the order the workspace lists them.
#[test]
fn descriptors_of_one_name_merge_into_one_module() {
    let project = Project::new(&[
        (
            "one/module-info.java",
            "module m { requires a; exports p; provides S with A; }\n",
        ),
        ("other/module-info.java", "module other {}\n"),
        (
            "two/module-info.java",
            "@Deprecated module m { requires a; requires transitive a; requires b;\n\
             exports p; exports p to x; provides S with A; provides S with B; }\n",
        ),
        (
            "three/module-info.java",
            "@Deprecated(forRemoval = true) module m {}\n",
        ),
    ]);
    let graph = module_graph(project.db.db());
    let names: Vec<_> = graph.modules.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["m", "other"]);
    let node = module(&graph, "m");
    assert_eq!(
        node.requires,
        [
            requires("a", false),
            requires("a", true),
            requires("b", false)
        ]
    );
    assert_eq!(node.exports, [package("p", &[]), package("p", &["x"])]);
    assert_eq!(
        node.provides,
        [provides("S", &["A"]), provides("S", &["B"])]
    );
    assert_eq!(
        node.deprecation,
        Some(Deprecation::Deprecated),
        "the first descriptor that is deprecated says how"
    );
    assert_eq!(node.file, file_id(&project, "one/module-info.java"));
    let roots: Vec<_> = node
        .descriptors
        .iter()
        .map(|d| (d.root_dir.as_str(), d.requires.len(), d.exports.len()))
        .collect();
    assert_eq!(roots, [("one", 1, 1), ("two", 3, 2), ("three", 0, 0)]);
}

/// REQ-2856: of one root that one compilation compiles, a second descriptor
/// is the same one; of another compilation it is its own.
#[test]
fn a_descriptor_is_told_apart_by_its_root_and_its_compilation() {
    let mut db = TestDb::new();
    let text = "module m { requires a; }\n";
    let files = [0, 1, 2].map(|_| db.add_file_at("m/module-info.java", text, Language::Java).1);
    db.seal_workspace();
    let roots = |db: &TestDb| -> Vec<Option<SmolStr>> {
        let graph = module_graph(db.db());
        assert_eq!(graph.modules.len(), 1);
        assert_eq!(graph.modules[0].requires.len(), 1);
        graph.modules[0]
            .descriptors
            .iter()
            .map(|d| d.compilation.as_ref().map(|c| c.name.clone()))
            .collect()
    };
    assert_eq!(roots(&db), [None]);
    let ids = ["main", "jdk11", "main"].map(|name| vlie_salsa::CompilationId {
        module: SmolStr::new(":m"),
        name: SmolStr::new(name),
    });
    let by_file = files.into_iter().zip(ids).collect();
    let table = vlie_salsa::FileCompilations::new(db.db(), by_file, BTreeMap::new());
    db.db_mut().set_file_compilations(table);
    assert_eq!(
        roots(&db),
        [Some(SmolStr::new("main")), Some(SmolStr::new("jdk11"))]
    );
}

/// REQ-2856: the root of a descriptor is its directory, whatever holds it.
#[test]
fn a_descriptors_root_is_its_directory() {
    for (path, root) in [
        ("module-info.java", ""),
        ("m/module-info.java", "m"),
        ("/abs/src/main/java/module-info.java", "/abs/src/main/java"),
    ] {
        let project = Project::new(&[(path, "module m {}\n")]);
        let graph = module_graph(project.db.db());
        assert_eq!(graph.modules[0].descriptors[0].root_dir, root, "{path}");
    }
}

/// Only a compiled Java `module-info.java` declares a module of the
/// workspace: no Kotlin file, no file of another name and none that lies
/// only on a source path.
#[test]
fn only_a_compiled_module_info_declares_a_module() {
    let declared = |path: &str, language: Language, source_path: bool| {
        let mut db = TestDb::new();
        let (_, file) = db.add_file_at(path, "module m {}\n", language);
        db.seal_workspace();
        if source_path {
            let paths = SourcePaths::new(
                db.db(),
                BTreeMap::new(),
                Some(vec![SmolStr::new("m")]),
                BTreeSet::from([file]),
            );
            db.db_mut().set_source_paths(paths);
        }
        let graph = module_graph(db.db());
        assert_eq!(graph.has_named_module, graph.modules.len() == 1);
        let listed = descriptor_modules(db.db());
        assert_eq!(graph.has_named_module, !listed.is_empty(), "{path}");
        graph.has_named_module
    };
    assert!(declared("m/module-info.java", Language::Java, false));
    for (path, language, source_path) in [
        ("m/module-info.java", Language::Java, true),
        ("m/module-info.java", Language::Kotlin, false),
        ("m/Module.java", Language::Java, false),
        ("m/my-module-info.java", Language::Java, false),
        ("m/module-info.java/A.java", Language::Java, false),
    ] {
        assert!(
            !declared(path, language, source_path),
            "{path} as {language:?}, on a source path: {source_path}"
        );
    }
}

/// A workspace that isn't loaded yet, or holds no file, has no module.
#[test]
fn an_empty_workspace_has_an_empty_graph() {
    let mut db = TestDb::new();
    assert_eq!(*module_graph(db.db()), ModuleGraph::default());
    assert_eq!(descriptor_modules(db.db()), []);
    db.seal_workspace();
    assert_eq!(*module_graph(db.db()), ModuleGraph::default());
    assert_eq!(descriptor_modules(db.db()), []);
}

/// Each descriptor is listed with its module and the compilation that
/// compiles it, a test's too, which the module's own directives leave out.
#[test]
fn every_descriptor_is_listed_with_its_compilation() {
    let mut project = Project::new(&[
        ("b/module-info.java", "module b {}\n"),
        ("a/test/module-info.java", "module a { requires b; }\n"),
        ("a/main/module-info.java", "module a {}\n"),
    ]);
    compile(
        &mut project,
        &[
            ("a/main/module-info.java", ":a/main"),
            ("a/test/module-info.java", ":a/test"),
        ],
        &[
            (":a/main", depends(&[])),
            (":a/test", depends(&[":a/main"])),
        ],
        &[":a/test"],
    );
    let listed: Vec<_> = descriptor_modules(project.db.db())
        .into_iter()
        .map(|(file, compilation, name)| {
            let compilation = compilation.map(|c| format!("{}/{}", c.module, c.name));
            (file, compilation, name)
        })
        .collect();
    let row = |path: &str, compilation: Option<&str>, name: &str| {
        (
            file_id(&project, path),
            compilation.map(str::to_string),
            SmolStr::new(name),
        )
    };
    assert_eq!(
        listed,
        [
            row("b/module-info.java", None, "b"),
            row("a/main/module-info.java", Some(":a/main"), "a"),
            row("a/test/module-info.java", Some(":a/test"), "a"),
        ]
    );
}

/// The facts a JDK's `module-info` classes state reach the graph, and a
/// compilation with another platform reads that one's beside the same
/// workspace modules.
#[test]
fn a_compilations_platform_gives_the_jdk_modules_beside_shared_sources() {
    let first = ModuleInfo {
        name: "java.base",
        exports: &[("java.lang", &[]), ("sun.misc", &["jdk.unsupported", "x"])],
        ..ModuleInfo::default()
    };
    let old = ModuleInfo {
        name: "java.corba",
        requires: &[("java.base", false), ("java.desktop", true)],
        deprecated: Some(true),
        ..ModuleInfo::default()
    };
    let classes = [
        ClassFile::class("java/lang/Object"),
        ClassFile::class("jdk/internal/Hidden"),
    ];
    let mut default = Archives::new().jdk(&[(first, &classes), (old, &[])]);
    let other = Archives::new().jdk(&[(
        ModuleInfo {
            name: "java.other",
            deprecated: Some(false),
            ..ModuleInfo::default()
        },
        &[],
    )]);
    let other_entry = other.entries[0].clone();
    let mut project = Project::new(&[("m/module-info.java", "module m {}\n")]);
    default.include_sources(&other);
    default.install(project.db.db_mut());
    let pool = Arc::from([default.entries[0].clone(), other_entry.clone()]);
    let classpath = ClasspathInput::new(project.db.db(), pool);
    project.db.db_mut().set_classpath(classpath);
    let db = project.db.db();

    let graph = module_graph(db);
    let base = graph.jdk_module("java.base").unwrap();
    assert_eq!(
        base.exports,
        [
            package("java.lang", &[]),
            package("sun.misc", &["jdk.unsupported", "x"])
        ]
    );
    assert_eq!(base.packages, ["java.lang", "jdk.internal"]);
    assert_eq!(base.deprecation, None);
    assert!(!base.not_resolved_by_default);
    let corba = graph.jdk_module("java.corba").unwrap();
    assert_eq!(
        corba.requires,
        [requires("java.base", false), requires("java.desktop", true)]
    );
    assert_eq!(corba.deprecation, Some(Deprecation::ForRemoval));
    let holder = |package: &str| {
        graph
            .jdk_module_of_package(package)
            .map(|m| m.name.as_str())
    };
    assert_eq!(holder("jdk.internal"), Some("java.base"));
    assert_eq!(holder("jdk"), None, "a parent of a package holds nothing");

    let archive = |entry: &vlie_salsa::JarEntry| {
        let platform = PlatformArchive {
            path: entry.path.clone(),
            release: entry.release,
        };
        jdk_module_archive_for_platform(db, &platform, None)
    };
    let same = graph_with_jdk(db, archive(&default.entries[0]));
    assert!(Arc::ptr_eq(&same, &graph), "the default JDK is the graph's");
    let moved = graph_with_jdk(db, archive(&other_entry));
    assert!(Arc::ptr_eq(&moved.modules, &graph.modules));
    assert!(moved.has_named_module);
    let names: Vec<_> = moved.jdk_modules.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["java.other"]);
    assert_eq!(
        moved.jdk_modules[0].deprecation,
        Some(Deprecation::Deprecated)
    );
    let without = graph_with_jdk(db, None);
    assert!(Arc::ptr_eq(&without.modules, &graph.modules));
    assert!(without.jdk_modules.is_empty(), "no JDK, no JDK module");
}
