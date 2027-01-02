// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::support::cases;
use vlie_analysis_declarations_java::context::*;
use vlie_diagnostics::DiagnosticKind as K;

#[test]
fn receiver_parameter_names_its_own_instance() {
    cases(
        ReceiverParameterCheck,
        &[
            ("class A { void f(A this) {} }", &[]),
            (
                "class A { void f(int this) {} }",
                &[K::JIncorrectReceiverType],
            ),
            ("class A { void f(Missing this) {} }", &[]),
            (
                "class A { void f(A Other.this) {} }",
                &[K::IncorrectReceiverName],
            ),
            (
                "class A { A(A this) {} }",
                &[K::ConstructorReceiverInTopLevelClass],
            ),
            (
                "class Outer { class Inner { Inner(Outer Outer.this) {} } }",
                &[],
            ),
        ],
    );
}

#[test]
fn static_context_cuts_off_class_type_variables_but_not_own_variables() {
    cases(
        StaticContextTypeCheck,
        &[
            (
                "class A<T> { static T value; }",
                &[K::NonStaticReferenceFromStaticContext],
            ),
            ("class A<T> { T value; }", &[]),
            ("class A<T> { static <T> T f(T a) { return a; } }", &[]),
            (
                "class A<T> { static class B { T value; } }",
                &[K::NonStaticReferenceFromStaticContext],
            ),
            ("class A<T> { class B { T value; } }", &[]),
            ("class A<T> { static class B<T> { T value; } }", &[]),
        ],
    );
}

#[test]
fn this_is_a_value_not_a_writable_variable() {
    cases(
        AssignmentToThisCheck,
        &[
            (
                "class A { void f() { this = null; } }",
                &[K::AssignmentToThis],
            ),
            ("class A { void f() { this++; } }", &[K::AssignmentToThis]),
            ("class A { void f() { --this; } }", &[K::AssignmentToThis]),
            (
                "class A { void f() { (this) = null; } }",
                &[K::AssignmentToThis],
            ),
            ("class A { A value; void f() { this.value = this; } }", &[]),
            ("class A { void f() { boolean b = !this; } }", &[]),
        ],
    );
}

#[test]
fn a_static_local_class_member_cannot_create_its_enclosing_local_class() {
    cases(
        LocalClassStaticInstantiationCheck,
        &[
            (
                "class A { void f() { class L { static void g() { new L(); } } } }",
                &[K::LocalClassFromStaticContext],
            ),
            (
                "class A { void f() { class L { void g() { new L(); } } } }",
                &[],
            ),
            ("class A { void f() { class L {} new L(); } }", &[]),
        ],
    );
}

#[test]
fn inner_class_creation_needs_an_enclosing_instance() {
    cases(
        SuperclassEnclosingInstanceCheck,
        &[
            (
                "class Outer { class Inner {} void f() { new Inner(); } }",
                &[],
            ),
            (
                "class Outer { class Inner {} static void f() { new Inner(); } }",
                &[K::EnclosingInstanceRequired],
            ),
            (
                "class Outer { class Inner {} } class A { void f() { new Outer.Inner(); } }",
                &[K::EnclosingInstanceRequired],
            ),
            (
                "class Outer { class Inner {} } class A { void f(Outer o) { o.new Inner(); } }",
                &[],
            ),
            (
                "class Outer { static class Inner {} } class A { void f() { new Outer.Inner(); } }",
                &[],
            ),
        ],
    );
}

#[test]
fn receiver_parameter_rejects_static_context_and_mismatched_enclosing_names() {
    cases(
        ReceiverParameterCheck,
        &[
            (
                "class Outer { static void f(Outer this) {} }",
                &[K::NonStaticReferenceFromStaticContext],
            ),
            (
                "class Outer { static class Nested { Nested(Outer Outer.this) {} } }",
                &[K::NonStaticReferenceFromStaticContext],
            ),
            (
                "class Outer { class Inner { Inner(Inner Outer.this) {} } }",
                &[K::IncorrectConstructorReceiver],
            ),
            (
                "class Outer { class Inner { Inner(Outer Inner.this) {} } }",
                &[K::IncorrectConstructorReceiver],
            ),
            (
                "class Outer { class Inner { Inner(Inner Inner.this) {} } }",
                &[K::IncorrectConstructorReceiver; 2],
            ),
            ("class Outer<T> { void f(Outer<T> this) {} }", &[]),
            (
                "interface Outer<T> { class Member { void f(Outer.Member this) {} } }",
                &[],
            ),
            (
                "class Outer<T> { static class Member { void f(Outer.Member this) {} } }",
                &[],
            ),
            (
                "class Outer<T> { void f(Outer<Outer<T>> this) {} }",
                &[K::JIncorrectReceiverType],
            ),
        ],
    );
}

