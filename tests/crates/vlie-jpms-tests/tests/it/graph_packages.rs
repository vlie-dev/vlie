// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which module of the graph each source file's package belongs to.

use salsa::Setter;
use smol_str::SmolStr;
use std::collections::BTreeSet;
use vlie_core::Language;
use vlie_jpms::module_graph;
use vlie_salsa::TestDb;

use crate::graphs::{compilation_id, compile, depends, file_id};
use crate::project::Project;

/// The packages of each module, in the graph's order.
fn packages(db: &TestDb) -> Vec<(String, Vec<String>)> {
    module_graph(db.db())
        .modules
        .iter()
        .map(|m| {
            let packages = m.packages.iter().map(ToString::to_string).collect();
            (m.name.to_string(), packages)
        })
        .collect()
}

#[track_caller]
fn assert_packages(db: &TestDb, expected: &[(&str, &[&str])], case: &str) {
    let expected: Vec<_> = expected
        .iter()
        .map(|(name, packages)| {
            let packages = packages.iter().map(ToString::to_string).collect::<Vec<_>>();
            (name.to_string(), packages)
        })
        .collect();
    assert_eq!(packages(db), expected, "{case}");
}

/// REQ-2856: a file belongs to the module whose root directory is the
/// longest that holds it, by whole path segments; each package is listed
/// once, in the order the workspace first declares it.
#[test]
fn a_package_belongs_to_the_module_of_the_closest_root() {
    let project = Project::new(&[
        ("m/module-info.java", "module m {}\n"),
        ("m/nested/module-info.java", "module nested {}\n"),
        ("m/q/B.java", "package q;\nclass B {}\n"),
        ("m/p/A.java", "package p;\nclass A {}\n"),
        ("m/p/A2.java", "package p;\nclass A2 {}\n"),
        ("m/q/B2.java", "package q;\nclass B2 {}\n"),
        ("m/nested/r/s/C.java", "package r . /**/ s;\nclass C {}\n"),
        ("m/nested/p/A.java", "package p;\nclass A {}\n"),
        ("mm/x/X.java", "package x;\nclass X {}\n"),
        ("m.java", "package y;\nclass Y {}\n"),
        ("m/Default.java", "class Default {}\n"),
    ]);
    assert_packages(
        &project.db,
        &[("m", &["q", "p"]), ("nested", &["r.s", "p"])],
        "roots m and m/nested",
    );
}

/// Only Java sources a compilation compiles, at a known path, give a module
/// a package.
#[test]
fn a_file_no_module_compiles_gives_no_package() {
    let mut db = TestDb::new();
    db.add_file_at("m/module-info.java", "module m {}\n", Language::Java);
    db.add_file_at("m/k/K.kt", "package k\nclass K\n", Language::Kotlin);
    let text = "package p;\nclass A {}\n";
    let (_, on_path) = db.add_file_at("m/p/A.java", text, Language::Java);
    db.add_file_at("", "package q;\nclass B {}\n", Language::Java);
    let described = "package d;\nmodule second {}\n";
    db.add_file_at("m/d/module-info.java", described, Language::Java);
    db.seal_workspace();
    let only_m = |db: &TestDb| packages(db).swap_remove(0);
    assert_eq!(only_m(&db), ("m".to_string(), vec!["p".to_string()]));
    let paths = vlie_salsa::SourcePaths::new(
        db.db(),
        Default::default(),
        Some(vec![SmolStr::new("m")]),
        BTreeSet::from([on_path]),
    );
    db.db_mut().set_source_paths(paths);
    assert_eq!(
        only_m(&db),
        ("m".to_string(), vec![]),
        "a source path file is compiled by no compilation"
    );
}

const PACKAGE: &str = "package base;\nclass A {}\n";

