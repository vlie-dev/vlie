// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The member types a class declares and inherits (JLS 8.5): which
//! declaration hides which, what an inaccessible one does, and when a name is
//! ambiguous.

use crate::common::{class, local, shown};
use vlie_declaration_index::{ClassViewKey, NestedLookup};
use vlie_declaration_resolution::hierarchy::is_inherited_nested_accessible;
use vlie_declaration_resolution::{
    inherited_nested_types_in, resolve_nested_type_in, resolved_nested_types,
};
use vlie_salsa::{Db, Name, TestDb, TypeId};

/// Every member type `N` of the class at `path`, in the order found.
fn members(db: &dyn Db, of: TypeId<'_>) -> String {
    let name = Name::new(db, smol_str::SmolStr::new("N"));
    let mut all: Vec<String> = resolved_nested_types(db, of, name)
        .iter()
        .map(|&member| shown(db, Some(member)))
        .collect();
    if all.is_empty() {
        all.push("-".to_owned());
    }
    all.join(" ")
}

#[test]
fn a_class_inherits_the_member_types_its_own_declarations_do_not_hide() {
    for (source, expected) in [
        ("class C { class N {} }", "C.N"),
        ("class C {}", "-"),
        ("class S { class N {} } class C extends S {}", "S.N"),
        (
            "class S { class N {} } class C extends S { class N {} }",
            "C.N",
        ),
        (
            "class S { class N {} } class R extends S {} class C extends R {}",
            "S.N",
        ),
        (
            "class S { class N {} } class R extends S { class N {} } class C extends R {}",
            "R.N",
        ),
        ("interface I { class N {} } class C implements I {}", "I.N"),
        ("interface I { class N {} } interface C extends I {}", "I.N"),
        // Two different types of the name are ambiguous.
        (
            "interface I { class N {} } interface J { class N {} } class C implements I, J {}",
            "I.N J.N",
        ),
        (
            "class S { class N {} } interface I { class N {} } class C extends S implements I {}",
            "S.N I.N",
        ),
        (
            "interface I { class N {} } interface J { class N {} } \
             class C implements I, J { class N {} }",
            "C.N",
        ),
        // The same type inherited along two paths is one.
        (
            "interface I { class N {} } interface J extends I {} interface K extends I {} \
             class C implements J, K {}",
            "I.N",
        ),
        (
            "class S implements I {} interface I { class N {} } class C extends S implements I {}",
            "I.N",
        ),
        // Each direct supertype hides what it inherits, for itself alone.
        (
            "interface I { class N {} } interface J extends I { class N {} } \
             interface K extends I {} class C implements J, K {}",
            "J.N I.N",
        ),
        // Three, in the order of the clauses.
        (
            "interface I { class N {} } interface J { class N {} } interface K { class N {} } \
             class C implements K, I, J {}",
            "K.N I.N J.N",
        ),
        // Another name is no member of the name, in another case neither.
        (
            "class S { class M {} class n {} } class C extends S {}",
            "-",
        ),
    ] {
        let (mut db, _) = TestDb::single_java(source);
        db.seal_workspace();
        let db = db.db();
        assert_eq!(members(db, class(db, "C")), expected, "{source}");
    }
}

#[test]
fn a_class_inherits_only_the_member_types_it_can_access() {
    // JLS 8.5, 6.6.1. An inaccessible one still hides what its class inherits.
    let library = |access: &str| format!("package p; public class S {{ {access} class N {{}} }}");
    for (access, same_package, other_package) in [
        ("public", "p.S.N", "p.S.N"),
        ("protected", "p.S.N", "p.S.N"),
        ("", "p.S.N", "-"),
        ("private", "-", "-"),
    ] {
        let mut db = TestDb::new();
        db.add_java(&library(access));
        db.add_java("package p; class C extends S {}");
        db.add_java("package q; class C extends p.S {}");
        // Java calls a package's subpackage another package.
        db.add_java("package p.s; class C extends p.S {}");
        db.seal_workspace();
        let db = db.db();
        for (path, expected) in [
            ("p.C", same_package),
            ("q.C", other_package),
            ("p.s.C", other_package),
        ] {
            assert_eq!(members(db, class(db, path)), expected, "{access} in {path}");
        }
    }
    let (mut db, _) = TestDb::single_java(
        "class T { class N {} } class S extends T { private class N {} } class C extends S {}",
    );
    db.seal_workspace();
    let db = db.db();
    assert_eq!(
        members(db, class(db, "C")),
        "-",
        "the private member hides the one of its superclass"
    );
}

