// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The number of type arguments a written Kotlin type takes, each name of a
//! qualified type by itself. kotlinc 2.5.0 gives the verdict of each source.

use vlie_analysis_declarations_kotlin::semantic::generics::KotlinGenericsArityCheck;
use vlie_diagnostics::DiagnosticKind::{
    KTypeArgumentsNotAllowed as NotAllowed, KWrongNumberOfTypeArguments as WrongNumber,
};

use crate::marked::{Expected, Fixture};

const CLASSES: &str = "class Box<T>
class Two<A, B>
typealias One<X> = Two<X, X>
typealias Zero = Box<Int>
class Outer<T> {
    inner class In<S>
    inner class Plain
    class Nested<S>
    object Ob
    typealias Al = Int
}
class Box2<T> {
    inner class In { inner class Deep<S> }
    class N<S> { inner class NI<U>; class NN<U> }
}
class G { class D<T> { class E }; class P; inner class In }\n";

fn arity() -> Fixture {
    Fixture::new(|| Box::new(KotlinGenericsArityCheck)).with("Classes.kt", CLASSES)
}

#[track_caller]
fn all_report(cases: &[(&str, &[Expected<'_>])]) {
    for (source, expected) in cases {
        arity().reports(source, expected);
    }
}

#[track_caller]
fn all_silent(sources: &[&str]) {
    for source in sources {
        arity().silent(source);
    }
}

#[test]
fn a_type_with_as_many_arguments_as_its_declaration_has_parameters_is_silent() {
    all_silent(&[
        "fun f(x: Box<Int>, y: Two<Int, String>) {}",
        "fun f(x: One<Int>, y: Zero, z: Int) {}",
        "fun f(x: Box<Int,>) {}",
        "fun f(x: Two<out Int, *>) {}",
        "fun f(x: Map<String, (Int) -> Unit>?) {}",
        "fun f(x: Outer<Int>.In<Int>, y: Outer<Int>.Plain) {}",
        "fun f(x: Outer.Nested<Int>, y: Outer.Ob) {}",
        "fun Outer<Int>.In<Int>.f() {}",
        "fun f(x: Box2<Int>.In.Deep<Int>) {}",
    ]);
}

#[test]
fn another_number_of_arguments_names_the_type_and_the_number_it_takes() {
    all_report(&[
        (
            "fun f(x: Box«<Int, Int>») {}",
            &[(WrongNumber, &["Box", "1"])],
        ),
        ("fun f(x: Two«<Int>») {}", &[(WrongNumber, &["Two", "2"])]),
        (
            "fun f(x: Box«<out Int, *>») {}",
            &[(WrongNumber, &["Box", "1"])],
        ),
        ("fun f(x: Int«<Int>») {}", &[(WrongNumber, &["Int", "0"])]),
        (
            "fun f(x: List«<Int, Int>») {}",
            &[(WrongNumber, &["List", "1"])],
        ),
        (
            "fun f(x: Box«<Int, Int>»?) {}",
            &[(WrongNumber, &["Box", "1"])],
        ),
        (
            "fun f(x: (Box«<Int, Int>») -> Unit) {}",
            &[(WrongNumber, &["Box", "1"])],
        ),
        (
            "fun f(x: Two<Box«<Int, Int>», Int>) {}",
            &[(WrongNumber, &["Box", "1"])],
        ),
        (
            "fun f(x: Any) { x as Box«<Int, Int>» }",
            &[(WrongNumber, &["Box", "1"])],
        ),
        (
            "class C<T : Box«<Int, Int>»>",
            &[(WrongNumber, &["Box", "1"])],
        ),
        (
            "fun Box«<Int, Int>».f() {}",
            &[(WrongNumber, &["Box", "1"])],
        ),
    ]);
}

#[test]
fn every_written_type_of_a_declaration_is_counted() {
    for source in [
        "val a: Map«<Int>» = mapOf()",
        "val a: kotlin.collections.Map«<Int>» = mapOf()",
        "fun f(vararg x: Two«<Int>») {}",
        "fun f(): Two«<Int>»? = null",
        "fun f() { val x: Two«<Int>»? = null }",
        "class C : Comparable<Two«<Int>»>",
        "class C(val x: Two«<Int>»)",
        "class C { var x: Two«<Int>»? = null }",
        "class C<T> where T : Two«<Int>»",
        "val f = { x: Two«<Int>» -> x }",
        "typealias A = Two«<Int>»",
        "fun f(x: (Two«<Int>»)?) {}",
        "fun f(x: @Suppress(\"\") Two«<Int>») {}",
        "fun f(x: Any) = when (x) { is Two«<Int>» -> 1; else -> 0 }",
    ] {
        let expected = if source.contains("Map") {
            ["Map", "2"]
        } else {
            ["Two", "2"]
        };
        arity().reports(source, &[(WrongNumber, &expected)]);
    }
}

/// `One<X>` stands for a type of two arguments and `Zero` for one of one.
#[test]
fn a_typealias_takes_the_arguments_it_declares_itself() {
    all_report(&[
        (
            "fun f(x: One«<Int, Int>») {}",
            &[(WrongNumber, &["One", "1"])],
        ),
        ("fun f(x: Zero«<Int>») {}", &[(WrongNumber, &["Zero", "0"])]),
    ]);
}

#[test]
fn each_name_of_a_qualified_type_is_counted_by_itself() {
    all_report(&[
        (
            "fun f(x: Outer<Int>.In«<Int, Int>») {}",
            &[(WrongNumber, &["In", "1"])],
        ),
        (
            "fun f(x: Outer«<Int, Int>».In<Int>) {}",
            &[(WrongNumber, &["Outer", "1"])],
        ),
        (
            "fun Outer<Int>.In«<Int, Int>».f() {}",
            &[(WrongNumber, &["In", "1"])],
        ),
        (
            "fun f(x: Box2<Int>.In.Deep«<Int, Int>») {}",
            &[(WrongNumber, &["Deep", "1"])],
        ),
        (
            "package p\nclass Box<T>\nfun f(x: p.Box«<Int, Int>») {}",
            &[(WrongNumber, &["Box", "1"])],
        ),
    ]);
}

/// A class that isn't `inner` has none of its outer class's type parameters,
/// whether the outer class has any or not.
#[test]
fn the_arguments_of_an_outer_class_need_an_inner_member() {
    all_report(&[
        (
            "fun f(x: Outer«<Int>».Nested<Int>) {}",
            &[(NotAllowed, &[])],
        ),
        ("fun f(x: Outer«<Int>».Ob) {}", &[(NotAllowed, &[])]),
        ("fun f(x: Outer«<Int>».Al) {}", &[(NotAllowed, &[])]),
        (
            "fun f(x: Outer«<Int, Int>».Nested<Int>) {}",
            &[(NotAllowed, &[])],
        ),
        (
            "fun f(x: Outer«<Missing>».Nested<Int>) {}",
            &[(NotAllowed, &[])],
        ),
        ("fun Outer«<Int>».Nested<Int>.f() {}", &[(NotAllowed, &[])]),
        ("fun f(x: G«<Int>».D<Int>) {}", &[(NotAllowed, &[])]),
        ("fun f(x: G«<Int>».P) {}", &[(NotAllowed, &[])]),
        ("fun f(x: G«<Int>».In) {}", &[(WrongNumber, &["G", "0"])]),
    ]);
}

#[test]
fn a_type_with_several_wrong_lists_is_reported_at_the_last() {
    all_report(&[
        ("fun f(x: G<Int>.D«<Int>».E) {}", &[(NotAllowed, &[])]),
        (
            "fun f(x: Outer<Int>.Nested«<Int, Int>») {}",
            &[(WrongNumber, &["Nested", "1"])],
        ),
        (
            "fun f(x: Outer<Int, Int>.Nested«<Int, Int>») {}",
            &[(WrongNumber, &["Nested", "1"])],
        ),
        (
            "fun f(x: Outer<Int, Int>.In«<Int, Int>») {}",
            &[(WrongNumber, &["In", "1"])],
        ),
        (
            "fun f(x: Box2<Int>.N«<Int>».NN<Int>) {}",
            &[(NotAllowed, &[])],
        ),
        (
            "fun f(x: Box2<Int>.N«<Int, Int>».NI<Int>) {}",
            &[(WrongNumber, &["N", "1"])],
        ),
        (
            "fun f(x: Box2«<Int>».N<Int>.NI<Int>) {}",
            &[(NotAllowed, &[])],
        ),
    ]);
    // An argument is a type of its own.
    arity().reports(
        "fun f(x: List«<Outer«<Int, Int>».Plain, Int>») {}",
        &[
            (WrongNumber, &["List", "1"]),
            (WrongNumber, &["Outer", "1"]),
        ],
    );
}

#[test]
fn a_type_parameter_takes_no_arguments() {
    all_report(&[
        ("fun <T> f(x: T«<Int>») {}", &[(NotAllowed, &[])]),
        ("fun <T> f(x: T«<Int, Int>»?) {}", &[(NotAllowed, &[])]),
        (
            "class C<Box> { val x: Box«<Int>»? = null }",
            &[(NotAllowed, &[])],
        ),
    ]);
    all_silent(&["fun <T> f(x: T, y: Box<T>) {}"]);
    // A nested class has no type parameter of the class around it.
    all_silent(&["class C<Box1> { class N { val x: List<Box1>? = null } }"]);
}

#[test]
fn a_name_that_does_not_resolve_has_no_known_number() {
    all_silent(&[
        "fun f(x: Missing<Int>) {}",
        "fun f(x: Missing<Int>.Inner<Int>) {}",
        "fun f(x: Outer<Int>.Missing<Int>) {}",
        "fun f(x: Outer<Int, Int>.Missing) {}",
        "fun <T> f(x: T<Int>.Missing) {}",
    ]);
}

/// Recovery keeps two arguments where a comma is missing, and a type that
/// takes either number may be what was meant.
#[test]
fn a_missing_comma_leaves_the_number_open() {
    let broken = arity().malformed();
    for source in [
        "fun f(x: Box<>) {}",
        "fun f(x: Box<Int Int>) {}",
        "fun f(x: Two<Int Int>) {}",
        "fun f(x: Two<Int, Int Int>) {}",
        "fun f(x: <Int>) {}",
        "fun f(x: .<Int, Int>) {}",
        "fun f(x: Box.<Int, Int>) {}",
    ] {
        broken.silent(source);
    }
    broken.reports(
        "fun f(x: Box«<Int, Int Int>») {}",
        &[(WrongNumber, &["Box", "1"])],
    );
    broken.reports(
        "fun f(x: Two«<Int Int Int, Int, Int>») {}",
        &[(WrongNumber, &["Two", "2"])],
    );
}
