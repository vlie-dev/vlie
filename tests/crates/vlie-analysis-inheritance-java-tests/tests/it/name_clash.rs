// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_inheritance_java::name_clash::InheritedNameClashCheck;
use vlie_diagnostics::DiagnosticKind::*;

use crate::{expect, run, selected_text};

#[test]
fn inherited_erasure_clashes_with_a_distinct_signature() {
    let source = "class Box<T> {} class A {} class B {} class S { void m(Box<A> a) {} } class C extends S { void m(Box<B> b) {} }";
    let found = run(InheritedNameClashCheck, source);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, InheritedNameClash);
    // The raw stage range includes the name node's leading trivia.
    assert_eq!(selected_text(source, &found[0]), " m");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.rfind(" m(").unwrap()
    );
    assert_eq!(found[0].args[1], "S");
    expect(
        InheritedNameClashCheck,
        "class Box<T> {} class A {} class S { void m(Box<A> a) {} } class C extends S { void m(Box<A> b) {} }",
        &[],
    );
    expect(
        InheritedNameClashCheck,
        "class Box<T> {} class A {} class S { void m(Box<A> a) {} } class C extends S { void m(int a) {} }",
        &[],
    );
}

#[test]
fn static_clashes_are_distinct_from_instance_clashes() {
    expect(
        InheritedNameClashCheck,
        "class Box<T> {} class A {} class B {} class S { static void m(Box<A> a) {} } class C extends S { static void m(Box<B> b) {} }",
        &[InheritedStaticNameClash],
    );
    expect(
        InheritedNameClashCheck,
        "class Box<T> {} class A {} class S { static void m(Box<A> a) {} } class C extends S { static void m(Box<A> b) {} }",
        &[],
    );
}

#[test]
fn generic_method_type_variables_are_compared_by_position() {
    expect(
        InheritedNameClashCheck,
        "class S { <T> void m(T t) {} } class C extends S { <U> void m(U u) {} }",
        &[],
    );
    expect(
        InheritedNameClashCheck,
        "class A {} class S<T> { void m(T t) {} } class C extends S<A> { void m(A a) {} }",
        &[],
    );
    expect(
        InheritedNameClashCheck,
        "class S { void m(Missing value) {} } class C extends S { void m(int a) {} }",
        &[],
    );
}

#[test]
fn override_can_make_two_inherited_erased_signatures_clash() {
    expect(
        InheritedNameClashCheck,
        "class A {} class B {} interface L<T> { void m(T t); } interface R<T> { void m(T t); } abstract class C implements L<A>,R<B> { public void m(A a) {} }",
        &[InheritedMethodsNameClash],
    );
    expect(
        InheritedNameClashCheck,
        "class A {} interface L<T> { void m(T t); } interface R<T> { void m(T t); } abstract class C implements L<A>,R<A> { public void m(A a) {} }",
        &[],
    );
}

#[test]
fn bounds_are_compared_as_a_set_after_renaming_type_parameters() {
    expect(
        InheritedNameClashCheck,
        "interface A {} interface B {} class Parent { <T extends Object & A & B> void m(T t) {} } class Child extends Parent { <U extends Object & B & A> void m(U t) {} }",
        &[],
    );
    expect(
        InheritedNameClashCheck,
        "interface A {} interface B {} class Parent { <T extends Object & A> void m(T t) {} } class Child extends Parent { <U extends Object & B> void m(U t) {} }",
        &[InheritedNameClash],
    );
}

#[test]
fn inaccessible_and_unrelated_overloads_leave_other_clashes_checkable() {
    expect(
        InheritedNameClashCheck,
        "class Box<T> {} class A {} class B {} class Parent { private void m(Box<A> a) {} } class Child extends Parent { void m(Box<B> b) {} }",
        &[],
    );
    expect(
        InheritedNameClashCheck,
        "class Box<T> {} class A {} class B {} class Parent { void m(Missing p) {} void m(Box<A> a) {} } class Child extends Parent { void m(Box<B> b) {} }",
        &[InheritedNameClash],
    );
}

#[test]
fn clash_updates_when_the_inherited_signature_changes() {
    let mut db = crate::database();
    db.add_java("package p; class Box<T> {} class A {} class B {} ");
    let (parent, _) = db.add_java("package p; class Parent { void m(Box<A> a) {} }");
    let source = "package p; class Child extends Parent { void m(Box<B> b) {} }";
    let (child, _) = db.add_java(source);
    let found = crate::check_file(&mut db, child, InheritedNameClashCheck, &[]);
    crate::assert_kinds(&found, &[InheritedNameClash], source);
    db.set_file_text(parent, "package p; class Parent { void m(Box<B> a) {} }");
    assert!(crate::check_file(&mut db, child, InheritedNameClashCheck, &[]).is_empty());
}

