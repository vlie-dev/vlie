// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Nested-class merge rules and synthetic member identities.

use std::sync::Arc;
use vlie_declaration_types::ItemLoc;
use vlie_extension_abi::{self as api, Member};
use vlie_extension_declarations::extensions::java_declarations;
use vlie_item_tree::MemberItem;
use vlie_salsa::TestDb;
use vlie_test_mocks::MockExtensionHost;

use crate::plugin_application::same_named;
use crate::support::*;

fn adding(class: api::NestedClassOut) -> [api::PluginOutput; 1] {
    [members([Member::NestedClass(class)])]
}

/// A plugin's nested class of a name and kind the class already has adds its
/// members to that one, as a builder a user started is finished.
#[test]
fn a_nested_class_the_source_declares_takes_the_new_members() {
    let run = plugins(
        "@p.Gen class C { private static class N { int own; } }",
        adding(nested(
            "N",
            vec![
                same_named("made", &[]),
                Member::NestedClass(nested("Deep", vec![same_named("deep", &[])])),
            ],
        )),
    );
    assert_eq!(run.members("C"), ["private static class N"]);
    assert_eq!(
        run.members("C.N"),
        ["int own", "public void made()", "public static class Deep"]
    );
    let n = ItemLoc::top_level(0).nested(0);
    let recorded: Vec<_> = run
        .declarations()
        .synthetic_members()
        .iter()
        .map(|m| (m.class.clone(), m.member_index))
        .collect();
    assert_eq!(recorded, [(n.clone(), 1), (n.clone(), 2), (n.nested(2), 0)]);
}

/// The rule holds for the classes inside: a class two deep that the source
/// declares takes the new members and isn't declared twice.
#[test]
fn a_class_inside_a_merged_class_merges_too() {
    let run = plugins(
        "@p.Gen class C { static class N { static class Deep { void old() {} } } }",
        adding(nested(
            "N",
            vec![Member::NestedClass(nested(
                "Deep",
                vec![same_named("old", &[]), same_named("new_", &[])],
            ))],
        )),
    );
    assert_eq!(run.members("C.N"), ["static class Deep"]);
    assert_eq!(run.members("C.N.Deep"), ["- old()", "public void new_()"]);
    let deep = ItemLoc::top_level(0).nested(0).nested(0);
    let recorded = run.declarations().synthetic_members();
    assert_eq!(recorded.len(), 1);
    assert_eq!((&recorded[0].class, recorded[0].member_index), (&deep, 1));
}

/// Two plugins that each make the same nested class share one.
#[test]
fn a_nested_class_an_earlier_plugin_made_takes_the_new_members() {
    let made = |name: &str| {
        members([Member::NestedClass(nested(
            "N",
            vec![same_named("both", &[]), same_named(name, &[])],
        ))])
    };
    let run = plugins("@p.Gen class C {}", [made("a"), made("b")]);
    assert_eq!(run.members("C"), ["public static class N"]);
    assert_eq!(
        run.members("C.N"),
        ["public void both()", "public void a()", "public void b()"]
    );
}

/// `source` with a nested class `N` that holds `declared`, which the
/// plugin's `N` with `added` merges into: whether the new member stands.
fn stands(header: &str, declared: &str, added: Member) -> bool {
    let run = plugins(
        &format!("@p.Gen class C {{ {header} {{ {declared} }} }}"),
        adding(api::NestedClassOut {
            kind: match header {
                "enum N" => api::NestedKind::Enum,
                _ => api::NestedKind::Class,
            },
            ..nested("N", vec![added])
        }),
    );
    assert_eq!(run.failures(), [""; 0]);
    assert_eq!(run.class("C").members.len(), 1, "{header}");
    let synthetic = run.declarations().synthetic_members().len();
    assert!(synthetic <= 1, "{synthetic} members");
    synthetic == 1
}