#[test]
fn a_lookup_tells_a_declared_member_type_from_an_inherited_one() {
    let (mut db, _) = TestDb::single_java(
        "class S { class N {} } class R extends S {} class C extends R { class M {} }
         interface I { class N {} } interface J { class N {} } class D implements I, J {}",
    );
    db.seal_workspace();
    let db = db.db();
    let find = |owner, name| resolve_nested_type_in(db, ClassViewKey::POOL, class(db, owner), name);
    assert_eq!(find("C", "M"), NestedLookup::Declared(class(db, "C.M")));
    assert_eq!(
        find("C", "N"),
        NestedLookup::Inherited {
            type_id: class(db, "S.N"),
            declaring: class(db, "S"),
        }
    );
    assert_eq!(find("C", "K"), NestedLookup::Absent);
    assert_eq!(find("D", "N"), NestedLookup::Absent, "an ambiguous name");
    let both = inherited_nested_types_in(db, ClassViewKey::POOL, class(db, "D"), "N");
    assert_eq!(
        both.as_slice(),
        [
            (class(db, "I.N"), class(db, "I")),
            (class(db, "J.N"), class(db, "J")),
        ]
    );
    let own = inherited_nested_types_in(db, ClassViewKey::POOL, class(db, "S"), "N");
    assert!(own.is_empty(), "a declared type is no inherited one");
}

#[test]
fn a_lookup_ends_in_a_hierarchy_that_is_a_cycle() {
    for (source, expected) in [
        ("class C extends C {}", "-"),
        ("class C extends A {} class A extends C {}", "-"),
        (
            "class C extends A {} class A extends B {} class B extends A { class N {} }",
            "B.N",
        ),
        (
            "interface C extends A, B {} interface A extends B {} \
             interface B extends A { class N {} }",
            "B.N",
        ),
    ] {
        let (mut db, _) = TestDb::single_java(source);
        db.seal_workspace();
        let db = db.db();
        assert_eq!(members(db, class(db, "C")), expected, "{source}");
    }
}

#[test]
fn a_member_type_of_a_class_in_a_body_is_inherited_by_its_access() {
    let (mut db, file) = TestDb::single_java(
        "class Top { private class N {} class K {} }
         class Host { void f() {
           class Open { class N {} }
           class Shut { private class N {} }
           class OfOpen extends Open {}
           class OfShut extends Shut {}
           class OfTop extends Top {}
           interface Face { class N {} }
           class Both extends Open implements Face {}
         } }",
    );
    db.seal_workspace();
    let db = db.db();
    for (name, expected) in [
        ("Open", "Open.N"),
        ("OfOpen", "Open.N"),
        ("Shut", "Shut.N"),
        ("OfShut", "-"),
        ("OfTop", "-"),
        ("Both", "Open.N Face.N"),
    ] {
        assert_eq!(members(db, local(db, file, name)), expected, "{name}");
    }
}

#[test]
fn a_class_in_a_body_has_the_package_of_its_file() {
    let mut db = TestDb::new();
    db.add_java("package p; public class S { class N {} }");
    let (same, _) = db.add_java("package p; class A { void f() { class L extends S {} } }");
    let (other, _) = db.add_java("package q; class A { void f() { class M extends p.S {} } }");
    db.seal_workspace();
    let db = db.db();
    assert_eq!(members(db, local(db, same, "L")), "p.S.N");
    assert_eq!(members(db, local(db, other, "M")), "-");
}

#[test]
fn an_internal_member_type_is_inherited_within_its_module() {
    let mut db = TestDb::new();
    let (_, main) = db.add_kotlin("package p\nopen class S { internal class N }");
    let (_, test) = db.add_kotlin("package p\nclass Friend : S()");
    let (_, apart) = db.add_kotlin("package p\nclass Stranger : S()");
    let (_, java) = db.add_java("package p; class Java extends S {}");
    db.seal_workspace();
    let id = |module: &str| vlie_salsa::CompilationId {
        module: module.into(),
        name: "main".into(),
    };
    let compilations = vlie_salsa::FileCompilations::new(
        db.db(),
        [
            (main, id("main")),
            (test, id("test")),
            (apart, id("apart")),
            (java, id("apart")),
        ]
        .into(),
        [
            (id("main"), vlie_salsa::Compilation::default()),
            (
                id("test"),
                vlie_salsa::Compilation {
                    friend_compilations: vec![id("main")],
                    depends_on: vec![id("main")],
                    ..Default::default()
                },
            ),
            (
                id("apart"),
                vlie_salsa::Compilation {
                    depends_on: vec![id("main")],
                    ..Default::default()
                },
            ),
        ]
        .into(),
    );
    db.db_mut().set_file_compilations(compilations);
    let db = db.db();
    let member = class(db, "p.S.N");
    for (path, reader, inherits) in [
        ("p.Friend", test, true),
        ("p.Stranger", apart, false),
        // The class file of an internal class is public (JVM view).
        ("p.Java", java, true),
    ] {
        let view = ClassViewKey::of_file(db, reader);
        let parent = class(db, path);
        let found = inherited_nested_types_in(db, view, parent, "N");
        assert_eq!(!found.is_empty(), inherits, "{path}");
        assert_eq!(
            is_inherited_nested_accessible(db, view, parent, member, "p"),
            inherits,
            "{path} in a listing of its member types"
        );
    }
}