#[test]
fn inherited_binary_generic_methods_keep_their_declared_erasure_and_substituted_signature() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };

    let boxed = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Box",
        signature: Some("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
        ..Default::default()
    });
    let a = class_file_bytes(&ClassFileSpec {
        internal_name: "p/A",
        ..Default::default()
    });
    let b = class_file_bytes(&ClassFileSpec {
        internal_name: "p/B",
        ..Default::default()
    });
    let parent = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Parent",
        methods: &[ClassMemberSpec {
            name: "m",
            descriptor: "(Lp/Box;)V",
            signature: Some("(Lp/Box<Lp/A;>;)V"),
            access_flags: 0x0101,
            ..Default::default()
        }],
        ..Default::default()
    });
    let mut db = crate::database();
    install_class_archive(
        &mut db,
        "clash",
        &[
            ("p/Box.class", &boxed),
            ("p/A.class", &a),
            ("p/B.class", &b),
            ("p/Parent.class", &parent),
        ],
    );
    let source = "class Child extends p.Parent { public void m(p.Box<p.B> input) {} }";
    let (file, _) = db.add_java(source);
    let found = crate::check_file(&mut db, file, InheritedNameClashCheck, &[]);
    crate::assert_kinds(&found, &[InheritedNameClash], source);
    assert_eq!(found[0].args[1], "Parent");
    db.set_file_text(
        file,
        "class Child extends p.Parent { public void m(p.Box<p.A> input) {} }",
    );
    assert!(crate::check_file(&mut db, file, InheritedNameClashCheck, &[]).is_empty());
}

#[test]
fn inherited_name_clashes_compare_array_and_variable_arity_erasure() {
    for parameter in ["Box<B>[] values", "Box<B>... values"] {
        let source = format!(
            "class Box<T> {{}} class A {{}} class B {{}} class Parent {{ void m(Box<A>... values) {{}} }} class Child extends Parent {{ void m({parameter}) {{}} }}"
        );
        let found = run(InheritedNameClashCheck, &source);
        crate::assert_kinds(&found, &[InheritedNameClash], &source);
        assert_eq!(found[0].args[1], "Parent");
    }
    expect(
        InheritedNameClashCheck,
        "class Box<T> {} class A {} class Parent { void m(Box<A>... values) {} } class Child extends Parent { void m(Box<A>[] values) {} }",
        &[],
    );
}

#[test]
fn inaccessible_package_private_and_accessible_protected_erasure_conflicts_differ() {
    let mut db = crate::database();
    db.add_java("package lib; public class Box<T> {}");
    db.add_java("package java.lang; public class String {}");
    let (parent, _) = db.add_java("package lib; public class Parent { void m(Box<String> s) {} }");
    let source = "package app; class Child extends lib.Parent { void m(lib.Box<Object> s) {} }";
    let (file, _) = db.add_java(source);
    assert!(crate::check_file(&mut db, file, InheritedNameClashCheck, &[]).is_empty());
    db.set_file_text(
        parent,
        "package lib; public class Parent { protected void m(Box<String> s) {} }",
    );
    let found = crate::check_file(&mut db, file, InheritedNameClashCheck, &[]);
    crate::assert_kinds(&found, &[InheritedNameClash], source);
    assert_eq!(found[0].args[1], "Parent");
}

#[test]
fn inherited_name_clashes_cover_local_and_anonymous_method_bodies() {
    let source = "class Box<T> {} class A {} class B {} interface Base { void m(Box<A> a); } class C { void f() { abstract class Local implements Base { public void m(int n) {} public void m(Box<B> b) {} } Base anon = new Base() { public void m(Box<B> b) {} }; } }";
    let found = run(InheritedNameClashCheck, source);
    crate::assert_kinds(&found, &[InheritedNameClash; 2], source);
    assert!(
        found
            .iter()
            .all(|d| d.args[1] == "Base" && selected_text(source, d).trim() == "m")
    );
    assert!(usize::from(found[0].range.start()) > source.find("m(int n)").unwrap());
    assert!(usize::from(found[1].range.start()) > source.find("new Base()").unwrap());
}

#[test]
fn inherited_name_clash_reports_record_and_enum_methods_without_synthetic_members() {
    let source = "class Box<T> {} class A {} class B {} interface Base { void m(Box<A> a); } record R(int n) implements Base { public void m(Box<B> b) {} } enum E implements Base { VALUE { public void m(Box<B> b) {} }; }";
    let found = run(InheritedNameClashCheck, source);
    crate::assert_kinds(&found, &[InheritedNameClash; 2], source);
    assert!(found.iter().all(|d| d.args[1] == "Base"));
    assert!(usize::from(found[0].range.start()) > source.find("record R").unwrap());
    assert!(usize::from(found[1].range.start()) > source.find("VALUE").unwrap());
}