#[test]
fn subclass_constructor_must_supply_the_enclosing_superclass_instance() {
    cases(
        SuperclassEnclosingInstanceCheck,
        &[
            (
                "class Outer { class Inner {} class Sub extends Inner {} }",
                &[],
            ),
            (
                "class Outer { class Inner {} static class Sub extends Inner {} }",
                &[K::NoEnclosingInstanceInScope],
            ),
            (
                "class Outer { class Inner {} } class Sub extends Outer.Inner {}",
                &[K::EnclosingInstanceRequired],
            ),
            (
                "class Outer { class Inner {} } class Sub extends Outer.Inner { Sub(Outer outer) { outer.super(); } }",
                &[],
            ),
            (
                "class Outer { class Inner {} } class Sub extends Outer.Inner { Sub() { super(); } Sub(int x) { this(); } }",
                &[K::EnclosingInstanceRequired],
            ),
        ],
    );
}

#[test]
fn generic_receiver_types_compare_declared_variables_and_enclosing_substitutions() {
    use crate::checked::exception_db;
    use crate::support::{assert_kinds, run};
    let source = "class O<T> { void raw(O this) {} void unknown(O<Missing> this) {} <T> void shadow(O<T> this) {} class I<U> { void good(I<U> this) {} void full(O<T>.I<U> this) {} void outer(O<String>.I<U> this) {} void rawOuter(O.I<U> this) {} void rawInner(O<T>.I this) {} void inherited(Sub<T>.I<U> this) {} void wrong(Sub<String>.I<U> this) {} I(O<T> O.this) {} I(O<String> O.this, int x) {} } } class Sub<X> extends O<X> {}";
    let (mut db, file) = exception_db(source);
    db.add_java("package java.lang; public class String {}");
    db.seal_workspace();
    let found = run(&db, file, ReceiverParameterCheck);
    assert_kinds(
        &found,
        &[
            K::JIncorrectReceiverType,
            K::JIncorrectReceiverType,
            K::JIncorrectReceiverType,
            K::JIncorrectReceiverType,
            K::JIncorrectReceiverType,
            K::JIncorrectReceiverType,
            K::IncorrectConstructorReceiver,
        ],
        source,
    );
    assert_eq!(
        found
            .iter()
            .map(|d| crate::support::diagnostic_text(source, d).trim())
            .collect::<Vec<_>>(),
        [
            "O",
            "O<T>",
            "O<String>.I<U>",
            "O.I<U>",
            "O<T>.I",
            "Sub<String>.I<U>",
            "O<String>"
        ]
    );
}

#[test]
fn static_type_contexts_distinguish_implicit_members_and_method_type_parameters() {
    cases(
        StaticContextTypeCheck,
        &[
            (
                "interface A<T> { T VALUE = null; }",
                &[K::NonStaticReferenceFromStaticContext],
            ),
            (
                "interface A<T> { static <U> U identity(U value) { return value; } }",
                &[],
            ),
            (
                "class A<T> { static { T value = null; } }",
                &[K::NonStaticReferenceFromStaticContext],
            ),
            ("class A<T> { { T value = null; } }", &[]),
            (
                "class A<T> { static <U> void f() { class Local { U value; } } }",
                &[],
            ),
            (
                "class A<T> { <U> void f() { class Local { T value; U other; } } }",
                &[],
            ),
            (
                "class A<T> { void f() { record R(T value) {} } }",
                &[K::NonStaticReferenceFromStaticContext],
            ),
        ],
    );
}

#[test]
fn enclosing_instance_requirement_handles_annotated_types_and_static_initializers() {
    cases(
        SuperclassEnclosingInstanceCheck,
        &[
            (
                "class O { class I {} static I value = new I(); }",
                &[K::EnclosingInstanceRequired],
            ),
            (
                "class O { class I {} static { new I(); } }",
                &[K::EnclosingInstanceRequired],
            ),
            ("class O { class I {} { new I(); } }", &[]),
            (
                "class O { @interface Mark {} class I {} static Object make() { return new @Mark I(); } }",
                &[K::EnclosingInstanceRequired],
            ),
            (
                "@interface Marker { class I { static Object make() { return new I(); } } }",
                &[],
            ),
            (
                "class O { class I {} static Object make(O receiver) { return receiver.new I(); } }",
                &[],
            ),
        ],
    );
}

