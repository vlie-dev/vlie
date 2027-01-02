// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Secondary constructors beside a primary one.

use vlie_analysis_inheritance_kotlin::semantic::inheritance::KotlinSuperCallErrorCheck as Check;
use vlie_diagnostics::DiagnosticKind::KPrimaryConstructorDelegationCallExpected as Expected;

use crate::case::kotlin;

#[track_caller]
fn reports(source: &str) {
    kotlin(source).reports(Check, [(Expected, &["A"][..])]);
}

#[track_caller]
fn are_clean(sources: &[&str]) {
    for source in sources {
        kotlin(source).is_clean(Check);
    }
}

#[test]
fn a_secondary_constructor_calls_the_primary_one() {
    are_clean(&[
        "class A(a: Int) { constructor() : this(1) }",
        "class A(a: Int) { constructor() : this(1) { } }",
        "class A() { constructor(a: Int) : this() }",
    ]);
}

#[test]
fn a_constructor_without_a_call_is_reported_at_its_keyword() {
    reports("class A(a: Int) { «constructor»() }");
    reports("class A(a: Int) { private «constructor»() { } }");
    reports("class A(a: Int) { @Deprecated(\"constructor\") «constructor»() }");
    reports("enum class A(a: Int) { X(1); «constructor»() }");
}

#[test]
fn a_super_call_is_reported_as_a_whole() {
    reports("open class B\nclass A(a: Int) : B() { constructor() : «super()» }");
    reports("open class B\nclass A(a: Int) : B() { constructor() : «super(1, 2)» { } }");
    reports("enum class A(a: Int) { X(1); constructor() : «super()» }");
    // No supertype has to resolve.
    reports("class A(a: Int) : Missing() { constructor() : «super()» }");
}

#[test]
fn every_constructor_is_checked() {
    kotlin(
        "class A(a: Int) {
             «constructor»()
             constructor(a: Int, b: Int) : this(a)
             constructor(a: Int, b: Int, c: Int) : «super()»
         }",
    )
    .reports(Check, [(Expected, &["A"][..]), (Expected, &["A"][..])]);
}

#[test]
fn a_class_without_a_primary_constructor_is_free_to_call_super() {
    are_clean(&[
        "class A { constructor() }",
        "class A { constructor() : super() }",
        "open class B\nclass A : B { constructor() : super() }",
        "class A(a: Int)",
        "class A(a: Int) { }",
        // The primary constructor of another class.
        "class O(a: Int) { class N { constructor() } }",
        "class (a: Int) { constructor() }",
    ]);
}

#[test]
fn a_nested_class_is_reported_by_its_own_name() {
    kotlin("class O { class N(a: Int) { «constructor»() } }")
        .reports(Check, [(Expected, &["N"][..])]);
}
