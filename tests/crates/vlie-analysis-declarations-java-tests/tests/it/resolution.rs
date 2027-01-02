// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::support::{assert_kinds, cases, run, set_release};
use vlie_analysis_declarations_java::resolution::JavaUnresolvedDeclarationTypeCheck;
use vlie_core::JavaVersion;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_test_mocks::TestDb;

#[test]
fn declaration_resolution_respects_type_parameters_and_real_declarations() {
    cases(
        JavaUnresolvedDeclarationTypeCheck,
        &[
            ("class A { Missing value; }", &[K::UnresolvedTypeRef]),
            ("class A<T> { T value; }", &[]),
            ("class A { A f(A value) { return value; } }", &[]),
            (
                "class A { Missing f() { return null; } }",
                &[K::UnresolvedTypeRef],
            ),
            (
                "class A { void f() { Missing value; } }",
                &[K::UnresolvedTypeRef],
            ),
            ("class A { void f() { new Missing(); } }", &[]),
            ("class A { class Inner {} A.Inner value; }", &[]),
        ],
    );
}

#[test]
fn variable_type_resolution_changes_with_java_release() {
    let source = "class A { void f() { var x = 1; } }";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    set_release(&mut db, JavaVersion(8));
    assert_kinds(
        &run(&db, file, JavaUnresolvedDeclarationTypeCheck),
        &[K::UnresolvedTypeRef],
        source,
    );
    set_release(&mut db, JavaVersion(10));
    assert!(run(&db, file, JavaUnresolvedDeclarationTypeCheck).is_empty());
}

#[test]
fn declaration_resolution_revalidates_when_a_missing_type_is_added_or_removed() {
    let (mut db, file) = TestDb::single_java("class A { B value; }");
    let (other, _) = db.add_java("class C {}");
    db.seal_workspace();
    let one = run(&db, file, JavaUnresolvedDeclarationTypeCheck);
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].kind, K::UnresolvedTypeRef);
    assert_eq!(one[0].args[0].as_str(), "B");
    db.set_file_text(other, "class B {}");
    assert!(run(&db, file, JavaUnresolvedDeclarationTypeCheck).is_empty());
    db.set_file_text(other, "class C {}");
    assert_eq!(run(&db, file, JavaUnresolvedDeclarationTypeCheck), one);
}

#[test]
fn qualified_missing_member_reports_the_first_unresolved_segment() {
    let source = "package p; class Outer { class Inner {} } class Use { p.Outer.Missing.More a; Outer.Inner.Absent b; }";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    let found = run(&db, file, JavaUnresolvedDeclarationTypeCheck);
    assert_kinds(&found, &[K::UnresolvedTypeRef; 2], source);
    for (diagnostic, name) in found.iter().zip(["Missing", "Absent"]) {
        assert_eq!(diagnostic.args[0], name);
        assert_eq!(
            crate::support::diagnostic_text(source, diagnostic).trim(),
            name
        );
    }
}

#[test]
fn member_lookup_distinguishes_ambiguity_from_a_missing_member() {
    let source = "interface Left { class Item {} } interface Right { class Item {} } class Both implements Left, Right { Item simple; Both.Item qualified; Left.Item exact; }";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    let found = run(&db, file, JavaUnresolvedDeclarationTypeCheck);
    assert_kinds(&found, &[K::AmbiguousReference; 2], source);
    assert_eq!(
        crate::support::diagnostic_text(source, &found[0]).trim(),
        "Item"
    );
    assert_eq!(
        crate::support::diagnostic_text(source, &found[1]).trim(),
        ".Item"
    );
}

#[test]
fn unknown_supertype_suppresses_missing_qualified_member_until_resolved() {
    let source = "class Outer extends Base {} class Use { Outer.Item value; }";
    let (mut db, file) = TestDb::single_java(source);
    let (parent, _) = db.add_java("class Other {}");
    db.seal_workspace();
    let first = run(&db, file, JavaUnresolvedDeclarationTypeCheck);
    assert_kinds(&first, &[K::UnresolvedTypeRef], source);
    assert_eq!(first[0].args[0], "Base");
    db.set_file_text(parent, "class Base {}");
    let second = run(&db, file, JavaUnresolvedDeclarationTypeCheck);
    assert_kinds(&second, &[K::UnresolvedTypeRef], source);
    assert_eq!(second[0].args[0], "Item");
    db.set_file_text(parent, "class Base { class Item {} }");
    assert!(run(&db, file, JavaUnresolvedDeclarationTypeCheck).is_empty());
}