#[test]
fn local_class_creation_is_legal_in_its_declaring_static_or_instance_context() {
    cases(
        LocalClassStaticInstantiationCheck,
        &[
            (
                "class C { static void f() { class Local {} new Local(); } }",
                &[],
            ),
            (
                "class C { void f() { class Local { Object copy() { return new Local(); } } new Local(); } }",
                &[],
            ),
            (
                "class C { static void f() { record Holder() { static Object make() { class Inner {} return new Inner(); } } } }",
                &[],
            ),
            (
                "class C { void f() { class Local { static class Nested { void f() { new Local(); } } } } }",
                &[K::LocalClassFromStaticContext],
            ),
        ],
    );
}

#[test]
fn inner_member_creation_across_static_classes_reports_missing_instance() {
    cases(
        SuperclassEnclosingInstanceCheck,
        &[
            (
                "class Outer { class Inner {} static class S { Object f() { return new Inner(); } } }",
                &[K::EnclosingInstanceRequired],
            ),
            (
                "class Outer { class Inner {} static class S { Object f() { return new Outer.Inner(); } } }",
                &[K::EnclosingInstanceRequired],
            ),
            (
                "class Outer<T> { class Inner {} static class S { Object f() { return new Inner(); } } }",
                &[],
            ),
            (
                "class Outer<T> { class Inner {} static class S { Object f() { return new Outer.Inner(); } } }",
                &[K::EnclosingInstanceRequired],
            ),
        ],
    );
}

#[test]
fn inner_member_creation_resolves_local_and_anonymous_lexical_owners() {
    cases(
        SuperclassEnclosingInstanceCheck,
        &[
            (
                "class Host { void f() { class Local { class Member {} static Object make() { return new Member(); } } } }",
                &[K::EnclosingInstanceRequired],
            ),
            (
                "class Host { void f() { class Local { class Member {} static class S { Object make() { return new Member(); } } } } }",
                &[K::EnclosingInstanceRequired],
            ),
            (
                "class Host { void f() { class Local { class Member {} Object make() { return new Member(); } } } }",
                &[],
            ),
            (
                "class Host { class Inner {} static void f() { class Local { Object make() { return new Inner(); } } } }",
                &[K::EnclosingInstanceRequired],
            ),
            (
                "class Host { class Inner {} static void f() { Object x = new Host() { Object make() { return new Inner(); } }; } }",
                &[],
            ),
        ],
    );
}

#[test]
fn local_member_superclass_requires_qualified_super_if_enclosing_instance_is_missing() {
    cases(
        SuperclassEnclosingInstanceCheck,
        &[
            (
                "class Host { void f() { class Local { class Member {} } class Bad extends Local.Member {} } }",
                &[K::EnclosingInstanceRequired],
            ),
            (
                "class Host { void f() { class Local { class Member {} } class Sub extends Local {} class Bad extends Sub.Member {} } }",
                &[K::EnclosingInstanceRequired],
            ),
            (
                "class Host { void f() { class Local { class Member {} } class Good extends Local.Member { Good(Local l) { l.super(); } } } }",
                &[],
            ),
            (
                "class Host { void f() { class Local { class Member {} class Good extends Member {} } } }",
                &[],
            ),
            (
                "class Host { void f() { class Local { class Member {} } class Sub extends Local { Object make() { return new Member(); } } } }",
                &[],
            ),
        ],
    );
}

#[test]
fn qualified_this_assignments_and_increment_forms_are_not_variables() {
    cases(
        AssignmentToThisCheck,
        &[
            (
                "class A { class B { void f() { A.this = null; } } }",
                &[K::AssignmentToThis],
            ),
            (
                "class A { class B { void f() { (A.this)++; } } }",
                &[K::AssignmentToThis],
            ),
            (
                "class A { class B { void f() { --(A.this); } } }",
                &[K::AssignmentToThis],
            ),
            (
                "class A { int n; class B { void f() { A.this.n += 1; } } }",
                &[],
            ),
        ],
    );
}

#[test]
fn enclosing_instance_requirement_revalidates_when_member_becomes_static() {
    use crate::support::{assert_kinds, run};
    use vlie_test_mocks::TestDb;
    let mut db = TestDb::new();
    let (parent, _) = db.add_java("class Outer { class Inner {} }");
    let source = "class C { Object create(){return new Outer.Inner();} }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    assert_kinds(
        &run(&db, file, SuperclassEnclosingInstanceCheck),
        &[K::EnclosingInstanceRequired],
        source,
    );
    db.set_file_text(parent, "class Outer { static class Inner {} }");
    assert!(run(&db, file, SuperclassEnclosingInstanceCheck).is_empty());
}
