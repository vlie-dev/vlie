// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Query reuse of the pure module graph (REQ-9422).
use crate::archives::{Archives, ModuleInfo};
use crate::graphs::{CHAIN, compilation_id, compile, edit, file_id, logged, repool};
use crate::project::Project;
use salsa::Setter;
use std::path::PathBuf;
use std::sync::Arc;
use vlie_jpms::projection::file_graph;
use vlie_jpms::{
    ModuleGraph, classpath_module_names, descriptor_modules, file_module, module_exists,
    module_graph, module_resolved,
};
use vlie_salsa::Compilation;

fn module(name: &str) -> ModuleInfo<'_> {
    ModuleInfo {
        name,
        ..ModuleInfo::default()
    }
}

/// A descriptor's facts are read once per edited descriptor, and trivia
/// changes none of them.
#[test]
fn an_edited_descriptor_is_the_only_one_read_again() {
    let (mut project, log) = logged(&CHAIN);
    let queries = ["descriptor_nodes", "source_modules", "module_graph"];
    let first = module_graph(project.db.db());
    assert_eq!(log.runs(queries), [5, 1, 1]);
    edit(
        &mut project,
        "b/module-info.java",
        "/** Docs. */\nmodule b {\n  // why\n  requires transitive c; exports pb;\n}\n",
    );
    let second = module_graph(project.db.db());
    assert_eq!(log.runs(queries), [1, 0, 0], "only trivia changed");
    assert!(Arc::ptr_eq(&first, &second));
    edit(
        &mut project,
        "b/module-info.java",
        "module b { requires c; }\n",
    );
    let third = module_graph(project.db.db());
    assert_eq!(log.runs(queries), [1, 1, 1]);
    assert!(first.reads("a", "c"));
    assert!(!third.reads("a", "c"), "c is no longer carried");
    assert!(third.reads("b", "c"));
}

