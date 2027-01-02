// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which of several declarations of one name a file sees, and in what order.

use std::collections::BTreeMap;

use vlie_declaration_index::{resolve_type_id, visible_types, workspace_type_index};
use vlie_salsa::{Compilation, FileCompilations, FileId, Language, ModuleAssignments, TestDb};

use super::{compile, depending, id, id_in, library_class, refining, shown_all};

/// The declarations of `p.C` that `from` sees, best first.
fn seen(fixture: &TestDb, from: FileId) -> Vec<String> {
    let db = fixture.db();
    let index = workspace_type_index(db);
    shown_all(db, visible_types(db, from, index.lookup("p", "C")))
}

/// Java names the facade class of a Kotlin file. In Kotlin the name means
/// nothing.
#[test]
fn kotlin_sees_no_source_facade() {
    let mut fixture = TestDb::new();
    let kotlin = |fixture: &mut TestDb, path: &str, text: &str| {
        fixture.add_file_at(path, text, Language::Kotlin).1
    };
    let facade = kotlin(
        &mut fixture,
        "a/A.kt",
        "@file:JvmName(\"C\")\npackage p\nfun f() {}",
    );
    let class = kotlin(&mut fixture, "b/B.kt", "package p\nclass D");
    let (_, java) = fixture.add_java("class J {}");
    let (_, script) = fixture.add_file_lang("class S", Language::KotlinScript);
    fixture.seal_workspace();
    let db = fixture.db();
    let index = workspace_type_index(db);
    let all = index.lookup("p", "C");
    assert_eq!(shown_all(db, all.iter().copied()).len(), 1);
    for (from, expected) in [
        (java, &["0:p.C"][..]),
        (facade, &[]),
        (class, &[]),
        (script, &[]),
    ] {
        assert_eq!(seen(&fixture, from), expected, "{from:?}");
    }
    // A candidate that no source file declares stays.
    let library = library_class(db, "p", &["C"]);
    assert_eq!(visible_types(db, class, &[library])[..], [library]);
    assert!(visible_types(db, class, &[]).is_empty());
}

/// An internal class of another module counts where nothing else has its
/// name, so that its use is reported as the access it is.
#[test]
fn an_unreadable_internal_class_is_the_last_choice() {
    for (other, friend, expected) in [
        ("public class C", false, &["1:p.C"][..]),
        ("public class C", true, &["0:p.C", "1:p.C"]),
        ("class D", false, &["0:p.C"]),
        ("internal class C", false, &["0:p.C", "1:p.C"]),
    ] {
        let mut fixture = TestDb::new();
        let (_, internal) = fixture.add_kotlin("package p\ninternal class C");
        let (_, public) = fixture.add_kotlin(&format!("package p\n{other}"));
        let (_, from) = fixture.add_kotlin("package p\nclass Use");
        let (_, java) = fixture.add_java("package p; class Java {}");
        fixture.seal_workspace();
        compile(
            &mut fixture,
            &[
                (internal, "internal"),
                (public, "public"),
                (from, "use"),
                (java, "use"),
            ],
            [
                ("internal", Compilation::default()),
                ("public", Compilation::default()),
                (
                    "use",
                    Compilation {
                        friend_compilations: if friend { vec![id("internal")] } else { vec![] },
                        ..depending(&["internal", "public"])
                    },
                ),
            ],
        );
        assert_eq!(seen(&fixture, from), expected, "{other}, friend {friend}");
        // Java knows no `internal`.
        let declared = other.contains(" C");
        assert_eq!(seen(&fixture, java).len(), 1 + usize::from(declared));
    }
}

/// A file prefers its own declaration, then its compilation's, then the
/// nearest dependency's, and sees none of a compilation it doesn't reach.
#[test]
fn the_nearest_compilation_has_the_best_declaration() {
    let mut fixture = TestDb::new();
    let files: [FileId; 5] =
        std::array::from_fn(|_| fixture.add_java("package p; public class C {}").1);
    fixture.seal_workspace();
    let [far, near, own, beside, unrelated] = files;
    compile(
        &mut fixture,
        &[
            (far, "far"),
            (near, "near"),
            (own, "own"),
            (beside, "own"),
            (unrelated, "unrelated"),
        ],
        [
            ("far", depending(&[])),
            ("near", depending(&["far"])),
            ("own", depending(&["near"])),
            ("unrelated", depending(&[])),
        ],
    );
    for (from, expected) in [
        (own, &["2:p.C", "3:p.C", "1:p.C", "0:p.C"][..]),
        (beside, &["3:p.C", "2:p.C", "1:p.C", "0:p.C"]),
        (near, &["1:p.C", "0:p.C"]),
        (far, &["0:p.C"]),
        (unrelated, &["4:p.C"]),
    ] {
        assert_eq!(seen(&fixture, from), expected, "{from:?}");
    }
    assert_eq!(
        resolve_type_id(fixture.db(), "p", "C").map(|tid| tid.origin(fixture.db())),
        Some(vlie_salsa::DeclOrigin::Source(far)),
        "the workspace's order decides without a reader"
    );
}