/// A method the source writes stands for the plugin's of the same name whose
/// parameters have the same erasure, because javac takes no two such
/// methods (JLS 8.4.2, 8.4.8.3). One that differs is an overload.
#[test]
fn a_method_with_the_same_erasure_is_not_added_again() {
    let typed = |type_params: &[api::TypeParamDecl], types: &[api::Type]| {
        Member::Method(api::MethodOut {
            type_params: type_params.to_vec(),
            ..method("m", types)
        })
    };
    let list = |argument: &str| generic("java.util.List", &[ty(argument)]);
    let bounded = |bound: api::Type| [type_param("X", &[bound])];
    for (declared, added, stands_beside) in [
        ("void m() {}", typed(&[], &[]), false),
        ("void n() {}", typed(&[], &[]), true),
        ("int m() { return 1; }", typed(&[], &[]), false),
        ("void m() {}", typed(&[], &[prim("int")]), true),
        ("void m(int a) {}", typed(&[], &[prim("int")]), false),
        ("void m(int a) {}", typed(&[], &[prim("long")]), true),
        ("void m(int a) {}", typed(&[], &[ty("Integer")]), true),
        (
            "void m(int[] a) {}",
            typed(&[], &[array(prim("int"))]),
            false,
        ),
        (
            "void m(int... a) {}",
            typed(&[], &[array(prim("int"))]),
            false,
        ),
        (
            "void m(int[][] a) {}",
            typed(&[], &[array(prim("int"))]),
            true,
        ),
        ("void m(int[] a) {}", typed(&[], &[prim("int")]), true),
        (
            "void m(String a) {}",
            typed(&[], &[ty("java.lang.String")]),
            false,
        ),
        (
            "void m(java.lang.String a) {}",
            typed(&[], &[ty("String")]),
            false,
        ),
        ("void m(a.S a) {}", typed(&[], &[ty("b.S")]), true),
        (
            "void m(a.Outer.S a) {}",
            typed(&[], &[ty("b.Outer.S")]),
            true,
        ),
        (
            "void m(@q.A String a) {}",
            typed(&[], &[ty("String")]),
            false,
        ),
        // Arguments don't count: `m(List<String>)` and `m(List<Integer>)`
        // clash.
        (
            "void m(java.util.List<String> a) {}",
            typed(&[], &[list("Integer")]),
            false,
        ),
        // A variable erases to its first bound, a method's before its
        // class's, and one without a bound to `Object`.
        (
            "<A> void m(A a) {}",
            typed(&[type_param("B", &[])], &[ty("B")]),
            false,
        ),
        ("<A> void m(A a) {}", typed(&[], &[ty("Object")]), false),
        ("<A> void m(A a) {}", typed(&[], &[ty("A")]), true),
        (
            "<A> void m(A a) {}",
            typed(&bounded(ty("Number")), &[ty("X")]),
            true,
        ),
        (
            "<A extends Number & Runnable> void m(A a) {}",
            typed(&[], &[ty("Number")]),
            false,
        ),
        (
            "<A extends Number & Runnable> void m(A a) {}",
            typed(&[], &[ty("Runnable")]),
            true,
        ),
        (
            "<A extends Number> void m(A[] a) {}",
            typed(&bounded(ty("Number")), &[array(ty("X"))]),
            false,
        ),
        (
            "<A extends B, B extends Number> void m(A a) {}",
            typed(&[], &[ty("Number")]),
            false,
        ),
        ("void m(T a) {}", typed(&[], &[ty("T")]), false),
        ("void m(T a) {}", typed(&[], &[ty("CharSequence")]), false),
        ("void m(T a) {}", typed(&[], &[ty("Object")]), true),
        ("<T> void m(T a) {}", typed(&[], &[ty("T")]), true),
        ("void m(p.T a) {}", typed(&[], &[ty("CharSequence")]), true),
        // A bound that leads back to itself, which javac rejects, still has
        // an answer.
        (
            "<A extends A> void m(A a) {}",
            typed(&[], &[ty("Object")]),
            false,
        ),
        (
            "void m(int a, String b) {}",
            typed(&[], &[prim("int"), ty("Object")]),
            true,
        ),
    ] {
        assert_eq!(
            stands(
                "static class N<T extends CharSequence>",
                declared,
                added.clone()
            ),
            stands_beside,
            "`{declared}` and {added:?}"
        );
    }
}

