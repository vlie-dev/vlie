// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Default values that an `override` function restates.

use inheritance::KotlinOverrideDefaultValueCheck as Check;
use vlie_analysis_inheritance_kotlin::semantic::inheritance;
use vlie_diagnostics::DiagnosticKind::KDefaultValueInOverride as Default;

use crate::case::{Case, kotlin};

fn with_base(source: &str) -> Case {
    kotlin(source).and_kotlin(
        "open class B { open fun f(a: Int = 1, b: Int = 2) {}; open fun g() {} }
         interface I { fun f(a: Int = 1, b: Int = 2) }",
    )
}

#[track_caller]
fn reports(source: &str) {
    let marks = source.matches('«').count();
    assert!(marks > 0, "no mark in: {source}");
    with_base(source).reports(Check, std::iter::repeat_n((Default, &[][..]), marks));
}

#[track_caller]
fn are_clean(sources: &[&str]) {
    for source in sources {
        with_base(source).is_clean(Check);
    }
}

#[test]
fn each_parameter_with_a_default_is_reported_as_a_whole() {
    reports("class A : B() { override fun f(«a: Int = 3», b: Int) {} }");
    reports("class A : B() { override fun f(«a: Int = 3», «b: Int = 4») {} }");
    reports("interface A : I { override fun f(a: Int, «b: Int = 1») }");
    reports("object A : B() { override fun f(«a: Int = 3», b: Int) {} }");
}

#[test]
fn an_override_without_defaults_inherits_them() {
    are_clean(&["class A : B() { override fun f(a: Int, b: Int) {} }"]);
}

#[test]
fn a_function_that_is_no_override_can_have_defaults() {
    are_clean(&[
        "class A : B() { fun h(a: Int = 1) {} }",
        "fun h(a: Int = 1) {}",
        "class A { fun h(a: Int = 1) {} }",
        "fun t() { fun h(a: Int = 1) {} }",
    ]);
}

#[test]
fn an_override_of_nothing_is_reported_for_that_alone() {
    are_clean(&[
        "class A : B() { override fun h(a: Int = 1) {} }",
        "class A : B() { override fun f(a: String = \"\", b: Int) {} }",
        "class A { override fun f(a: Int = 1) {} }",
        // The supertype that could declare it doesn't resolve.
        "class A : Missing() { override fun f(a: Int = 1) {} }",
    ]);
}

#[test]
fn only_the_override_itself_is_asked_what_it_overrides() {
    // Its namesake overrides nothing, which says nothing about it.
    reports(
        "class A : B() {
             override fun f(a: String = \"\") {}
             override fun f(«a: Int = 3», b: Int) {}
         }",
    );
}

#[test]
fn an_object_literal_or_enum_entry_is_taken_as_written() {
    reports("val a = object : B() { override fun f(«a: Int = 3», b: Int) {} }");
    reports(
        "enum class E {
             X { override fun h(«a: Int = 3») {} };
             open fun h(a: Int = 1) {}
         }",
    );
}

#[test]
fn a_default_inside_a_parameter_type_or_body_is_no_default_of_it() {
    are_clean(&[
        "class A : B() { override fun f(a: Int, b: Int) { fun h(c: Int = 1) {} } }",
        "class A : B() { override fun f(a: Int, b: Int) { val c = 1 } }",
    ]);
}

#[test]
fn an_override_outside_of_a_class_body_is_another_error() {
    are_clean(&[
        "override fun f(a: Int = 1) {}",
        "fun t() { override fun f(a: Int = 1) {} }",
    ]);
}

#[test]
fn a_class_without_a_name_has_no_table_to_ask() {
    reports("class : B() { override fun f(«a: Int = 3», b: Int) {} }");
}

#[test]
fn an_extra_parameter_list_is_read_as_written() {
    are_clean(&[
        "class A : B() { override fun g() {} }",
        "class A : B() { override fun f }",
    ]);
}
