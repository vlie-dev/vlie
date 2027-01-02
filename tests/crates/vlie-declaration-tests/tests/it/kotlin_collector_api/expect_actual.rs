// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which `actual` declaration fulfills which `expect` one.

use std::collections::BTreeMap;
use std::sync::Arc;

use vlie_core::{Language, TargetPlatform};
use vlie_item_tree::Item;
use vlie_item_tree::expect_actual::{
    ExpectActualDecl, ExpectActualKind, expected_constructor_defaults,
    workspace_expect_actual_index,
};
use vlie_item_tree::queries::item_tree;
use vlie_salsa::{Compilation, CompilationId, FileCompilations, FileId, TestDb};

/// The index of a workspace of the Kotlin files `texts`.
fn index(texts: &[&str]) -> Arc<[ExpectActualDecl]> {
    let mut db = TestDb::new();
    for text in texts {
        db.add_kotlin(text);
    }
    db.seal_workspace();
    workspace_expect_actual_index(db.db())
}

/// Whether the first `actual` declaration of the file `actual` fulfills the
/// first `expect` one of the file `expected`.
fn fulfills(expected: &str, actual: &str) -> bool {
    let index = index(&[expected, actual]);
    let first = |is_expect| {
        index
            .iter()
            .find(|decl| decl.is_expect == is_expect)
            .unwrap()
    };
    let (expected, actual) = (first(true), first(false));
    assert!(!expected.fulfills(actual), "an `expect` fulfills nothing");
    assert!(!expected.fulfills(expected) && !actual.fulfills(actual));
    actual.fulfills(expected)
}

/// The files `files`, each with its source set, in a module whose source sets
/// refine those that `sets` lists for them.
fn source_sets(
    files: &[(&str, &str, &str)],
    sets: &[(&str, &[&str], TargetPlatform)],
) -> (TestDb, Vec<FileId>) {
    let id = |name: &str| CompilationId {
        module: "app".into(),
        name: name.into(),
    };
    let mut db = TestDb::new();
    let mut by_file = BTreeMap::new();
    for (path, set, text) in files {
        let (_, file) = db.add_file_at(path, text, Language::Kotlin);
        by_file.insert(file, id(set));
    }
    db.seal_workspace();
    let ids = by_file.keys().copied().collect();
    let compilations = sets
        .iter()
        .map(|(name, parents, target_platform)| {
            let set = Compilation {
                kmp_depends_on: parents.iter().map(|parent| id(parent)).collect(),
                target_platform: *target_platform,
                ..Default::default()
            };
            (id(name), set)
        })
        .collect();
    let table = FileCompilations::builder(by_file, compilations).new(db.db());
    db.db_mut().set_file_compilations(table);
    (db, ids)
}

#[test]
fn functions_pair_by_their_whole_signature() {
    for (expected, actual, pairs) in [
        ("fun f()", "fun f() {}", true),
        ("fun f()", "fun g() {}", false),
        ("fun f(a: Int)", "fun f(a: Int) {}", true),
        ("fun f(a: Int)", "fun f(a: Long) {}", false),
        ("fun f(a: Int)", "fun f(a: Int?) {}", false),
        ("fun f(a: Int)", "fun f() {}", false),
        ("fun f(a: Int, b: Int)", "fun f(a: Int) {}", false),
        // Kotlin identifies an overload by its receiver too.
        ("fun Int.f()", "fun Int.f() {}", true),
        ("fun Int.f()", "fun f() {}", false),
        ("fun Int.f()", "fun Long.f() {}", false),
        ("fun Int.f()", "fun f(a: Int) {}", false),
        ("fun <T> f(a: T)", "fun <T> f(a: T) {}", true),
        ("fun <T> f()", "fun f() {}", false),
        ("suspend fun f()", "suspend fun f() {}", true),
        ("suspend fun f()", "fun f() {}", false),
        ("fun f()", "suspend fun f() {}", false),
        ("fun f(): Int", "fun f(): Int = 1", true),
        ("fun f(): Int", "fun f(): Long = 1", false),
        // A result that only the body gives can't be compared here.
        ("fun f(): Int", "fun f() = 1", true),
    ] {
        let pair = fulfills(
            &format!("package p\nexpect {expected}"),
            &format!("package p\nactual {actual}"),
        );
        assert_eq!(pair, pairs, "{expected} and {actual}");
    }
    let clause = |name: &str| format!("package p\ncontext(c: {name})");
    for (own, pairs) in [("C", true), ("D", false)] {
        let actual = format!("{} actual fun f() {{}}", clause(own));
        assert_eq!(
            fulfills(&format!("{} expect fun f()", clause("C")), &actual),
            pairs
        );
    }
    assert!(!fulfills(
        &format!("{} expect fun f()", clause("C")),
        "package p\nactual fun f() {}"
    ));
}

