// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::support::{assert_kinds, cases, diagnostic_text, run};
use vlie_analysis_declarations_java::context::*;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_test_mocks::TestDb;

#[test]
fn receiver_parameter_checks_array_varargs_and_static_enclosing_scopes() {
    cases(
        ReceiverParameterCheck,
        &[
            (
                "class A { void f(A... this) {} }",
                &[K::JIncorrectReceiverType],
            ),
            (
                "class A { void f(A[] this) {} }",
                &[K::JIncorrectReceiverType],
            ),
            (
                "class A<T> { void f(T this) {} }",
                &[K::JIncorrectReceiverType],
            ),
            (
                "class A<T> { void f(A<?> this) {} }",
                &[K::JIncorrectReceiverType],
            ),
            (
                "class A<T> { void f(A<int[]> this) {} }",
                &[K::JIncorrectReceiverType],
            ),
            (
                "class Outer { class Inner { Inner(Outer... Outer.this) {} } }",
                &[K::IncorrectConstructorReceiver],
            ),
            (
                "interface Outer { class Inner { Inner(Outer Outer.this) {} } }",
                &[K::NonStaticReferenceFromStaticContext],
            ),
            (
                "class Outer { static void f() { class Local { Local(Outer Outer.this) {} } } }",
                &[K::NonStaticReferenceFromStaticContext],
            ),
            (
                "class Outer { void f() { class Local { Local(Outer Outer.this) {} void ok(Local this) {} void bad(Outer this) {} } } }",
                &[K::JIncorrectReceiverType],
            ),
            (
                "class Outer { Object x = new Object() { void ok() {} }; }",
                &[],
            ),
        ],
    );
}

#[test]
fn static_context_checks_generic_outer_inner_classes_and_shadowing() {
    let source = "\
        class Outer<T> { \
            class Inner {} \
            static void direct() { Inner bad = null; } \
            static void shadowedByLocal() { class Inner {} Inner good = null; } \
            static class Sub<U> extends Outer<U> { Inner inherited = null; } \
            static void localInherited() { class LocalSub extends Outer<Object> { Inner good = null; } } \
            <M> void methodVars() { \
                enum E { ONE; M badEnum = null; } \
                interface I { M badIntf(); } \
            } \
        }";
    let (mut db, file) = TestDb::single_java(source);
    db.add_java("package java.lang; public class Object {}");
    db.seal_workspace();
    let found = run(&db, file, StaticContextTypeCheck);
    assert_kinds(
        &found,
        &[
            K::NonStaticReferenceFromStaticContext,
            K::NonStaticReferenceFromStaticContext,
            K::NonStaticReferenceFromStaticContext,
        ],
        source,
    );
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["Outer.Inner", "M", "M"]
    );
}

#[test]
fn this_assignment_rejects_compound_and_postfix_forms_while_ignoring_unary_minus() {
    cases(
        AssignmentToThisCheck,
        &[
            (
                "class A { void f() { this += null; } }",
                &[K::AssignmentToThis],
            ),
            ("class A { void f() { this--; } }", &[K::AssignmentToThis]),
            ("class A { void f() { ++this; } }", &[K::AssignmentToThis]),
            (
                "class A { void f() { int x = -this; int y = +this; } }",
                &[],
            ),
        ],
    );
}

#[test]
fn local_class_instantiation_allows_member_shadowing_and_static_local_records_or_enums() {
    cases(
        LocalClassStaticInstantiationCheck,
        &[
            (
                "class A { void f() { class L {} class Sub { static class L {} static void g() { new L(); } } } }",
                &[],
            ),
            (
                "class Base { static class L {} } class A { void f() { class L {} class Sub extends Base { static void g() { new L(); } } } }",
                &[],
            ),
            (
                "interface IBase { class L {} } class A { void f() { class L {} class Mid { static class Sub implements IBase { void g() { new L(); } } } } }",
                &[],
            ),
            (
                "class Base { static class L {} } class A { void f() { class L {} Object o = new Base() { static void g() { new L(); } }; } }",
                &[],
            ),
            (
                "class Base { private static class L {} } class A { void f() { class L {} class Sub extends Base { static void g() { new L(); } } } }",
                &[K::LocalClassFromStaticContext],
            ),
            (
                "interface I1 { class L {} } interface I2 { class L {} } class A { void f() { class L {} class Sub implements I1, I2 { static void g() { new L(); } } } }",
                &[],
            ),
            (
                "class Outer { class Inner {} } class A { void f() { class L {} class Sub { static void g(Outer o) { Object x = o.new Inner() { void h() { new L(); } }; } } } }",
                &[K::LocalClassFromStaticContext],
            ),
            (
                "class A { void f() { record R() {} enum E { ONE } class Sub { static void g() { new R(); } } } }",
                &[],
            ),
            (
                "class A { void f() { class L { static Object x = new L(); static { new L(); } interface I { default Object g() { return new L(); } } } } }",
                &[
                    K::LocalClassFromStaticContext,
                    K::LocalClassFromStaticContext,
                    K::LocalClassFromStaticContext,
                ],
            ),
        ],
    );
}

#[test]
fn superclass_enclosing_instance_distinguishes_static_code_implicit_constructors_and_subclasses() {
    let source = "\
        class Outer { \
            class Inner {} \
            static void inStaticMethod() { \
                class LocalSub extends Inner {} \
                Object anon = new Inner() {}; \
            } \
            static class StaticSub extends Inner { \
                StaticSub() {} \
            } \
        } \
        class SubOuter extends Outer { \
            class ValidChild extends Inner {} \
        } \
        class BrokenOuter extends Missing { \
            class UnknownChild extends Outer.Inner {} \
        }";
    let (mut db, file) = TestDb::single_java(source);
    db.add_java("package java.lang; public class Object {}");
    db.seal_workspace();
    let found = run(&db, file, SuperclassEnclosingInstanceCheck);
    assert_kinds(
        &found,
        &[
            K::NonStaticReferenceFromStaticContext,
            K::EnclosingInstanceRequired,
            K::NoEnclosingInstanceInScope,
        ],
        source,
    );
    assert_eq!(found[0].args[0], "this");
    assert_eq!(diagnostic_text(source, &found[0]), "class");
    assert_eq!(found[1].args[0], "Inner");
    assert_eq!(diagnostic_text(source, &found[1]), "new");
    assert_eq!(found[2].args[0], "Outer");
    assert_eq!(diagnostic_text(source, &found[2]), "{");
}