/// A multi-release JAR's descriptor lives in an overlay compilation, so the
/// packages of the sources it overlays are its module's. A test compilation
/// patches instead, and another build module's descriptor overlays nothing.
#[test]
fn an_overlays_module_holds_the_packages_it_overlays() {
    let files = [
        ("lib/main/base/A.java", ":lib/main"),
        ("lib/main/base/B.java", ":lib/main"),
        ("lib/java11/module-info.java", ":lib/java11"),
        ("lib/java17/module-info.java", ":lib/java17"),
        ("lib/test/module-info.java", ":lib/test"),
        ("app/module-info.java", ":app/main"),
    ];
    let packages_when = |overlays: &[&str], tests: &[&str]| {
        let mut project = Project::new(&[
            ("lib/main/base/A.java", PACKAGE),
            ("lib/main/base/B.java", "package base;\nclass B {}\n"),
            ("lib/java11/module-info.java", "module eleven {}\n"),
            ("lib/java17/module-info.java", "module seventeen {}\n"),
            ("lib/test/module-info.java", "module tests {}\n"),
            ("app/module-info.java", "module app {}\n"),
        ]);
        let on_main = |id: &str| match overlays.contains(&id) {
            // A base named twice is one base.
            true => depends(&[":lib/main", ":lib/main"]),
            false => depends(&[]),
        };
        let table: Vec<_> = [
            ":lib/main",
            ":lib/java11",
            ":lib/java17",
            ":lib/test",
            ":app/main",
        ]
        .into_iter()
        .map(|id| (id, on_main(id)))
        .collect();
        compile(&mut project, &files, &table, tests);
        packages(&project.db)
            .into_iter()
            .filter(|(_, packages)| !packages.is_empty())
            .map(|(name, packages)| format!("{name}: {}", packages.join(" ")))
            .collect::<Vec<_>>()
    };
    let none: [String; 0] = [];
    assert_eq!(packages_when(&[], &[]), none, "nothing overlays main");
    assert_eq!(packages_when(&[":lib/java11"], &[]), ["eleven: base"]);
    assert_eq!(
        packages_when(&[":lib/java11", ":lib/java17"], &[]),
        ["eleven: base", "seventeen: base"]
    );
    assert_eq!(
        packages_when(&[":app/main"], &[]),
        none,
        "another build module"
    );
    assert_eq!(
        packages_when(&[":lib/test"], &[":lib/test"]),
        none,
        "tests patch"
    );
    assert_eq!(packages_when(&[":lib/test"], &[]), ["tests: base"]);
}

/// A model that names a compilation it doesn't describe leaves the
/// overlaid packages out and keeps the modules.
#[test]
fn a_compilation_the_model_omits_overlays_nothing() {
    let mut project = Project::new(&[
        ("main/base/A.java", PACKAGE),
        ("java11/module-info.java", "module m {}\n"),
        ("java11/own/O.java", "package own;\nclass O {}\n"),
    ]);
    let files = [
        ("main/base/A.java", ":lib/main"),
        ("java11/module-info.java", ":lib/java11"),
        ("java11/own/O.java", ":lib/java11"),
    ];
    compile(&mut project, &files, &[], &[]);
    assert_packages(&project.db, &[("m", &["own"])], "no compilation described");
}

/// A file moves to the module of the compilation that compiles it now, and
/// back to the one its path names when none does.
#[test]
fn a_reassigned_file_moves_its_package() {
    let mut project = Project::new(&[
        ("a/module-info.java", "module a {}\n"),
        ("b/module-info.java", "module b {}\n"),
        ("a/p/A.java", "package p;\nclass A {}\n"),
    ]);
    let table = compile(
        &mut project,
        &[
            ("a/module-info.java", ":a/main"),
            ("b/module-info.java", ":b/main"),
            ("a/p/A.java", ":a/main"),
        ],
        &[(":a/main", depends(&[])), (":b/main", depends(&[]))],
        &[],
    );
    let file = file_id(&project, "a/p/A.java");
    assert_packages(&project.db, &[("a", &["p"]), ("b", &[])], "compiled with a");
    let assigned = table.by_file(project.db.db()).clone();
    let mut moved = assigned.clone();
    moved.insert(file, compilation_id(":b/main"));
    table.set_by_file(project.db.db_mut()).to(moved);
    assert_packages(&project.db, &[("a", &[]), ("b", &["p"])], "compiled with b");
    let mut unknown = assigned;
    unknown.remove(&file);
    table.set_by_file(project.db.db_mut()).to(unknown);
    assert_packages(
        &project.db,
        &[("a", &["p"]), ("b", &[])],
        "compiled by none",
    );
}

/// The graph of one workspace is the same in every database, and follows
/// the order of its files.
#[test]
fn the_graph_follows_the_workspaces_file_order() {
    let sources: Vec<(String, String)> = (0..40)
        .flat_map(|n| {
            let module = n % 8;
            [
                (
                    format!("m{module}/r{n}/module-info.java"),
                    format!("module m{module} {{ requires x{n}; exports e{n}; }}\n"),
                ),
                (
                    format!("m{module}/r{n}/p/A.java"),
                    format!("package p{};\nclass A {{}}\n", n % 16),
                ),
            ]
        })
        .collect();
    let graph = |sources: &[(String, String)]| {
        let sources: Vec<_> = sources
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        module_graph(Project::new(&sources).db.db())
    };
    let first = graph(&sources);
    assert_eq!(first, graph(&sources));
    let names: Vec<_> = first.modules.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["m0", "m1", "m2", "m3", "m4", "m5", "m6", "m7"]);
    let m3 = &first.modules[3];
    let required: Vec<_> = m3.requires.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(required, ["x3", "x11", "x19", "x27", "x35"]);
    assert_eq!(m3.packages, ["p3", "p11"], "a package repeats across roots");

    let mut reversed = sources;
    reversed.reverse();
    let names: Vec<_> = graph(&reversed)
        .modules
        .iter()
        .map(|m| m.name.to_string())
        .collect();
    assert_eq!(names, ["m7", "m6", "m5", "m4", "m3", "m2", "m1", "m0"]);
}