#[test]
fn inherited_name_clash_checks_own_and_inherited_local_type_parameters() {
    let source = "class Box<T> {} class A {} class B {} class C { void f() { class LocalBase { void m(Box<A> a) {} } class Local extends LocalBase { void m(Box<B> b) {} } class Clear extends LocalBase { void m(Box<A> a) {} } } }";
    let found = run(InheritedNameClashCheck, source);
    crate::assert_kinds(&found, &[InheritedNameClash], source);
    assert_eq!(found[0].args[1], "LocalBase");
    assert!(usize::from(found[0].range.start()) < source.find("class Clear").unwrap());
}

#[test]
fn local_body_overrides_with_a_valid_subsignature_do_not_clash() {
    expect(
        InheritedNameClashCheck,
        "class Box<T> {} class A {} interface Base { void m(Box<A> a); } class C { void f() { class Local implements Base { public void m(Box<A> a) {} } Base anon = new Base() { public void m(Box<A> a) {} }; } }",
        &[],
    );
}

#[test]
fn body_local_static_methods_clash_with_inherited_static_erasure() {
    let source = "class Box<T> {} class A {} class B {} class Host { void f() { class Parent { static void m(Box<A> a) {} } class Local extends Parent { static void m(Box<B> b) {} } } }";
    let found = run(InheritedNameClashCheck, source);
    crate::assert_kinds(&found, &[InheritedStaticNameClash], source);
    assert_eq!(found[0].args[1], "Parent");
}

#[test]
fn local_body_override_can_expose_two_inherited_erasure_clashes() {
    let source = "class A {} class B {} interface L<T> { void m(T t); } interface R<T> { void m(T t); } class Host { void f() { abstract class Local implements L<A>,R<B> { public void m(A a) {} } } }";
    let found = run(InheritedNameClashCheck, source);
    crate::assert_kinds(&found, &[InheritedMethodsNameClash], source);
    assert_eq!(selected_text(source, &found[0]).trim(), "m");
}

#[test]
fn inherited_name_clash_revalidates_when_binary_generic_signature_changes() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };
    let mut db = crate::database();
    db.add_java("package p; public class Box<T> {}");
    db.add_java("package p; public class A {}");
    db.add_java("package p; public class B {}");
    let source = "class Child extends p.Parent { public void m(p.Box<p.B> input) {} }";
    let (file, _) = db.add_java(source);
    for (signature, expected) in [
        ("(Lp/Box<Lp/A;>;)V", &[InheritedNameClash][..]),
        ("(Lp/Box<Lp/B;>;)V", &[][..]),
        ("(Lp/Box<Lp/A;>;)V", &[InheritedNameClash][..]),
    ] {
        let bytes = class_file_bytes(&ClassFileSpec {
            internal_name: "p/Parent",
            methods: &[ClassMemberSpec {
                name: "m",
                descriptor: "(Lp/Box;)V",
                signature: Some(signature),
                access_flags: 0x0101,
                ..Default::default()
            }],
            ..Default::default()
        });
        install_class_archive(&mut db, "clash-edit", &[("p/Parent.class", &bytes)]);
        let found = crate::check_file(&mut db, file, InheritedNameClashCheck, &[]);
        crate::assert_kinds(&found, expected, source);
    }
}

#[test]
fn inherited_name_clash_revalidates_when_a_binary_member_becomes_accessible() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };
    let mut db = crate::database();
    db.add_java("package p; public class Box<T> {}");
    db.add_java("package p; public class A {}");
    db.add_java("package p; public class B {}");
    let source = "package q; class Child extends p.Parent { public void m(p.Box<p.B> input) {} }";
    let (file, _) = db.add_java(source);
    for (access_flags, expected) in [
        (0x0000, &[][..]),
        (0x0004, &[InheritedNameClash][..]),
        (0x0002, &[][..]),
        (0x0001, &[InheritedNameClash][..]),
    ] {
        let bytes = class_file_bytes(&ClassFileSpec {
            internal_name: "p/Parent",
            methods: &[ClassMemberSpec {
                name: "m",
                descriptor: "(Lp/Box;)V",
                signature: Some("(Lp/Box<Lp/A;>;)V"),
                access_flags,
                ..Default::default()
            }],
            ..Default::default()
        });
        install_class_archive(
            &mut db,
            "clash-visibility-edit",
            &[("p/Parent.class", &bytes)],
        );
        let found = crate::check_file(&mut db, file, InheritedNameClashCheck, &[]);
        crate::assert_kinds(&found, expected, source);
    }
}