#[test]
fn nested_merge_erasure_uses_imports_and_enclosing_type_parameters() {
    let run = plugins(
        "package r; import p.X; @p.Gen class C<T extends Number> { class N { void m(X x) {} void bound(T x) {} } }",
        adding(nested(
            "N",
            vec![
                same_named("m", &[ty("q.X")]),
                same_named("m", &[ty("p.X")]),
                same_named("bound", &[ty("java.lang.Number")]),
            ],
        )),
    );
    assert!(run.failures().is_empty());
    assert_eq!(
        run.members("C.N"),
        ["- m(X x)", "- bound(T x)", "public void m(q.X a0)"]
    );
}

#[test]
fn a_constructor_with_the_same_erasure_is_not_added_again() {
    let made = |types: &[api::Type]| Member::Constructor(constructor(types));
    for (declared, added, stands_beside) in [
        ("N() {}", made(&[]), false),
        ("N(int a) {}", made(&[]), true),
        ("N(int a) {}", made(&[prim("int")]), false),
        ("N(T a) {}", made(&[ty("Object")]), false),
        ("<X extends Number> N(X a) {}", made(&[ty("Number")]), false),
        ("void n() {}", made(&[]), true),
    ] {
        assert_eq!(
            stands("static class N<T>", declared, added.clone()),
            stands_beside,
            "`{declared}` and {added:?}"
        );
    }
}

/// A class has one field of a name, and an enum constant is a field
/// (JLS 8.3, 8.9.3). A method or class may share the name.
#[test]
fn a_field_or_constant_of_a_taken_name_is_not_added() {
    let int = |name| Member::Field(field(name, prim("int")));
    for (header, declared, added, stands_beside) in [
        ("class N", "String x;", int("x"), false),
        ("class N", "String x;", int("y"), true),
        ("class N", "void x() {}", int("x"), true),
        ("class N", "class x {}", int("x"), true),
        ("enum N", "X;", constant("X"), false),
        ("enum N", "X;", constant("Y"), true),
        ("enum N", "X;", int("X"), false),
        ("enum N", "X; int Y;", constant("Y"), false),
        ("enum N", "X;", int("Y"), true),
    ] {
        assert_eq!(
            stands(header, declared, added.clone()),
            stands_beside,
            "{header} {{ {declared} }} and {added:?}"
        );
    }
}

/// An enum that merges into one keeps its `values()` and `valueOf(String)`
/// and takes no second pair.
#[test]
fn a_merged_enum_has_its_own_methods_once() {
    let run = plugins(
        "@p.Gen class C { enum N { A } }",
        adding(api::NestedClassOut {
            kind: api::NestedKind::Enum,
            ..nested("N", vec![constant("B")])
        }),
    );
    let names: Vec<_> = run
        .class("C.N")
        .members
        .iter()
        .map(|member| match member {
            MemberItem::Method(m) => m.name.to_string(),
            other => member_text(other),
        })
        .collect();
    assert_eq!(names, ["A", "values", "valueOf", "B"]);
}

/// A nested class of another kind is no class to merge into, so it stands
/// beside the one the source declares, where javac reports the name.
#[test]
fn a_nested_class_of_another_kind_stays_apart() {
    for (declared, kind) in [
        ("interface N {}", api::NestedKind::Class),
        ("class N {}", api::NestedKind::Interface),
        ("class N {}", api::NestedKind::Enum),
        ("record N() {}", api::NestedKind::Class),
    ] {
        let run = plugins(
            &format!("@p.Gen class C {{ {declared} }}"),
            adding(api::NestedClassOut {
                kind,
                ..nested("N", Vec::new())
            }),
        );
        assert_eq!(run.failures(), [""; 0]);
        assert_eq!(run.class("C").members.len(), 2, "{declared} and {kind:?}");
    }
}

