// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The source types of the workspace by package and name.

use std::sync::Arc;

use vlie_salsa::{Db as _, FileId, TestDb};
use vlie_workspace_type_index::workspace_type_index;

use super::{Workspace, origin};

/// The positions of the files that declare `package.name`, in order.
fn owners(workspace: &Workspace, package: &str, name: &str) -> Vec<u32> {
    let db = workspace.db.db();
    workspace_type_index(db)
        .lookup(package, name)
        .iter()
        .map(|id| origin(db, *id).0)
        .collect()
}

#[test]
fn a_database_without_a_workspace_has_no_types() {
    let db = TestDb::new();
    let index = workspace_type_index(db.db());
    assert!(index.lookup("", "A").is_empty());
    assert!(index.types_in_package("").is_empty());
    assert!(index.types_in_ordinal_order().is_empty());
    assert!(!index.has_package_prefix(""));
}

/// Top-level classes of both languages are found by their exact package and
/// name, nested ones and other declarations are not.
#[test]
fn top_level_classes_are_found_by_package_and_name() {
    let mut workspace = Workspace::of(&[
        (
            "",
            "A.java",
            "package p.q; class A { class In {} } interface B {}",
        ),
        (
            "",
            "C.kt",
            "package p.q\nclass C\nobject D\ntypealias T = C",
        ),
        ("", "S.kts", "package p.q\nclass InScript"),
        ("", "R.java", "class Root {}"),
        ("", "module-info.java", "module m {}"),
    ]);
    workspace.seal();
    for (package, name, expected) in [
        ("p.q", "A", &[0][..]),
        ("p.q", "B", &[0]),
        ("p.q", "C", &[1]),
        ("p.q", "D", &[1]),
        ("", "Root", &[3]),
        ("p.q", "In", &[]),
        ("p.q", "T", &[]),
        ("p.q", "a", &[]),
        ("p", "A", &[]),
        ("", "A", &[]),
        ("", "m", &[]),
        ("p.q", "Root", &[]),
    ] {
        assert_eq!(
            owners(&workspace, package, name),
            expected,
            "{package}.{name}"
        );
    }
}

/// A package exists with its parents, by whole segments.
#[test]
fn a_package_exists_with_every_package_above_it() {
    let mut workspace = Workspace::of(&[
        ("", "A.java", "package one.two.three; class A {}"),
        ("", "B.java", "package one.two.three; class B {}"),
        ("", "C.java", "package one.other; class C {}"),
        ("", "E.java", "package empty.of.types;"),
    ]);
    let index = workspace_type_index(workspace.seal());
    for (package, exists) in [
        ("one", true),
        ("one.two", true),
        ("one.two.three", true),
        ("one.other", true),
        ("one.two.three.A", false),
        ("one.t", false),
        ("on", false),
        ("two", false),
        ("empty", false),
        ("", false),
    ] {
        assert_eq!(index.has_package_prefix(package), exists, "{package:?}");
    }
    let mut workspace = Workspace::of(&[("", "A.java", "class A {}")]);
    assert!(workspace_type_index(workspace.seal()).has_package_prefix(""));
}

/// A package lists its types as the workspace does, and types with one name
/// stay apart by file. The order over all packages holds each identity once,
/// also where a file repeats a name.
#[test]
fn types_of_one_name_keep_the_order_of_their_files() {
    let mut workspace = Workspace::of(&[
        (
            "",
            "b/A.java",
            "package p; class A {} class A {} class Z {}",
        ),
        ("", "a/A.java", "package p; class A {}"),
        ("", "q/A.java", "package q; class A {}"),
    ]);
    workspace.seal();
    let db = workspace.db.db();
    let index = workspace_type_index(db);
    let named: Vec<_> = index
        .types_in_package("p")
        .iter()
        .map(|(name, id)| (name.as_str(), origin(db, *id).0))
        .collect();
    assert_eq!(named, [("A", 0), ("A", 0), ("Z", 0), ("A", 1)]);
    let ordered: Vec<_> = index
        .types_in_ordinal_order()
        .iter()
        .map(|id| origin(db, *id))
        .collect();
    let expected = [(0, "p.A"), (0, "p.Z"), (1, "p.A"), (2, "q.A")];
    assert_eq!(ordered, expected.map(|(file, name)| (file, name.into())));
    assert_eq!(owners(&workspace, "p", "A"), [0, 0, 1]);
}