#[test]
fn old_var_can_name_a_declaration_and_modern_var_cannot_take_type_arguments() {
    let source = "class var<T> {} class Use { void f() { var<Use> value = null; } }";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    set_release(&mut db, JavaVersion(8));
    assert!(run(&db, file, JavaUnresolvedDeclarationTypeCheck).is_empty());
    set_release(&mut db, JavaVersion(17));
    let found = run(&db, file, JavaUnresolvedDeclarationTypeCheck);
    assert_kinds(&found, &[K::IllegalReferenceToRestrictedType], source);
    assert_eq!(found[0].args[0], "var");
}

#[test]
fn unresolved_permits_clause_is_only_attributed_on_supported_releases() {
    let source = "sealed class Base permits Absent {}";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    set_release(&mut db, JavaVersion(8));
    assert!(run(&db, file, JavaUnresolvedDeclarationTypeCheck).is_empty());
    set_release(&mut db, JavaVersion(17));
    let found = run(&db, file, JavaUnresolvedDeclarationTypeCheck);
    assert_kinds(&found, &[K::UnresolvedTypeRef], source);
    assert_eq!(found[0].args[0], "Absent");
}

#[test]
fn body_local_types_resolve_only_in_their_lexical_scope() {
    cases(
        JavaUnresolvedDeclarationTypeCheck,
        &[
            (
                "class A { void f() { class Local { class Nested {} } Local.Nested value; } }",
                &[],
            ),
            (
                "class A { void f() { class Local {} } Local field; }",
                &[K::UnresolvedTypeRef],
            ),
            (
                "class A { A o = new A() { class Local {} Local field; }; }",
                &[],
            ),
            (
                "class A { void f() { { class Local {} } Local value; } }",
                &[K::UnresolvedTypeRef],
            ),
            (
                "class A { void f(int n) { switch (n) { case 0: class Local { class Nested {} } Local a; Local.Nested b; break; default: break; } } }",
                &[],
            ),
            (
                "class A { void f(int n) { switch (n) { case 0: Local before; class Local {} Local after; break; case 1: Local nextGroup; break; } } }",
                &[K::UnresolvedTypeRef, K::UnresolvedTypeRef],
            ),
        ],
    );
}

#[test]
fn local_inherited_member_type_names_are_deferred_to_body_resolution() {
    let source =
        "class Use { void f() { class Local extends Parent { Item own; } Local.Item selected; } }";
    let (mut db, file) = TestDb::single_java(source);
    let (parent, _) = db.add_java("class Parent { class Item {} }");
    db.seal_workspace();
    assert!(run(&db, file, JavaUnresolvedDeclarationTypeCheck).is_empty());
    db.set_file_text(parent, "class Parent {}");
    assert!(run(&db, file, JavaUnresolvedDeclarationTypeCheck).is_empty());
    db.set_file_text(parent, "class Parent { class Item {} }");
    assert!(run(&db, file, JavaUnresolvedDeclarationTypeCheck).is_empty());
}

#[test]
fn type_variable_qualified_selection_reports_missing_bound_member_outside_own_header() {
    let source = "\
        class Base { static class Found {} } \
        class Box<E> {} \
        class OwnHeader<T extends Base> extends Box<T.Missing> { \
            T.Found ok; \
            T.Absent missingInField; \
        }";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    let found = run(&db, file, JavaUnresolvedDeclarationTypeCheck);
    assert_kinds(&found, &[K::UnresolvedTypeRef], source);
    assert_eq!(found[0].args[0], "Absent");
    let dot_offset = usize::from(found[0].reported_at());
    assert!(source[dot_offset..].starts_with(".Absent"));
}

#[test]
fn array_types_standing_as_values_and_local_declaration_owners_are_resolved() {
    cases(
        JavaUnresolvedDeclarationTypeCheck,
        &[
            (
                "class A { void f() { int x = Nope[] + 1; } }",
                &[K::UnresolvedTypeRef],
            ),
            ("class A { void f() { Nope[]; } }", &[K::UnresolvedTypeRef]),
            (
                "class Object {} class A { void f() { Object c = Nope[].class; } }",
                &[],
            ),
            ("enum E extends Missing {}", &[]),
            (
                "record R(Missing comp) extends AlsoMissing {}",
                &[K::UnresolvedTypeRef],
            ),
            (
                "interface Fn { void apply(A x); } class A { void f(A[] xs) { Fn g = (Missing1 x) -> {}; for (Missing2 item : xs) {} try {} catch (Missing3 e) {} } }",
                &[
                    K::UnresolvedTypeRef,
                    K::UnresolvedTypeRef,
                    K::UnresolvedTypeRef,
                ],
            ),
            (
                "class Box<T> {} class A { void f() { new Box<Missing>(); } }",
                &[K::UnresolvedTypeRef],
            ),
        ],
    );
}