/// What a plugin adds to the class itself stands beside what is there, for
/// the plugin decides that, and javac reports two of a kind.
#[test]
fn a_member_of_the_class_itself_is_added_as_written() {
    let run = plugins(
        "@p.Gen class C { void m() {} int f; }",
        [members([
            same_named("m", &[]),
            Member::Field(field("f", prim("int"))),
        ])],
    );
    assert_eq!(
        run.members("C"),
        ["- m()", "int f", "public void m()", "private int f"]
    );
}

/// A class a plugin makes an addition to is found where nested classes of an
/// already changed class are, and a class without a name has none.
#[test]
fn nested_classes_change_in_place() {
    let (mut db, file) = TestDb::single_java(concat!(
        "@p.Gen class C { int before; @p.Gen static class In { int x; } void after() {} }\n",
        "class { @p.Gen class Lost {} }\n",
    ));
    let host = Arc::new(MockExtensionHost::new(vec![extension("one", &["p.Gen"])]));
    for class in ["C", "In"] {
        host.script("one", class, Ok(members([same_named("made", &[])])));
    }
    install(&mut db, &host);
    let declarations = java_declarations(db.db(), file);
    assert!(declarations.failures().is_empty());
    let texts = |path| -> Vec<String> {
        class(&declarations.tree, path)
            .members
            .iter()
            .map(member_text)
            .collect()
    };
    assert_eq!(
        texts("C"),
        [
            "int before",
            "@p.Gen static class In",
            "- after()",
            "public void made()"
        ]
    );
    assert_eq!(texts("C.In"), ["int x", "public void made()"]);
    assert_eq!(
        host.recorded_calls(),
        [("one".into(), "C".into()), ("one".into(), "In".into())]
    );
}

#[test]
fn nested_merge_erasure_respects_each_java_classifier_scope() {
    let run = plugins(
        "package r; @p.Gen class C<T extends X> { class X {} class N { void bound(T t) {} } class M { static class T {} void member(T t) {} } } class X {}",
        [members([
            Member::NestedClass(nested(
                "N",
                vec![
                    same_named("bound", &[ty("r.X")]),
                    same_named("bound", &[ty("r.C.X")]),
                ],
            )),
            Member::NestedClass(nested(
                "M",
                vec![
                    same_named("member", &[ty("r.C.M.T")]),
                    same_named("member", &[ty("r.X")]),
                ],
            )),
        ])],
    );
    assert!(run.failures().is_empty());
    assert_eq!(
        run.members("C.N"),
        ["- bound(T t)", "public void bound(r.C.X a0)"]
    );
    assert_eq!(
        run.members("C.M"),
        [
            "static class T",
            "- member(T t)",
            "public void member(r.X a0)"
        ]
    );
}

#[test]
fn nested_merge_erasure_sees_generated_classifiers() {
    let first = members([Member::NestedClass(nested(
        "N",
        vec![
            Member::NestedClass(nested("Helper", vec![])),
            same_named("m", &[ty("Helper")]),
        ],
    ))]);
    let second = members([Member::NestedClass(nested(
        "N",
        vec![
            same_named("m", &[ty("C.N.Helper")]),
            same_named("m", &[ty("q.Helper")]),
        ],
    ))]);
    let run = plugins("@p.Gen class C {}", [first, second]);
    assert!(run.failures().is_empty());
    assert_eq!(
        run.members("C.N"),
        [
            "public static class Helper",
            "public void m(Helper a0)",
            "public void m(q.Helper a0)"
        ]
    );
}