/// The graph reads of a class only its package.
#[test]
fn a_class_edit_rebuilds_the_graph_only_when_its_package_changes() {
    let (mut project, log) = logged(&CHAIN);
    let queries = ["module_graph", "source_modules", "descriptor_nodes"];
    let packages = |project: &Project| {
        let graph = module_graph(project.db.db());
        let b = graph.modules.iter().find(|m| m.name == "b").unwrap();
        b.packages
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(packages(&project), ["pb"]);
    log.runs(queries);
    edit(
        &mut project,
        "b/pb/B.java",
        "package pb;\nimport pc.C;\npublic class B { C c; int f() { return 1; } }\n",
    );
    assert_eq!(packages(&project), ["pb"]);
    assert_eq!(log.runs(queries), [0, 0, 0]);
    edit(
        &mut project,
        "b/pb/B.java",
        "package pb.sub;\npublic class B {}\n",
    );
    assert_eq!(packages(&project), ["pb.sub"]);
    assert_eq!(log.runs(queries), [1, 0, 0]);
}

/// The list of descriptors follows their names and compilations, and no
/// package.
#[test]
fn the_descriptor_list_follows_names_and_compilations() {
    let (mut project, log) = logged(&CHAIN[..6]);
    let table = compile(
        &mut project,
        &[
            ("a/module-info.java", ":a/main"),
            ("b/module-info.java", ":b/main"),
        ],
        &[],
        &[],
    );
    let listed = |project: &Project| {
        descriptor_modules(project.db.db())
            .into_iter()
            .map(|(file, compilation, name)| {
                let compilation = compilation.map(|id| format!("{}/{}", id.module, id.name));
                (file, compilation.unwrap_or_default(), name.to_string())
            })
            .collect::<Vec<_>>()
    };
    let [a, b, c] = ["a", "b", "c"].map(|m| file_id(&project, &format!("{m}/module-info.java")));
    let row =
        |file, compilation: &str, name: &str| (file, compilation.to_string(), name.to_string());
    let expected = [
        row(a, ":a/main", "a"),
        row(b, ":b/main", "b"),
        row(c, "", "c"),
    ];
    assert_eq!(listed(&project), expected);
    log.runs([]);

    edit(&mut project, "b/pb/B.java", "package moved;\nclass B {}\n");
    edit(
        &mut project,
        "c/module-info.java",
        "/* c */ module c { exports pc; }\n",
    );
    assert_eq!(listed(&project), expected);
    assert_eq!(log.runs(["descriptor_modules"]), [0]);

    edit(&mut project, "c/module-info.java", "module renamed {}\n");
    let mut files = table.by_file(project.db.db()).clone();
    files.insert(b, compilation_id(":b/java11"));
    table.set_by_file(project.db.db_mut()).to(files);
    assert_eq!(
        listed(&project),
        [
            row(a, ":a/main", "a"),
            row(b, ":b/java11", "b"),
            row(c, "", "renamed")
        ]
    );
    assert_eq!(log.runs(["descriptor_modules"]), [1]);
}

/// The JDK's modules are converted once per archive: a source or library
/// edit keeps them, and another JDK gives its own.
#[test]
fn the_jdks_modules_are_read_again_only_for_another_jdk() {
    let base = |name| ModuleInfo {
        name,
        exports: &[("java.lang", &[])],
        ..ModuleInfo::default()
    };
    let mut old = Archives::new().jdk(&[(base("java.base"), &[]), (module("jdk.last"), &[])]);
    let new = Archives::new().jdk(&[(base("java.base"), &[]), (module("jdk.next"), &[])]);
    let library = Archives::new().jar("lib.jar", Some(module("lib")), &[]);
    old.include_sources(&new);
    old.include_sources(&library);
    let (old_pool, new_pool) = (old.entries.clone(), new.entries.clone());
    let (project, log) = logged(&CHAIN);
    let mut project = project.with_archives(old);
    let modules = |project: &Project| {
        let graph = module_graph(project.db.db());
        let names = graph.jdk_modules.iter().map(|m| m.name.to_string());
        names.collect::<Vec<_>>()
    };
    let queries = ["module_graph", "jdk_modules_for_archive"];
    assert_eq!(modules(&project), ["java.base", "jdk.last"]);
    assert_eq!(log.runs(queries), [1, 1]);
    edit(&mut project, "c/module-info.java", "module c {}\n");
    assert_eq!(modules(&project), ["java.base", "jdk.last"]);
    assert_eq!(log.runs(queries), [1, 0], "a source edit");
    repool(
        &mut project,
        old_pool.iter().chain(&library.entries).cloned().collect(),
    );
    assert_eq!(modules(&project), ["java.base", "jdk.last"]);
    assert_eq!(log.runs(["jdk_modules_for_archive"]), [0], "a library");
    repool(&mut project, new_pool);
    assert_eq!(modules(&project), ["java.base", "jdk.next"]);
    assert_eq!(log.runs(queries), [1, 1], "another JDK");
}

/// The names the class path gives are collected once for the pool and once
/// for each file whose compilation lists its archives, and follow either.
#[test]
fn the_class_paths_module_names_follow_the_pool_and_the_compilation() {
    let archives = Archives::new()
        .jar("one.jar", Some(module("one")), &[])
        .jar("two.jar", Some(module("two")), &[]);
    let (one, two) = (archives.path("one.jar"), archives.path("two.jar"));
    let pool = archives.entries.clone();
    let (project, log) = logged(&[("p/P.java", "class P {}\n"), ("q/Q.java", "class Q {}\n")]);
    let mut project = project.with_archives(archives);
    let reading = |path: &PathBuf| Compilation {
        archives: Some([path.clone()].into_iter().collect()),
        ..Compilation::default()
    };
    let table = compile(
        &mut project,
        &[("p/P.java", ":p/main")],
        &[(":p/main", reading(&one))],
        &[],
    );
    let sees = |project: &Project| {
        let db = project.db.db();
        let graph = module_graph(db);
        ["p/P.java", "q/Q.java"].map(|path| {
            ["one", "two"].map(|name| module_exists(db, &graph, project.file(path), name))
        })
    };
    let queries = ["compilation_module_names", "classpath_module_names"];
    assert_eq!(sees(&project), [[true, false], [true, true]]);
    assert_eq!(log.runs(queries), [2, 1]);

    edit(&mut project, "p/P.java", "class P { int x; }\n");
    assert_eq!(sees(&project), [[true, false], [true, true]]);
    assert_eq!(log.runs(queries), [0, 0], "a source edit");

    let compilations = [(compilation_id(":p/main"), reading(&two))];
    table
        .set_compilations(project.db.db_mut())
        .to(compilations.into_iter().collect());
    assert_eq!(sees(&project), [[false, true], [true, true]]);
    assert_eq!(
        log.runs(["classpath_module_names"]),
        [0],
        "another class path"
    );

    let only_one = pool.into_iter().filter(|entry| entry.path == one).collect();
    repool(&mut project, only_one);
    assert_eq!(sees(&project), [[false, false], [true, false]]);
    assert_eq!(log.runs(queries), [2, 1], "another pool");
    assert_eq!(classpath_module_names(project.db.db()).len(), 1);
}

/// Files of one module share one projection of the graph, whose start
/// modules each file reads from its own text and options.
#[test]
fn files_with_the_same_start_modules_share_one_projection() {
    let mut files = CHAIN.to_vec();
    files.push(("a/pa/Second.java", "package pa;\nclass Second {}\n"));
    let (mut project, log) = logged(&files);
    let queries = ["file_graph_seeds", "projected_graph"];
    let graphs = |project: &Project| {
        let db = project.db.db();
        ["a/pa/A.java", "a/pa/Second.java"].map(|path| file_graph(db, project.file(path)))
    };
    let [first, second] = graphs(&project);
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(log.runs(queries), [2, 1]);

    edit(
        &mut project,
        "a/pa/A.java",
        "package pa;\nclass A { void f() {} }\n",
    );
    let [edited, _] = graphs(&project);
    assert!(Arc::ptr_eq(&first, &edited));
    assert_eq!(log.runs(queries), [1, 0], "a class edit");

    edit(
        &mut project,
        "v/module-info.java",
        "module v { exports pv; }\n",
    );
    let [after, _] = graphs(&project);
    assert_eq!(*first, *after, "v is no module of a's");
    assert_eq!(log.runs(queries), [2, 1], "an unrelated descriptor");

    let mut project = project.javac(&["--add-reads", "a=v"]);
    let [widened, _] = graphs(&project);
    let exports = |graph: &ModuleGraph| {
        let v = graph.modules.iter().find(|m| m.name == "v").unwrap();
        v.exports.len()
    };
    assert_eq!((exports(&after), exports(&widened)), (0, 1));
    assert_eq!(log.runs(queries), [2, 1], "an added read");

    edit(&mut project, "v/module-info.java", "module v {}\n");
    let [narrowed, _] = graphs(&project);
    assert_eq!(exports(&narrowed), 0, "the added read follows v's edits");
}

/// The patched modules of a workspace are read once, whatever its sources
/// say, and again when a placement changes.
#[test]
fn a_compilations_patched_module_follows_the_placements_alone() {
    let (project, log) = logged(&[
        ("patch/p/A.java", "package p;\nclass A {}\n"),
        ("patch/p/B.java", "package p;\nclass B {}\n"),
    ]);
    let patch = |name: &str| vlie_salsa::ModulePlacement::Patch { name: name.into() };
    let mut project = project.placed(vec![("patch/p/A.java", patch("m"))]);
    let beside = |project: &Project| {
        file_module(project.db.db(), project.file("patch/p/B.java")).map(|m| m.to_string())
    };
    assert_eq!(beside(&project).as_deref(), Some("m"));
    assert_eq!(log.runs(["compilation_patches"]), [1]);
    edit(
        &mut project,
        "patch/p/A.java",
        "package q;\nclass A { int x; }\n",
    );
    assert_eq!(beside(&project).as_deref(), Some("m"));
    assert_eq!(log.runs(["compilation_patches"]), [0]);
    let a = file_id(&project, "patch/p/A.java");
    let placements = project.db.db().module_placements().unwrap();
    for name in ["n", "o"] {
        placements
            .set_by_file(project.db.db_mut())
            .to([(a, patch(name))].into_iter().collect());
        assert_eq!(beside(&project).as_deref(), Some(name));
        assert_eq!(log.runs(["compilation_patches"]), [1]);
    }
}

/// A Javadoc module lookup reuses the set for its file across names and
/// body edits. The descriptor and compilation assignment determine that set.
#[test]
fn resolved_module_queries_follow_the_compilation() {
    const FILE: &str = "generated/A.java";
    const DESCRIPTOR: &str = "m/module-info.java";
    let (project, log) = logged(&[(DESCRIPTOR, "module m {}\n"), (FILE, "class A {}\n")]);
    let mut project = project.with_archives(Archives::new().standard_jdk());
    let table = compile(
        &mut project,
        &[(DESCRIPTOR, ":m/main"), (FILE, ":m/main")],
        &[
            (":m/main", Compilation::default()),
            (":free/main", Compilation::default()),
        ],
        &[],
    );
    let resolved = |project: &Project| {
        let db = project.db.db();
        let file = project.file(FILE);
        ["java.sql", "java.logging"].map(|name| module_resolved(db, file, name))
    };
    let query = ["resolved_modules"];
    assert_eq!(resolved(&project), [false, false]);
    assert_eq!(log.runs(query), [1], "both names share the resolution");
    assert_eq!(resolved(&project), [false, false]);
    assert_eq!(log.runs(query), [0], "warm");

    edit(&mut project, FILE, "class A { int f() { return 1; } }\n");
    assert_eq!(resolved(&project), [false, false]);
    assert_eq!(log.runs(query), [0], "a body edit");

    edit(
        &mut project,
        DESCRIPTOR,
        "module m { requires java.logging; }\n",
    );
    assert_eq!(resolved(&project), [false, true]);
    assert_eq!(log.runs(query), [1], "a descriptor edit");

    let file = file_id(&project, FILE);
    let mut files = table.by_file(project.db.db()).clone();
    files.insert(file, compilation_id(":free/main"));
    table.set_by_file(project.db.db_mut()).to(files);
    assert_eq!(resolved(&project), [true, true]);
    assert_eq!(log.runs(query), [1], "moving to the unnamed compilation");
}
