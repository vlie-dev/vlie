// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type parameters that grow each time a generic class refers to itself in
//! its own supertypes.
//!
//! The verdicts are those of kotlinc 2.5.0 for the same declarations.

use expansive_inheritance::KotlinExpansiveInheritanceCheck as Check;
use vlie_analysis_inheritance_kotlin::semantic::expansive_inheritance;
use vlie_diagnostics::DiagnosticKind::KExpansiveInheritance as Expansive;

use crate::case::{Case, kotlin};

fn with_base(source: &str) -> Case {
    kotlin(source).and_kotlin(
        "interface Base<T>
         interface Two<X, Y>
         annotation class Mark",
    )
}

/// The marked class grows through the type parameter `T`.
#[track_caller]
fn grows(source: &str) {
    with_base(source).reports(Check, [(Expansive, &["T"][..])]);
}

#[track_caller]
fn is_stable(source: &str) {
    with_base(source).is_clean(Check);
}

#[test]
fn a_self_reference_that_wraps_the_parameter_grows() {
    grows("class «A»<T> : Base<A<A<T>>>");
    grows("class «A»<T> : Base<A<List<T>>>");
    grows("interface «A»<T> : Base<A<Base<Base<T>>>>");
    grows("abstract class «A»<T> : Base<Base<A<List<T>>>>");
}

#[test]
fn a_self_reference_that_passes_the_parameter_on_is_stable() {
    is_stable("class A<T> : Base<A<T>>");
    is_stable("class A<T> : Base<Base<A<T>>>");
    is_stable("class A<T> : Base<List<List<T>>>");
    is_stable("class A<T> : Base<A<Int>>");
    is_stable("class A<T> : Base<A<List<Int>>>");
}

#[test]
fn a_projection_a_null_mark_or_an_annotation_is_no_application() {
    is_stable("class A<T> : Base<A<out T>>");
    is_stable("class A<T> : Base<A<in T>>");
    is_stable("class A<T> : Base<A<*>>");
    is_stable("class A<T> : Base<A<T?>>");
    is_stable("class A<T> : Base<A<T & Any>>");
    is_stable("class A<T> : Base<A<@Mark T>>");
    // What one of them stands around can still be an application.
    grows("class «A»<T> : Base<A<out A<T>>>");
    grows("class «A»<T> : Base<A<List<T>?>>");
    grows("class «A»<T> : Base<A<@Mark List<T>>>");
    grows("class «A»<T> : Base<A<List<out T>>>");
    grows("class «A»<T> : Base<A<List<@Mark T>>>");
}

#[test]
fn a_function_type_or_an_array_is_an_application() {
    grows("class «A»<T> : Base<A<(T) -> Unit>>");
    grows("class «A»<T> : Base<A<() -> T>>");
    grows("class «A»<T> : Base<A<T.() -> Unit>>");
    grows("class «A»<T> : Base<A<Array<T>>>");
    is_stable("class A<T> : Base<A<(Int) -> Unit>>");
}

#[test]
fn a_self_reference_is_found_anywhere_in_a_supertype() {
    grows("class «A»<T> : Base<Array<A<Array<T>>>>");
    grows("class «A»<T> : Base<(A<List<T>>) -> Unit>");
    grows("class «A»<T> : Base<() -> A<List<T>>>");
    grows("class «A»<T> : Base<A<List<T>>.() -> Unit>");
    grows("class «A»<T> : Base<out A<List<T>>>");
    grows("class «A»<T> : Base<@Mark A<List<T>>>");
    grows("class «A»<T> : Base<Int>, Two<Int, A<List<T>>>");
}

#[test]
fn a_function_type_can_be_the_supertype_itself() {
    grows("abstract class «A»<T> : (A<List<T>>) -> Unit");
    is_stable("abstract class A<T> : (A<T>) -> Unit");
}

#[test]
fn a_parameter_is_reported_once_however_often_it_grows() {
    grows("class «A»<T> : Base<A<List<T>>>, Two<A<List<T>>, A<Set<T>>>");
}

#[test]
fn each_growing_parameter_is_reported() {
    with_base("class ««A»»<X, Y> : Base<A<List<X>, List<Y>>>")
        .reports(Check, [(Expansive, &["X"][..]), (Expansive, &["Y"][..])]);
    with_base("class «A»<X, Y> : Base<A<X, List<Y>>>").reports(Check, [(Expansive, &["Y"][..])]);
}

#[test]
fn a_parameter_grows_only_in_its_own_position() {
    // Each unfolding swaps the parameters and drops one: `List<Y>` takes the
    // place of `X`, and `Y` stays `Y`.
    is_stable("class A<X, Y> : Base<A<List<Y>, Y>>");
    is_stable("class A<X, Y> : Base<A<Y, X>>");
}

#[test]
fn a_direct_self_supertype_is_an_inheritance_cycle_instead() {
    is_stable("class A<T> : A<List<T>>()");
}

#[test]
fn only_a_reference_to_this_declaration_counts() {
    // Another class of the same name, which the qualifier selects.
    with_base("package p\nclass A<T> : Base<q.A<List<T>>>")
        .and_kotlin("package q\nclass A<T>")
        .is_clean(Check);
    with_base("package p\nclass «A»<T> : Base<p.A<List<T>>>")
        .reports(Check, [(Expansive, &["T"][..])]);
    // A class that doesn't resolve.
    is_stable("class A<T> : Base<Missing<List<T>>>");
    // A nested class of this one is another class, also with arguments for
    // the class around it.
    is_stable("class A<T> : Base<A<List<T>>.Inner> { inner class Inner }");
}

#[test]
fn a_nested_class_has_its_own_parameters() {
    grows("class Outer<X> { class «A»<T> : Base<A<List<T>>> }");
    is_stable("class Outer<X> { inner class A<T> : Base<A<List<X>>> }");
}

#[test]
fn a_class_without_parameters_or_supertypes_cannot_grow() {
    is_stable("class A : Base<Base<A>>");
    is_stable("class A<T>");
    is_stable("class <T> : Base<Int>");
}

#[test]
fn a_class_named_like_its_parameter_is_not_that_parameter() {
    // `q.T` and `T<Int>` are classes, whatever the parameter is called.
    with_base("package p\nclass A<T> : Base<A<List<q.T>>>")
        .and_kotlin("package q\nclass T")
        .is_clean(Check);
}

#[test]
fn a_deeply_nested_argument_is_read_without_recursion() {
    let depth = 100;
    let nested = |inner: &str| format!("{}{inner}{}", "Base<".repeat(depth), ">".repeat(depth));
    grows(&format!("class «A»<T> : Base<A<{}>>", nested("T")));
    is_stable(&format!("class A<T> : Base<A<{}>>", nested("Int")));
}