/// The modules a build model gives edges for see the modules they list, in
/// that order, and everyone sees a module without known edges, last.
#[test]
fn a_module_sees_its_dependencies_in_their_order() {
    let mut fixture = TestDb::new();
    let files: [FileId; 5] =
        std::array::from_fn(|_| fixture.add_java("package p; public class C {}").1);
    fixture.seal_workspace();
    let [unknown, second, first, app, hidden] = files;
    let modules = ["unknown", "second", "first", "app", "hidden"];
    let assignments = ModuleAssignments::new(
        fixture.db(),
        files.into_iter().zip(modules.map(Into::into)).collect(),
        BTreeMap::from([
            ("app".into(), vec!["first".into(), "second".into()]),
            ("first".into(), vec!["hidden".into()]),
            ("second".into(), vec![]),
            ("hidden".into(), vec![]),
        ]),
    );
    fixture.db_mut().set_module_assignments(assignments);
    for (from, expected) in [
        (app, &["3:p.C", "2:p.C", "1:p.C", "0:p.C"][..]),
        (first, &["2:p.C", "4:p.C", "0:p.C"]),
        (second, &["1:p.C", "0:p.C"]),
        (hidden, &["4:p.C", "0:p.C"]),
        // Nothing says what this one is compiled against.
        (unknown, &["0:p.C", "1:p.C", "2:p.C", "3:p.C", "4:p.C"]),
    ] {
        assert_eq!(seen(&fixture, from), expected, "{from:?}");
    }
}

/// An `expect` class and its `actual` are one class, so a reader of both
/// has one candidate. Two classes without the modifiers stay two.
#[test]
fn an_expect_class_gives_way_to_its_actual() {
    for (common, platform, expected) in [
        ("expect class C", "actual class C", &["1:p.C"][..]),
        ("expect class C", "class C", &["1:p.C", "0:p.C"]),
        ("class C", "class C", &["1:p.C", "0:p.C"]),
    ] {
        let mut fixture = TestDb::new();
        let (_, shared) = fixture.add_kotlin(&format!("package p\n{common}"));
        let (_, jvm) = fixture.add_kotlin(&format!("package p\n{platform}"));
        let (_, java) = fixture.add_java("package p; class J {}");
        fixture.seal_workspace();
        compile(
            &mut fixture,
            &[(shared, "common"), (jvm, "jvm"), (java, "jvm")],
            [("common", refining(&[])), ("jvm", refining(&["common"]))],
        );
        assert_eq!(seen(&fixture, jvm), expected, "{common}, {platform}");
        assert_eq!(seen(&fixture, java), expected, "{common}, {platform}");
        assert_eq!(seen(&fixture, shared), ["0:p.C"]);
    }
}

/// A changed file, edge or table gives what a new database gives.
#[test]
fn a_changed_graph_ranks_the_declarations_anew() {
    use salsa::Setter as _;
    let mut fixture = TestDb::new();
    let (left, left_id) = fixture.add_java("package p; public class C {}");
    let (_, right_id) = fixture.add_java("package p; public class C {}");
    let (_, from) = fixture.add_java("package p; class Use {}");
    fixture.seal_workspace();
    let table = compile(
        &mut fixture,
        &[(left_id, "left"), (right_id, "right"), (from, "use")],
        [
            ("left", depending(&[])),
            ("right", depending(&[])),
            ("use", depending(&["left"])),
        ],
    );
    assert_eq!(seen(&fixture, from), ["0:p.C"]);
    let mut compilations = table.compilations(fixture.db()).clone();
    compilations.insert(id("use"), depending(&["right"]));
    compilations.insert(id("right"), depending(&["left"]));
    table.set_compilations(fixture.db_mut()).to(compilations);
    assert_eq!(seen(&fixture, from), ["1:p.C", "0:p.C"]);
    fixture.set_file_text(left, "package p; public class Renamed {}");
    assert_eq!(seen(&fixture, from), ["1:p.C"]);
    let by_file = BTreeMap::from([(right_id, id_in("other", "main")), (from, id("use"))]);
    table.set_by_file(fixture.db_mut()).to(by_file);
    // Without edges between modules, every module's classes are visible.
    assert_eq!(seen(&fixture, from), ["1:p.C"]);
    let empty = FileCompilations::new(fixture.db(), BTreeMap::new(), BTreeMap::new());
    fixture.db_mut().set_file_compilations(empty);
    assert_eq!(seen(&fixture, from), ["1:p.C"]);
}