/// A crowded name keeps every declaration while its ordinal stream contains
/// each file identity once, in first-occurrence order.
#[test]
fn a_crowded_name_deduplicates_only_ordinals() {
    let mut workspace = Workspace::default();
    for i in 0..512 {
        workspace.add(
            "",
            &format!("{i}/A.java"),
            "package p; class A {} class A {}",
        );
    }
    let db = workspace.seal();
    let index = workspace_type_index(db);
    let owners =
        |ids: &[vlie_salsa::TypeId<'_>]| ids.iter().map(|id| origin(db, *id).0).collect::<Vec<_>>();
    assert_eq!(
        owners(index.lookup("p", "A")),
        (0..512).flat_map(|i| [i, i]).collect::<Vec<_>>()
    );
    assert_eq!(
        owners(index.types_in_ordinal_order()),
        (0..512).collect::<Vec<_>>()
    );
    assert_eq!(index.types_in_package("p").len(), 1024);
}

/// Files a disk scan gives no module fill the names no module declares, the
/// first of them each. Without a scan every file counts alike.
#[test]
fn a_file_without_a_module_only_fills_vacant_names() {
    let files = [
        ("", "fixtures/A.java", "package p; class A {} class Only {}"),
        ("", "copies/A.java", "package p; class A {} class Only {}"),
        ("app", "src/A.java", "package p; class A {}"),
        ("lib", "lib/A.java", "package p; class A {}"),
    ];
    for (roots, a, only) in [
        (&["/w"][..], &[2, 3][..], &[0][..]),
        (&[], &[0, 1, 2, 3], &[0, 1]),
    ] {
        let mut workspace = Workspace::of(&files);
        workspace.roots = roots.iter().copied().map(Into::into).collect();
        workspace.seal();
        assert_eq!(owners(&workspace, "p", "A"), a, "{roots:?}");
        assert_eq!(owners(&workspace, "p", "Only"), only, "{roots:?}");
    }
}

/// A shared file's classes belong to the view of the set every other view's
/// refines. Two unrelated compilations each declare their own, the classes
/// as the workspace lists them and the facades by compilation.
#[test]
fn a_refining_view_declares_no_type() {
    for (refines, classes, facades) in [(true, &[1][..], &[1][..]), (false, &[0, 1], &[1, 0])] {
        let text = "package p\nclass Shared\nfun f() {}";
        let mut workspace = Workspace::of(&[
            ("m/jvmMain", "common/S.kt", text),
            ("m/commonMain", "common/S.kt", text),
        ]);
        if refines {
            workspace.refine("m/jvmMain", "m/commonMain");
        }
        workspace.seal();
        assert_eq!(owners(&workspace, "p", "Shared"), classes);
        assert_eq!(owners(&workspace, "p", "SKt"), facades);
    }
}

/// A file removed from the database while the workspace still lists it
/// declares nothing and hides nothing.
#[test]
fn a_listed_file_the_database_lacks_is_skipped() {
    let mut workspace = Workspace::of(&[("", "A.kt", "package p\nclass A\nfun f() {}")]);
    let file = workspace.file(0);
    let inputs = vlie_salsa::Workspace::new(workspace.db.db(), Arc::from([FileId::new(40), file]));
    workspace.db.db_mut().set_workspace(inputs);
    assert_eq!(owners(&workspace, "p", "A"), [0]);
    assert_eq!(owners(&workspace, "p", "AKt"), [0]);
}

/// A file's facade is a type under its name, listed once for a multi-file
/// class and after every class. kotlinc refuses a class of the same name, so
/// that class keeps it wherever its file is.
#[test]
fn a_facade_takes_a_name_no_class_has() {
    let multifile = "@file:JvmMultifileClass\n@file:JvmName(\"Joined\")\npackage p\n";
    let first = format!("{multifile}fun a() {{}}");
    let second = format!("{multifile}fun b() {{}}");
    let mut workspace = Workspace::of(&[
        ("", "z/Util.kt", "package p\nfun util() {}"),
        ("", "z/J.kt", &second),
        ("", "a/J.kt", &first),
        ("", "Clash.kt", "package p\nfun f() {}"),
        ("", "K.java", "package p; class ClashKt {} class Last {}"),
        ("", "None.kt", "package p\nclass None"),
    ]);
    workspace.seal();
    let db = workspace.db.db();
    let index = workspace_type_index(db);
    let order: Vec<_> = index
        .types_in_ordinal_order()
        .iter()
        .map(|id| origin(db, *id))
        .collect();
    let expected = [
        (4, "p.ClashKt"),
        (4, "p.Last"),
        (5, "p.None"),
        (2, "p.Joined"),
        (0, "p.UtilKt"),
    ];
    assert_eq!(order, expected.map(|(file, name)| (file, name.into())));
    assert_eq!(owners(&workspace, "p", "ClashKt"), [4]);
    assert!(owners(&workspace, "p", "NoneKt").is_empty());
}

/// Only a change to what the files declare builds another index.
#[test]
fn an_edit_inside_a_declaration_keeps_the_index() {
    let mut workspace = Workspace::of(&[
        ("", "A.java", "package p; class A { int f() { return 1; } }"),
        ("", "B.kt", "package p\nfun b() = 1"),
    ]);
    workspace.seal();
    assert_eq!(owners(&workspace, "p", "A"), [0]);
    workspace.edit(
        0,
        "package p; import q.*; class A { int f() { return 2; } int g; }",
    );
    workspace.edit(1, "package p\nimport q.*\nfun b() = 2");
    let queries = ["workspace_type_index", "source_facade_classes"];
    let rebuilt = |workspace: &Workspace| {
        workspace.executed(queries, |db| {
            assert_eq!(workspace_type_index(db).lookup("p", "A").len(), 1);
        })
    };
    assert_eq!(rebuilt(&workspace), [0, 0]);
    // Another member may change the facades, and here leaves them equal.
    workspace.edit(1, "package p\nfun b() = 2\nval c = 3");
    assert_eq!(rebuilt(&workspace), [0, 1]);

    workspace.edit(0, "package p; class Renamed {}");
    workspace.edit(1, "package p\nclass B");
    assert!(owners(&workspace, "p", "A").is_empty());
    assert!(owners(&workspace, "p", "BKt").is_empty());
    assert_eq!(owners(&workspace, "p", "Renamed"), [0]);
    assert_eq!(owners(&workspace, "p", "B"), [1]);
}