#[test]
fn properties_pair_by_receiver_type_and_keyword() {
    for (expected, actual, pairs) in [
        ("val p: Int", "val p: Int = 1", true),
        ("val p: Int", "val p = 1", true),
        ("val p: Int", "val p: Long = 1", false),
        ("var p: Int", "var p: Int = 1", true),
        ("var p: Int", "val p: Int = 1", false),
        // kotlinc reports the pair, so a reader has to find it.
        ("val p: Int", "var p: Int = 1", true),
        ("val A.p: Int", "val A.p: Int get() = 1", true),
        ("val A.p: Int", "val p: Int = 1", false),
        (
            "val <T> List<T>.p: Int",
            "val <T> List<T>.p: Int get() = 1",
            true,
        ),
        (
            "val <T> List<T>.p: Int",
            "val List<T>.p: Int get() = 1",
            false,
        ),
        ("val p: Int", "fun p(): Int = 1", false),
    ] {
        let pair = fulfills(
            &format!("package p\nexpect {expected}"),
            &format!("package p\nactual {actual}"),
        );
        assert_eq!(pair, pairs, "{expected} and {actual}");
    }
}

#[test]
fn classes_pair_by_name_and_parameter_count() {
    for (expected, actual, pairs) in [
        ("class C", "class C", true),
        ("class C", "interface C", true),
        ("class C", "typealias C = D", true),
        ("class C<T>", "class C<U>", true),
        ("class C<T>", "typealias C<T> = D<T>", true),
        ("class C<T>", "class C", false),
        ("class C<T>", "typealias C = D", false),
        ("class C", "class D", false),
        ("object C", "fun C() {}", false),
    ] {
        let pair = fulfills(
            &format!("package p\nexpect {expected}"),
            &format!("package p\nactual {actual}"),
        );
        assert_eq!(pair, pairs, "{expected} and {actual}");
    }
    for (package, pairs) in [("package p", true), ("package q", false), ("", false)] {
        let pair = fulfills(
            "package p\nexpect class C",
            &format!("{package}\nactual class C"),
        );
        assert_eq!(pair, pairs, "{package}");
    }
    assert!(fulfills("expect class C", "actual class C"));
}

#[test]
fn a_type_is_compared_by_the_class_it_names() {
    for (imports, expected, actual, pairs) in [
        ("", "A", "p.A", true),
        ("", "Int", "kotlin.Int", true),
        ("", "List<Int>", "kotlin.collections.List<kotlin.Int>", true),
        ("", "Runnable", "java.lang.Runnable", true),
        ("", "A", "q.A", false),
        ("import q.A", "q.A", "A", true),
        ("import q.A as B", "q.A", "B", true),
        ("import q.A as B", "q.A", "A", false),
        ("import kotlin.Int as Number", "Int", "Number", true),
        ("import q.Other", "A", "A", true),
        // What an import of all names reaches is unknown to one file.
        ("import q.*", "q.A", "A", false),
        // An annotation on a type isn't a part of it.
        ("", "Int", "@X Int", true),
        ("", "List<Int>", "List<@X kotlin.Int>", true),
        // The types inside another one are compared alike.
        ("import q.A", "(q.A) -> q.A", "(A) -> A", true),
        ("import q.A", "q.A.() -> Int", "A.() -> kotlin.Int", true),
        (
            "import q.A",
            "context(q.A) () -> Int",
            "context(A) () -> Int",
            true,
        ),
        ("import q.A", "suspend () -> q.A", "() -> A", false),
        ("import q.A", "List<out q.A?>", "List<out A?>", true),
        ("import q.A", "List<in q.A>", "List<out A>", false),
        ("import q.A", "List<*>", "List<*>", true),
        ("import q.A", "q.A & Any", "A & Any", true),
        ("import q.A", "r.O<q.A>.I", "r.O<A>.I", true),
        ("import q.A", "r.O<q.A>.I", "r.O<r.A>.I", false),
    ] {
        let pair = fulfills(
            &format!("package p\nexpect fun f(a: {expected})"),
            &format!("package p\n{imports}\nactual fun f(a: {actual}) {{}}"),
        );
        assert_eq!(pair, pairs, "{expected} and {actual} with {imports:?}");
        let receiver = fulfills(
            &format!("package p\nexpect val ({expected}).p: Int"),
            &format!("package p\n{imports}\nactual val ({actual}).p: Int get() = 1"),
        );
        assert_eq!(receiver, pairs, "a receiver {expected} and {actual}");
    }
}

