// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cycles of `this(...)` calls between the constructors of a Kotlin class.

use construction::KotlinCyclicConstructorDelegationCheck as Check;
use vlie_analysis_inheritance_kotlin::semantic::construction;
use vlie_diagnostics::DiagnosticKind::KCyclicConstructorDelegation as Cyclic;

use crate::case::kotlin;

#[track_caller]
fn reports(source: &str) {
    let marks = source.matches('«').count();
    assert!(marks > 0, "no mark in: {source}");
    kotlin(source).reports(Check, std::iter::repeat_n((Cyclic, &[][..]), marks));
}

#[track_caller]
fn is_clean(source: &str) {
    kotlin(source).is_clean(Check);
}

#[test]
fn a_constructor_that_calls_its_own_arity_is_a_cycle() {
    reports("class A { constructor(a: Int) : «this(a)» }");
    reports("class A { constructor() : «this()» }");
}

#[test]
fn every_constructor_of_a_cycle_is_reported_at_its_call() {
    reports(
        "class A {
            constructor() : «this(1)»
            constructor(a: Int) : «this(a, 2)»
            constructor(a: Int, b: Int) : «this()»
        }",
    );
}

#[test]
fn a_call_on_the_way_into_a_cycle_is_reported_too() {
    // kotlinc's `cyclicDelegationCalls` tests report the path, not only the
    // loop.
    reports(
        "class A {
            constructor(a: Int, b: Int, c: Int) : «this(a)»
            constructor(a: Int) : «this(a, 1)»
            constructor(a: Int, b: Int) : «this(a)»
        }",
    );
}

#[test]
fn a_chain_that_ends_outside_this_class_is_no_cycle() {
    for source in [
        // At the primary constructor.
        "class A(a: Int) { constructor() : this(1); constructor(a: Int, b: Int) : this() }",
        // At a `super(...)` call, and at none.
        "open class B
         class A : B { constructor() : super(); constructor(a: Int) : this() }",
        "class A { constructor(); constructor(a: Int) : this() }",
    ] {
        is_clean(source);
    }
}

#[test]
fn a_cycle_beside_a_primary_constructor_is_found() {
    reports(
        "class A(a: Int) {
            constructor(a: Int, b: Int) : «this(a, b, 1)»
            constructor(a: Int, b: Int, c: Int) : «this(a, b)»
            constructor(a: Int, b: Int, c: Int, d: Int) : this(a)
        }",
    );
    // An empty list is a constructor without parameters.
    is_clean("class A() { constructor(a: Int) : this() }");
}

#[test]
fn a_call_with_no_constructor_of_its_arity_leads_nowhere() {
    is_clean("class A { constructor(a: Int) : this(a, 1) }");
}

#[test]
fn two_constructors_of_one_arity_hide_which_one_a_call_means() {
    // `this("")` selects the other constructor, so there is no cycle.
    is_clean(
        "class A {
            constructor(a: Int) : this(\"\")
            constructor(a: String)
        }",
    );
    // The doubt covers only that arity.
    reports(
        "class A {
            constructor(a: Int) : this(\"\")
            constructor(a: String)
            constructor(a: Int, b: Int) : «this(a, b)»
        }",
    );
}

#[test]
fn a_default_or_vararg_parameter_leaves_every_arity_open() {
    for source in [
        "class A { constructor(a: Int = 1) : this(a) }",
        "class A { constructor(vararg a: Int) : this(1) }",
        "class A(a: Int = 0) { constructor(a: Int, b: Int) : this(a, b) }",
        "class A(vararg a: Int) { constructor(a: Int, b: Int) : this(a, b) }",
        "class A(val a: Int = 0) { constructor(a: Int, b: Int) : this(a, b) }",
    ] {
        is_clean(source);
    }
    // Another modifier, and a parameter that is named `vararg`, don't.
    reports("class A { constructor(noinline a: () -> Unit) : «this(a)» }");
    reports("class A { constructor(vararg: Int) : «this(vararg)» }");
}

#[test]
fn named_and_lambda_arguments_count_as_arguments() {
    reports("class A { constructor(a: Int, b: () -> Unit) : «this(b = {}, a = 1)» }");
}

#[test]
fn a_constructor_that_is_still_being_written_makes_no_claim() {
    for source in [
        "class A { constructor }",
        "class A { constructor : this() }",
        "class A constructor { constructor(a: Int) : this(a) }",
        "class A { constructor(a: Int) : this }",
        "class A",
        "class A {}",
    ] {
        is_clean(source);
    }
}

#[test]
fn the_constructors_of_nested_classes_are_their_own() {
    reports(
        "class A {
            constructor(a: Int) : this(a, 1)
            class B {
                constructor(a: Int, b: Int) : «this(a, b)»
            }
        }",
    );
    is_clean(
        "class A {
            constructor(a: Int) : this(a, 1)
            class B { constructor(a: Int, b: Int) }
            companion object { fun f(a: Int) = a }
        }",
    );
}

#[test]
fn a_long_chain_of_constructors_is_followed_to_its_end() {
    let arity = |count: usize, item: &dyn Fn(usize) -> String| {
        (0..count).map(item).collect::<Vec<_>>().join(", ")
    };
    let chain = |last: &str| {
        let calls: String = (1..40)
            .map(|count| {
                let parameters = arity(count, &|i| format!("p{i}: Int"));
                let arguments = arity(count + 1, &|i| i.to_string());
                let call = if last.is_empty() {
                    format!("this({arguments})")
                } else {
                    format!("«this({arguments})»")
                };
                format!("constructor({parameters}) : {call}\n")
            })
            .collect();
        let parameters = arity(40, &|i| format!("p{i}: Int"));
        format!("class A {{\n{calls}constructor({parameters}){last}\n}}")
    };
    is_clean(&chain(""));
    reports(&chain(" : «this(1)»"));
}
