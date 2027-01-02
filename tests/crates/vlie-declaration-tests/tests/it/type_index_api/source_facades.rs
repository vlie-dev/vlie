// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class each Kotlin file's top-level functions and properties compile
//! into, and the files kotlinc joins into one.

use vlie_workspace_type_index::{
    source_facade, source_facade_name, source_facade_parts_for_file, source_files_for_facade,
};

use super::{Workspace, origin};

/// The positions of the files joined with the one at `at`.
fn parts(workspace: &Workspace, at: usize, package: &str, name: &str) -> Option<Vec<u32>> {
    let db = workspace.db.db();
    let parts = source_facade_parts_for_file(db, workspace.file(at), package, name)?;
    Some(parts.iter().map(|part| origin(db, *part).0).collect())
}

/// kotlinc names the class after the file, with its first letter raised and
/// `Kt` added, or as `@file:JvmName` says, and writes none for a file
/// without a function or a property.
#[test]
fn a_file_with_members_has_a_facade_class() {
    let cases = [
        ("src/box.kt", "package p\nfun f() {}", Some("p.BoxKt")),
        ("Box.kt", "val x = 1", Some("BoxKt")),
        (
            "Ext.kt",
            "package p\nprivate fun Int.f() {}",
            Some("p.ExtKt"),
        ),
        (
            "N.kt",
            "@file:JvmName(\"Api\")\npackage p\nvar x = 1",
            Some("p.Api"),
        ),
        ("a-b.kt", "package p\nfun f() {}", Some("p.A_bKt")),
        ("C.kt", "package p\nclass C { fun f() {} }", None),
        ("T.kt", "package p\ntypealias T = Int", None),
        ("N2.kt", "@file:JvmName(\"Api\")\npackage p", None),
        ("S.kts", "fun f() {}", None),
        ("J.java", "package p; class J { void f() {} }", None),
    ];
    let files = cases.map(|(path, text, _)| ("", path, text));
    let mut workspace = Workspace::of(&files);
    workspace.seal();
    let db = workspace.db.db();
    for ((path, _, expected), source) in cases.iter().zip(&workspace.sources) {
        let facade = source_facade(db, *source).map(|id| origin(db, id));
        let own = source.file_id(db).index();
        assert_eq!(facade, expected.map(|name| (own, name.into())), "{path}");
        let name = source_facade_name(db, *source);
        let simple = expected.map(|name| name.rsplit('.').next().unwrap());
        assert_eq!(name.as_deref(), simple, "{path}");
    }
}

/// Only files that all carry `@file:JvmMultifileClass` join, within one
/// package, name and compilation, in path order.
#[test]
fn the_parts_of_a_multifile_class_are_joined() {
    const PART: &str = "@file:JvmMultifileClass\n";
    let text = |annotation: &str, name: &str, package: &str| {
        format!("{annotation}@file:JvmName(\"{name}\")\npackage {package}\nfun f() {{}}")
    };
    let part = text(PART, "Api", "p");
    let plain = text("", "Api", "p");
    let other_name = text(PART, "Other", "p");
    let other_package = text(PART, "Api", "q");
    let mut workspace = Workspace::of(&[
        ("a/main", "src/c.kt", &part),
        ("a/main", "src/a.kt", &part),
        ("a/main", "src/b.kt", &part),
        ("a/main", "src/0.kt", &plain),
        ("a/main", "src/d.kt", &plain),
        ("a/test", "src/t.kt", &part),
        ("b/main", "src/m.kt", &part),
        ("a", "src/x.kt", &part),
        ("a/main", "src/e.kt", &other_name),
        ("a/main", "src/f.kt", &other_package),
    ]);
    workspace.seal();
    for at in [0, 1, 2] {
        assert_eq!(parts(&workspace, at, "p", "Api"), Some(vec![1, 2, 0]));
    }
    for at in 3..8 {
        assert_eq!(parts(&workspace, at, "p", "Api"), Some(vec![at as u32]));
    }
    assert_eq!(parts(&workspace, 8, "p", "Other"), Some(vec![8]));
    assert_eq!(parts(&workspace, 9, "q", "Api"), Some(vec![9]));
    for (at, package, name) in [
        (0, "p", "Other"),
        (0, "q", "Api"),
        (0, "p", "Zzz"),
        (0, "", "Api"),
        (9, "p", "Api"),
    ] {
        assert_eq!(
            parts(&workspace, at, package, name),
            None,
            "{package}.{name}"
        );
    }
}

/// A file is listed under its class's name whether or not it has a member
/// yet, because a name that is looked up may be about to get one.
#[test]
fn files_are_listed_by_the_class_they_would_have() {
    let mut workspace = Workspace::of(&[
        ("b", "b/Util.kt", "package p\nfun f() {}"),
        ("a", "a/Util.kt", "package p\nclass Nothing"),
        ("a", "a/more/Util.kt", "package p\nval x = 1"),
        ("a", "a/Utils.kt", "package p\nfun f() {}"),
        ("a", "a/q/Util.kt", "package p.q\nfun f() {}"),
        ("a", "a/Util.java", "package p; class UtilKt {}"),
        ("b", "b/N.kt", "@file:JvmName(\"UtilKt\")\npackage p"),
        ("b", "b/Root.kt", ""),
    ]);
    workspace.seal();
    let db = workspace.db.db();
    let files = |package, name| -> Vec<u32> {
        source_files_for_facade(db, package, name)
            .into_iter()
            .map(|file| file.index())
            .collect()
    };
    // The modules come by name, each one's files in workspace order.
    assert_eq!(files("p", "UtilKt"), [1, 2, 0, 6]);
    assert_eq!(files("p", "UtilsKt"), [3]);
    assert_eq!(files("p.q", "UtilKt"), [4]);
    assert_eq!(files("", "RootKt"), [7]);
    for (package, name) in [("p", "Util"), ("p", "NKt"), ("q", "UtilKt"), ("", "UtilKt")] {
        assert!(files(package, name).is_empty(), "{package}.{name}");
    }
    assert!(source_files_for_facade(Workspace::default().db.db(), "p", "UtilKt").is_empty());
}

/// The facade tables read a file's package and annotations: no edit to what
/// else it holds runs a table again.
#[test]
fn facade_tables_follow_the_package_and_the_name() {
    let mut workspace = Workspace::of(&[
        ("a", "a/A.kt", "package p\nfun f() = 1"),
        ("b", "b/B.kt", "package p\nfun g() = 1"),
    ]);
    workspace.seal();
    let count = |workspace: &Workspace, package, name| {
        source_files_for_facade(workspace.db.db(), package, name).len()
    };
    assert_eq!(count(&workspace, "p", "AKt"), 1);
    let queries = [
        "file_kotlin_facade",
        "unit_kotlin_facades",
        "package_facade_units",
    ];
    for (text, runs) in [
        ("package p\nimport q.*\nfun f() = 2\nclass New", [1, 0, 0]),
        (
            "@file:JvmName(\"Renamed\")\npackage p\nfun f() = 2",
            [1, 1, 1],
        ),
    ] {
        workspace.edit(0, text);
        let found = workspace.executed(queries, |db| {
            source_files_for_facade(db, "p", "BKt");
        });
        assert_eq!(found, runs, "{text}");
    }
    assert_eq!(count(&workspace, "p", "AKt"), 0);
    assert_eq!(count(&workspace, "p", "Renamed"), 1);
}