#[test]
fn the_implicit_imports_are_those_of_the_target() {
    let files = [
        ("/common/A.kt", "common", "expect fun f(a: Runnable)"),
        (
            "/target/B.kt",
            "target",
            "actual fun f(a: java.lang.Runnable) {}",
        ),
    ];
    for (platform, pairs) in [
        (TargetPlatform::Jvm, true),
        (TargetPlatform::Android, true),
        (TargetPlatform::Js, false),
        (TargetPlatform::Native, false),
        (TargetPlatform::Wasm, false),
    ] {
        let (db, _) = source_sets(
            &files,
            &[
                ("common", &[], TargetPlatform::Common),
                ("target", &["common"], platform),
            ],
        );
        let index = workspace_expect_actual_index(db.db());
        let [expected, actual] = &index[..] else {
            panic!("{index:?}");
        };
        assert_eq!(actual.fulfills(expected), pairs, "{platform:?}");
    }
}

#[test]
fn the_index_lists_members_after_their_class() {
    let index = index(&[
        "package p\nexpect class C(x: Int) {\n fun f()\n val p: Int\n class N { fun g() }\n\
         companion object { fun h() } }\nexpect enum class E { A }\nclass Plain { fun f() {} }",
        "package p\nactual class C actual constructor(x: Int) {\n actual fun f() {}\n\
         fun extra() {}\n actual val p: Int = 1\n class Own { actual fun g() {} } }",
    ]);
    let shown: Vec<_> = index
        .iter()
        .map(|decl| {
            let mut path: Vec<_> = decl.owners.iter().map(|owner| owner.as_str()).collect();
            path.push(&decl.name);
            (path.join("."), decl.kind, decl.is_expect)
        })
        .collect();
    use ExpectActualKind::{Class, Function, Property};
    let expected = [
        ("C", Class, true),
        ("C.f", Function, true),
        ("C.p", Property, true),
        ("C.N", Class, true),
        ("C.N.g", Function, true),
        ("C.Companion", Class, true),
        ("C.Companion.h", Function, true),
        ("E", Class, true),
        // A member of an `actual` class needs the modifier itself.
        ("C", Class, false),
        ("C.f", Function, false),
        ("C.p", Property, false),
    ];
    assert_eq!(
        shown,
        expected.map(|(path, kind, is_expect)| (path.to_owned(), kind, is_expect))
    );
    assert!(
        index
            .iter()
            .all(|decl| decl.package == "p" && decl.compilation.is_none())
    );
}

