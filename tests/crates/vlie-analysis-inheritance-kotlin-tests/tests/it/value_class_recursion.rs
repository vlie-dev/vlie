// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Value classes that contain themselves.

use inheritance::KotlinValueClassRecursiveContainmentCheck as Check;
use vlie_analysis_inheritance_kotlin::semantic::inheritance;
use vlie_diagnostics::DiagnosticKind::KValueClassRecursiveContainment as Recursive;

use crate::case::kotlin;

#[track_caller]
fn reports(source: &str) {
    kotlin(source).reports_marked(Check, Recursive);
}

#[track_caller]
fn are_clean(sources: &[&str]) {
    for source in sources {
        kotlin(source).is_clean(Check);
    }
}

#[test]
fn a_value_class_of_itself_is_recursive() {
    reports("@JvmInline value class «A»(val a: A)");
    reports("inline class «A»(val a: A)");
    reports("@JvmInline value class «A»(val a: A?)");
}

#[test]
fn every_class_of_a_chain_that_closes_is_recursive() {
    reports(
        "@JvmInline value class «A»(val b: B)
         @JvmInline value class «B»(val c: C)
         @JvmInline value class «C»(val a: A)",
    );
}

#[test]
fn a_class_that_leads_into_a_cycle_is_recursive_too() {
    reports(
        "@JvmInline value class «Lead»(val a: A)
         @JvmInline value class «A»(val a: A)",
    );
}

#[test]
fn a_chain_that_ends_is_finite() {
    are_clean(&[
        "@JvmInline value class A(val b: B)
         @JvmInline value class B(val n: Int)",
        // At a class that isn't a value class, which holds a reference.
        "@JvmInline value class A(val b: B)
         class B(val a: A)",
        "@JvmInline value class A(val b: B)
         interface B { val a: A }",
        // A type argument isn't contained.
        "@JvmInline value class A(val list: List<A>)",
        "@JvmInline value class A(val f: () -> A)",
        // At a name that doesn't resolve.
        "@JvmInline value class A(val b: Missing)",
    ]);
}

#[test]
fn a_type_parameter_is_no_class_of_its_name() {
    are_clean(&["@JvmInline value class Id<T>(val x: T)
         @JvmInline value class T(val x: Id<Int>)"]);
}

#[test]
fn only_the_one_parameter_of_a_primary_constructor_is_contained() {
    are_clean(&[
        // Another number of parameters is an error of its own.
        "@JvmInline value class A()",
        "@JvmInline value class A(val a: A, val b: A)",
        "@JvmInline value class A",
        // kotlinc only asks for the missing primary constructor.
        "@JvmInline value class A { constructor(a: A) }",
        "@JvmInline value class A { val a: A get() = this }",
        // No value class at all.
        "class A(val a: A)",
        "data class A(val a: A)",
        "class (val a: Int)",
    ]);
}

#[test]
fn the_parameter_is_resolved_where_its_class_is_declared() {
    // `p.B` holds the `A` of its own package, not the one that is checked.
    kotlin("package q\nimport p.B\n@JvmInline value class A(val b: B)")
        .and_kotlin(
            "package p
             @JvmInline value class B(val a: A)
             @JvmInline value class A(val n: Int)",
        )
        .is_clean(Check);
    kotlin("package q\nimport p.B\n@JvmInline value class «A»(val b: B)")
        .and_kotlin("package p\nimport q.A\n@JvmInline value class B(val a: A)")
        .reports_marked(Check, Recursive);
}

#[test]
fn a_nested_value_class_takes_part() {
    reports(
        "class Outer {
             @JvmInline value class «A»(val b: Outer.B)
             @JvmInline value class «B»(val a: A)
         }",
    );
}

#[test]
fn a_java_type_ends_the_chain() {
    kotlin("@JvmInline value class A(val j: J)")
        .and_java("public class J { public J(A a) {} }")
        .is_clean(Check);
}

#[test]
fn a_long_chain_is_followed_to_its_end() {
    let chain = |last: &str| {
        let links: String = (0..200)
            .map(|i| format!("@JvmInline value class C{i}(val x: C{})\n", i + 1))
            .collect();
        format!("{links}@JvmInline value class C200(val x: {last})")
    };
    for (source, last) in [
        ("@JvmInline value class «A»(val x: C0)", "A"),
        ("@JvmInline value class «A»(val x: C0)", "C100"),
        ("@JvmInline value class A(val x: C0)", "Int"),
    ] {
        kotlin(source)
            .and_kotlin(&chain(last))
            .reports_marked(Check, Recursive);
    }
}
