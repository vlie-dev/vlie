// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `instantiate.rs`: enclosing outer class type parameters,
//! method type parameter shadowing class type parameter, wrong number of
//! explicit type arguments falling through, Kotlin `out`/`in`/`*` projections
//! and Java wildcards keeping declared names, `Nothing`/`Never`, intersection
//! types, and nullable function type formatting.

use vlie_core::Language::{Java, Kotlin};
use vlie_salsa::AvailabilityLevel::FullSemantic;

use crate::common::{active_summary, ordered_labels, single_help, sorted_labels};

#[test]
fn java_enclosing_outer_class_type_parameters_are_instantiated() {
    let source = "\
class A {}
class B {}
class Outer<S> {
    class Inner<U> {
        void pair(S first, U second) {}
    }
}
class Use {
    void f(Outer<A>.Inner<B> inner) {
        inner.pair(|);
    }
}
";
    let help = single_help(FullSemantic, Java, source).expect("Java Outer<A>.Inner<B>");
    assert_eq!(active_summary(&help), ("pair(A first, B second)", Some(0)));
}

#[test]
fn kotlin_enclosing_outer_class_type_parameters_are_instantiated() {
    let source = "\
class A
class B
class Outer<S> {
    inner class Inner<U> {
        fun pair(first: S, second: U) {}
    }
}
fun f(inner: Outer<A>.Inner<B>) {
    inner.pair(|)
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("Kotlin Outer<A>.Inner<B>");
    assert_eq!(
        active_summary(&help),
        ("pair(first: A, second: B)", Some(0))
    );
}

#[test]
fn java_method_type_parameter_shadows_class_type_parameter() {
    let source = "\
class S {}
class U {}
class Box<T> {
    <T> void put(T value) {}
    void keep(T value) {}
}
class Use {
    void f(Box<S> b) {
        b.put(|);
    }
}
";
    let shadowed = single_help(FullSemantic, Java, source).expect("Java shadowed T");
    assert_eq!(
        active_summary(&shadowed),
        ("put(T value)", Some(0)),
        "method <T> must shadow class <T> and not become S"
    );

    let explicit = "\
class S {}
class U {}
class Box<T> {
    <T> void put(T value) {}
}
class Use {
    void f(Box<S> b) {
        b.<U>put(|);
    }
}
";
    let explicit_help = single_help(FullSemantic, Java, explicit).expect("Java explicit <U>");
    assert_eq!(active_summary(&explicit_help), ("put(U value)", Some(0)));
}

#[test]
fn kotlin_method_type_parameter_shadows_class_type_parameter() {
    let source = "\
class S
class U
class Box<T> {
    fun <T> put(value: T) {}
}
fun f(b: Box<S>) {
    b.put(|)
}
";
    let shadowed = single_help(FullSemantic, Kotlin, source).expect("Kotlin shadowed T");
    assert_eq!(
        active_summary(&shadowed),
        ("put(value: T)", Some(0)),
        "method <T> must shadow class <T> and not become S"
    );

    let explicit = "\
class S
class U
class Box<T> {
    fun <T> put(value: T) {}
}
fun f(b: Box<S>) {
    b.put<U>(|)
}
";
    let explicit_help = single_help(FullSemantic, Kotlin, explicit).expect("Kotlin explicit <U>");
    assert_eq!(active_summary(&explicit_help), ("put(value: U)", Some(0)));
}

#[test]
fn wrong_number_of_explicit_type_arguments_falls_through_to_declared_names() {
    let kotlin = "\
class S
fun <A, B> pair(first: A, second: B) {}
fun f() {
    pair<S>(|)
}
";
    let kt_help = single_help(FullSemantic, Kotlin, kotlin).expect("Kotlin wrong type arg count");
    assert_eq!(
        active_summary(&kt_help),
        ("pair(first: A, second: B)", Some(0))
    );

    let kotlin_extra = "\
class S
fun <A> solo(first: A) {}
fun f() {
    solo<S, S>(|)
}
";
    let kt_extra =
        single_help(FullSemantic, Kotlin, kotlin_extra).expect("Kotlin too many type args");
    assert_eq!(active_summary(&kt_extra), ("solo(first: A)", Some(0)));

    let java = "\
class S {}
class Host {
    static <A, B> void pair(A first, B second) {}
    void f() {
        Host.<S>pair(|);
    }
}
";
    let java_help = single_help(FullSemantic, Java, java).expect("Java wrong type arg count");
    assert_eq!(
        active_summary(&java_help),
        ("pair(A first, B second)", Some(0))
    );
}

#[test]
fn kotlin_variance_and_star_projections_keep_declared_type_parameter_name() {
    let decl = "\
class S
class Box<T> {
    fun take(value: T) {}
}
";
    let cases = [
        ("fun f(b: Box<out S>) { b.take(|) }", "take(value: T)"),
        ("fun f(b: Box<in S>) { b.take(|) }", "take(value: T)"),
        ("fun f(b: Box<*>) { b.take(|) }", "take(value: T)"),
        ("fun f(b: Box<S>) { b.take(|) }", "take(value: S)"),
    ];
    for (body, expected) in cases {
        let source = format!("{decl}{body}");
        let help = single_help(FullSemantic, Kotlin, &source).expect(body);
        assert_eq!(active_summary(&help), (expected, Some(0)), "{body}");
    }
}

#[test]
fn java_bounded_wildcards_keep_declared_type_parameter_name() {
    let decl = "\
class S {}
class Box<T> {
    void take(T value) {}
}
";
    let cases = [
        (
            "class U { void f(Box<? extends S> b) { b.take(|); } }",
            "take(capture#1 of ? extends S value)",
        ),
        (
            "class U { void f(Box<? super S> b) { b.take(|); } }",
            "take(T value)",
        ),
        (
            "class U { void f(Box<S> b) { b.take(|); } }",
            "take(S value)",
        ),
    ];
    for (body, expected) in cases {
        let source = format!("{decl}{body}");
        let help = single_help(FullSemantic, Java, &source).expect(body);
        assert_eq!(active_summary(&help), (expected, Some(0)), "{body}");
    }
}

#[test]
fn kotlin_nothing_type_argument_keeps_declared_parameter_name() {
    let source = "\
fun <T> accept(a: T, b: T) {}
fun f(n: Nothing) {
    accept(n, |)
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("Nothing type arg");
    assert_eq!(
        active_summary(&help),
        ("accept(a: T, b: T)", Some(1)),
        "Nothing/Never must not replace T"
    );
}

#[test]
fn nullable_function_type_argument_is_not_double_parenthesized() {
    let source = "\
class S
fun <T> hold(value: T) {}
fun <T> maybe(value: T?) {}
fun f(fn: ((S) -> S)?) {
    hold(fn|)
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("nullable function type");
    assert_eq!(active_summary(&help), ("hold(value: ((S) -> S)?)", Some(0)));

    let non_null_into_nullable = "\
class S
fun <T> maybe(value: T?) {}
fun f(fn: (S) -> S) {
    maybe(fn|)
}
";
    let help2 = single_help(FullSemantic, Kotlin, non_null_into_nullable)
        .expect("non-null function type into T?");
    assert_eq!(
        active_summary(&help2),
        ("maybe(value: ((S) -> S)?)", Some(0))
    );
}

#[test]
fn smart_cast_intersection_type_instantiates_generic_parameter() {
    let source = "\
interface Left
interface Right
fun <T> inspect(value: T, tag: Int) {}
fun f(x: Any) {
    if (x is Left && x is Right) {
        inspect(x, |1)
    }
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("intersection type arg");
    let (label, active) = active_summary(&help);
    assert_eq!(active, Some(1), "label: {label}");
    assert!(
        label.starts_with("inspect(value: ") && label.ends_with(", tag: Int)"),
        "unexpected label for intersection type: {label}"
    );
}

#[test]
fn multi_level_generic_inheritance_instantiates_inherited_methods() {
    let java = "\
class S {}
class Grand<T> {
    void put(T x) {}
    void put(int i, T x) {}
}
class Mid<U> extends Grand<U> {}
class Leaf extends Mid<S> {}
class Use {
    void f(Leaf leaf) {
        leaf.put(|);
    }
}
";
    let help = single_help(FullSemantic, Java, java).expect("multi-level Java inheritance");
    assert_eq!(sorted_labels(&help), vec!["put(S x)", "put(int i, S x)"]);

    let kotlin = "\
class S
open class Grand<T> {
    fun put(x: T) {}
    fun put(i: Int, x: T) {}
}
open class Mid<U> : Grand<U>()
class Leaf : Mid<S>()
fun f(leaf: Leaf) {
    leaf.put(|)
}
";
    let kt_help =
        single_help(FullSemantic, Kotlin, kotlin).expect("multi-level Kotlin inheritance");
    assert_eq!(
        sorted_labels(&kt_help),
        vec!["put(i: Int, x: S)", "put(x: S)"]
    );
}

#[test]
fn java_platform_bang_is_stripped_from_instantiated_type_text() {
    let java = "\
class S {}
class Box<T> {
    void set(T value) {}
}
class Use {
    void f(Box<S> b) {
        b.set(|);
    }
}
";
    let help = single_help(FullSemantic, Java, java).expect("Java type text");
    let labels = ordered_labels(&help);
    assert_eq!(labels, vec!["set(S value)"]);
    assert!(
        !labels[0].contains('!'),
        "Java signature must never contain platform `!`: {:?}",
        labels
    );
}