#[test]
fn a_member_pairs_only_inside_the_class_of_the_same_name() {
    let index = index(&[
        "package p\nexpect class C { fun f() }\nexpect class D { fun f() }\nexpect fun f()",
        "package p\nactual class C { actual fun f() {} }\nactual fun f() {}",
    ]);
    let pairs: Vec<_> = index
        .iter()
        .filter(|decl| !decl.is_expect)
        .map(|actual| {
            let found = index.iter().filter(|expected| actual.fulfills(expected));
            found
                .map(|decl| decl.owners.join(".") + "." + &decl.name)
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(pairs, [[".C"], ["C.f"], [".f"]]);
}

#[test]
fn an_actual_pairs_only_across_sets_it_refines() {
    let text = ("package p\nexpect class C", "package p\nactual class C");
    let files = [
        ("/common/C.kt", "common", text.0),
        ("/jvm/C.kt", "jvm", text.1),
        ("/other/C.kt", "other", text.1),
        ("/common/D.kt", "common", text.1),
    ];
    let common = TargetPlatform::Common;
    let (db, ids) = source_sets(
        &files,
        &[
            ("common", &[], common),
            ("middle", &["common"], common),
            ("jvm", &["middle"], TargetPlatform::Jvm),
            ("other", &[], TargetPlatform::Jvm),
        ],
    );
    let index = workspace_expect_actual_index(db.db());
    let expected = index.iter().find(|decl| decl.is_expect).unwrap();
    let pairs = |file| {
        let actual = index.iter().find(|decl| decl.file == file).unwrap();
        actual.fulfills(expected)
    };
    assert!(pairs(ids[1]), "through the set between them");
    assert!(!pairs(ids[2]), "an unrelated set");
    let sets: Vec<_> = index
        .iter()
        .map(|decl| decl.compilation.as_ref().unwrap().name.as_str())
        .collect();
    assert_eq!(sets, ["common", "jvm", "other", "common"]);
}

#[test]
fn a_shared_file_declares_once_in_the_least_refined_set() {
    let text = "package p\nexpect class C";
    let (db, ids) = source_sets(
        &[
            ("/shared/C.kt", "jvm", text),
            ("/shared/C.kt", "common", text),
        ],
        &[
            ("common", &[], TargetPlatform::Common),
            ("jvm", &["common"], TargetPlatform::Jvm),
        ],
    );
    let index = workspace_expect_actual_index(db.db());
    let files: Vec<_> = index.iter().map(|decl| decl.file).collect();
    assert_eq!(files, [ids[1]]);
}

#[test]
fn a_workspace_without_files_declares_nothing() {
    let mut db = TestDb::new();
    db.add_kotlin("expect class C");
    assert!(
        workspace_expect_actual_index(db.db()).is_empty(),
        "no workspace"
    );
    assert!(index(&[]).is_empty());
}

#[test]
fn a_change_inside_a_body_keeps_the_index() {
    let mut db = TestDb::new();
    db.add_kotlin("package p\nexpect fun f(): Int");
    let (file, _) = db.add_kotlin("package p\nactual fun f(): Int { return 1 }");
    db.seal_workspace();
    let before = workspace_expect_actual_index(db.db());
    db.set_file_text(file, "package p\nactual fun f(): Int { return 2 + 2 }");
    assert!(Arc::ptr_eq(
        &before,
        &workspace_expect_actual_index(db.db())
    ));
    db.set_file_text(file, "package p\nactual fun f(): Long { return 2 + 2 }");
    let after = workspace_expect_actual_index(db.db());
    assert!(before[1].fulfills(&before[0]));
    assert!(!after[1].fulfills(&after[0]));
}

/// The defaults that the `expect` classes of `expected` give the constructor
/// of the class that `find` picks in the file `actual`.
fn defaults(
    expected: &str,
    actual: &str,
    find: impl Fn(&Item) -> Option<vlie_item_tree::FileAstId>,
) -> Option<Vec<bool>> {
    let mut db = TestDb::new();
    db.add_kotlin(expected);
    let (source, file) = db.add_kotlin(actual);
    db.seal_workspace();
    let tree = item_tree(db.db(), source);
    let class = tree.items.iter().find_map(find).unwrap();
    expected_constructor_defaults(db.db(), file, class)
}

#[test]
fn a_constructor_takes_its_defaults_from_the_expected_class() {
    let class = |item: &Item| match item {
        Item::Class(class) => Some(class.ast_id),
        _ => None,
    };
    let actual = "actual class C actual constructor(a: Int, b: Int)";
    for (expected, found) in [
        (
            "expect class C(a: Int, b: Int = 1)",
            Some(vec![false, true]),
        ),
        ("expect class C(a: Int, b: Int)", Some(vec![false, false])),
        (
            "class D(a: Int = 1)\nexpect class C(a: Int)",
            Some(vec![false]),
        ),
        ("expect class C()", Some(vec![])),
        // Nothing says what a class without a primary constructor expects.
        ("expect class C", None),
        ("expect class C { constructor(a: Int = 1) }", None),
        ("expect class D(a: Int = 1)", None),
        ("class C(a: Int = 1)", None),
        ("", None),
    ] {
        assert_eq!(defaults(expected, actual, class), found, "{expected}");
    }
    let expected = "expect class C(a: Int = 1)";
    assert_eq!(
        defaults(expected, "class C(a: Int)", class),
        None,
        "no `actual`"
    );
}

#[test]
fn a_nested_constructor_takes_its_defaults_too() {
    let nested = |item: &Item| match item {
        Item::Class(class) => class.members.iter().find_map(|member| match member {
            vlie_item_tree::MemberItem::Nested(nested) => Some(nested.ast_id),
            _ => None,
        }),
        _ => None,
    };
    let found = defaults(
        "expect class B { class N(a: Int = 1) }\n\
         expect class C(x: Int) { class M(a: Int); class N(a: Int, b: Int = 1) }",
        "actual class C actual constructor(x: Int) {\n\
         actual class N actual constructor(a: Int, b: Int) }",
        nested,
    );
    assert_eq!(found, Some(vec![false, true]));
}