#[test]
fn superclass_and_superinterface_erasure_clashes_cover_private_and_interface_methods() {
    let source = "class Box<T> {} class A {} class B {} interface SuperI { void m(Box<A> a); } interface SubI extends SuperI { void m(Box<B> b); } class Parent { void inst(Box<A> a) {} static void stat(Box<A> a) {} } class Child extends Parent { private void inst(Box<B> b) {} private static void stat(Box<B> b) {} }";
    let found = run(InheritedNameClashCheck, source);
    crate::assert_kinds(
        &found,
        &[
            InheritedNameClash,
            InheritedNameClash,
            InheritedStaticNameClash,
        ],
        source,
    );
    assert_eq!(&*found[0].args, ["m", "SuperI"]);
    assert_eq!(&*found[1].args, ["inst", "Parent"]);
    assert_eq!(&*found[2].args, ["stat", "Parent"]);
}

#[test]
fn inherited_methods_without_local_declaration_do_not_report_declared_method_clash() {
    expect(
        InheritedNameClashCheck,
        "class Box<T> {} class A {} class B {} interface L { void m(Box<A> a); } interface R { void m(Box<B> b); } abstract class Empty implements L, R {} abstract class Unrelated implements L, R { void other() {} }",
        &[],
    );
    let bridge = "class A {} class Base { public void put(Object x) {} } interface Sink<T> { void put(T x); } class Child extends Base implements Sink<A> { public void put(A x) {} }";
    let found = run(InheritedNameClashCheck, bridge);
    crate::assert_kinds(&found, &[InheritedMethodsNameClash], bridge);
    assert_eq!(found[0].args[0], "put");
    assert_eq!(found[0].args[1], "Sink");
    assert_eq!(found[0].args[2], "Base");
}

#[test]
fn generic_method_arity_and_parameter_position_mismatches_trigger_inherited_clashes() {
    let arity = "class Parent { <T> void m(T a, T b) {} } class Child extends Parent { <T, U> void m(T a, U b) {} }";
    let found = run(InheritedNameClashCheck, arity);
    crate::assert_kinds(&found, &[InheritedNameClash], arity);
    assert_eq!(&*found[0].args, ["m", "Parent"]);

    let swapped = "class Box<T> {} class Parent { <T, U> void m(Box<T> a, Box<U> b) {} } class Child extends Parent { <T, U> void m(Box<U> a, Box<T> b) {} }";
    let found = run(InheritedNameClashCheck, swapped);
    crate::assert_kinds(&found, &[InheritedNameClash], swapped);
    assert_eq!(&*found[0].args, ["m", "Parent"]);

    expect(
        InheritedNameClashCheck,
        "class Box<T> {} class Parent { <T, U> void m(Box<T> a, Box<U> b) {} } class Child extends Parent { <X, Y> void m(Box<X> a, Box<Y> b) {} }",
        &[],
    );
}

#[test]
fn static_and_instance_mismatch_leaves_inherited_name_clash_silent() {
    use vlie_analysis_inheritance_java::inheritance::OverrideRulesCheck;

    let source = "class Box<T> {} class A {} class B {} class ParentStatic { static void m(Box<A> a) {} } class ChildInstance extends ParentStatic { void m(Box<B> b) {} } class ParentInstance { void m(Box<A> a) {} } class ChildStatic extends ParentInstance { static void m(Box<B> b) {} }";
    expect(InheritedNameClashCheck, source, &[]);
    expect(
        OverrideRulesCheck,
        source,
        &[InstanceMethodOverridesStatic, StaticMethodHidesInstance],
    );
}

#[test]
fn inherited_methods_name_clash_revalidates_when_second_superinterface_is_edited() {
    let mut db = crate::database();
    db.add_java("package p; class A {} interface L<T> { void m(T t); }");
    let (right, _) = db.add_java("package p; interface R { void m(Object o); }");
    let source = "package p; abstract class C implements L<A>, R { public void m(A a) {} }";
    let (child, _) = db.add_java(source);
    crate::assert_kinds(
        &crate::check_file(&mut db, child, InheritedNameClashCheck, &[]),
        &[InheritedMethodsNameClash],
        source,
    );
    db.set_file_text(right, "package p; interface R { void m(A a); }");
    assert!(crate::check_file(&mut db, child, InheritedNameClashCheck, &[]).is_empty());
    db.set_file_text(right, "package p; interface R { void m(Object o); }");
    crate::assert_kinds(
        &crate::check_file(&mut db, child, InheritedNameClashCheck, &[]),
        &[InheritedMethodsNameClash],
        source,
    );
}
