// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the label of a `return@label` names, by kotlinc's `UNRESOLVED_LABEL`
//! and `RETURN_NOT_ALLOWED`.

use vlie_analysis_declarations_kotlin::semantic::resolution_labels::KotlinUnresolvedLabelCheck;
use vlie_diagnostics::DiagnosticKind;

use crate::marked::{Expected, Fixture};

/// The functions the sources call.
const CALLS: &str = "fun run1(f: () -> Unit) {}
inline fun inl(f: () -> Unit) = f()
inline fun <T> gen(x: Int = 0, f: () -> T) = f()
inline infix fun Int.each(f: (Int) -> Unit) = f(this)
val stored: (() -> Unit) -> Unit = {}\n";

/// Assert that each source reports its marked labels as unresolved.
#[track_caller]
fn unresolved(cases: &[(&str, &[&str])]) {
    for (source, labels) in cases {
        let args: Vec<[&str; 1]> = labels.iter().map(|label| [*label]).collect();
        let expected: Vec<Expected<'_>> = args
            .iter()
            .map(|args| (DiagnosticKind::KUnresolvedLabel, &args[..]))
            .collect();
        fixture().reports(source, &expected);
    }
}

/// Assert that each source reports its marked `return` as not allowed.
#[track_caller]
fn not_allowed(sources: &[&str]) {
    for source in sources {
        let count = source.matches('«').count();
        let expected = vec![(DiagnosticKind::KReturnNotAllowed, &[][..]); count];
        fixture().reports(source, &expected);
    }
}

fn fixture() -> Fixture {
    Fixture::new(|| Box::new(KotlinUnresolvedLabelCheck)).with("Calls.kt", CALLS)
}

#[test]
fn a_function_answers_to_its_own_name() {
    unresolved(&[
        ("fun f() { return@f }", &[]),
        ("fun Int.f() { return@f }", &[]),
        ("fun f() { return«@g» }", &["g"]),
        ("fun f() { fun g() { return@g } }", &[]),
        ("class C { fun f() { return@f } }", &[]),
        ("fun `a b`() { return@`a b` }", &[]),
        ("fun `f`() { return@f }", &[]),
        ("fun f(): Int { return@f 1 }", &[]),
        // The names are compared whole, and with their case.
        ("fun f() { return«@F» }", &["F"]),
        ("fun f() { return«@`f f`» }", &["f f"]),
    ]);
}

/// Only a declared function has a name to return to. kotlinc rejects the name
/// of a class, a property or a keyword of a body.
#[test]
fn a_body_without_a_function_name_answers_to_none() {
    unresolved(&[
        ("class K { constructor() { return«@K» } }", &["K"]),
        (
            "class K { constructor() { return«@constructor» } }",
            &["constructor"],
        ),
        ("class K { init { inl { return«@init» } } }", &["init"]),
        ("val p: Int get() { return«@p» 1 }", &["p"]),
        ("val p: Int get() { return«@get» 1 }", &["get"]),
        ("var p = 1\n  set(v) { return«@set» }", &["set"]),
        ("val f = { return«@f» }", &["f"]),
        ("val f = inl { return«@f» }", &["f"]),
        ("fun f() { val g = { return«@g» } }", &["g"]),
        ("fun f() { val g = fun() { return«@g» } }", &["g"]),
        ("fun f() { val g: () -> Unit = { return«@g» } }", &["g"]),
    ]);
}

#[test]
fn a_lambda_answers_to_the_call_it_is_an_argument_of() {
    unresolved(&[
        ("fun f() { inl { return@inl } }", &[]),
        ("fun f() { inl({ return@inl }) }", &[]),
        ("fun f() { inl((({ return@inl }))) }", &[]),
        ("fun f() { inl(f = { return@inl }) }", &[]),
        ("fun f() { gen<Unit> { return@gen } }", &[]),
        ("fun f() { gen<Unit>(1) { return@gen } }", &[]),
        ("fun f() { gen(1) { return@gen } }", &[]),
        ("fun f(s: String?) { s?.let { return@let } }", &[]),
        ("fun f(s: String) { s.also { return@also } }", &[]),
        ("fun f() { 1 each { return@each } }", &[]),
        ("fun f() { inl(fun() { return@inl }) }", &[]),
        // The call is not inline, and its name is still one.
        ("fun f() { run1 { return@run1 } }", &[]),
        ("fun f() { inl { return«@run1» } }", &["run1"]),
        ("fun f() { run1 { }\n inl { return«@run1» } }", &["run1"]),
        (
            "fun f() { inl(if (true) { { return@inl } } else { {} }) }",
            &[],
        ),
        ("fun f(s: String) { s.let { return«@s» } }", &["s"]),
    ]);
}

/// A lambda that is called itself, or is no argument, has no call's name.
#[test]
fn a_lambda_outside_an_argument_has_no_implicit_label() {
    unresolved(&[
        ("fun f() { ({ return«@invoke» })() }", &["invoke"]),
        ("fun f() { { return«@f1» } }", &["f1"]),
        ("fun f() = { return«@g» }", &["g"]),
        (
            "fun f(a: Int) { inl { } ; a + { return«@plus» } }",
            &["plus"],
        ),
        ("class C(val x: () -> Unit = { return«@x» })", &["x"]),
    ]);
}

/// Each nesting finds its own label, the inner one first.
#[test]
fn nested_calls_keep_the_labels_of_the_outer_ones() {
    unresolved(&[
        ("fun f() { inl { inl { return@inl } } }", &[]),
        ("fun f() { inl { run1 { return@inl } } }", &[]),
        ("fun f() { inl { run1 { return@run1 } } }", &[]),
        ("fun f() { inl { run1 { return@f } } }", &[]),
        ("fun f() { inl { run1 { } ; return«@run1» } }", &["run1"]),
        (
            "fun f() { inl { return«@a» } ; run1 { return«@b» } }",
            &["a", "b"],
        ),
    ]);
}

/// A label written on a lambda or an anonymous function takes the place of the
/// call's name and not the name of a function around it.
#[test]
fn a_written_label_replaces_the_name_of_the_call() {
    unresolved(&[
        ("fun f() { inl x@{ return@x } }", &[]),
        ("fun f() { inl(x@{ return@x }) }", &[]),
        ("fun f() { inl x@{ return«@inl» } }", &["inl"]),
        ("fun f() { inl(x@ fun() { return@x }) }", &[]),
        ("fun f() { (x@{ return@x })() }", &[]),
        ("fun f() { val g = x@{ return@x } }", &[]),
        ("fun f() { val g = x@({ return@x }) }", &[]),
        ("fun f() { y@{ inl { return@y } } }", &[]),
        ("fun f() { y@{ }\n inl { return«@y» } }", &["y"]),
        ("fun f() { inl `x y`@{ return@`x y` } }", &[]),
        // The nearest of two written labels is the lambda's.
        ("fun f() { inl x@{ inl x@{ return@x } } }", &[]),
    ]);
}

/// The syntax analysis reports a label on a loop or a call, which is none of a
/// function, so this check leaves it.
#[test]
fn a_label_of_another_expression_is_reported_elsewhere() {
    unresolved(&[
        ("fun f() { x@ inl { return@x } }", &[]),
        ("fun f() { x@ for (i in 1..2) { return@x } }", &[]),
        ("fun f() { x@ while (true) { return@x } }", &[]),
        // The loop's label ends with the loop.
        ("fun f() { x@ while (true) { }\n return«@x» }", &["x"]),
        // A `break` and a `continue` have labels of their own.
        ("fun f() { while (true) { break@gone } }", &[]),
        ("fun f() { while (true) { continue@gone } }", &[]),
        ("fun f() { return }", &[]),
        ("fun f(): Int { return 1 }", &[]),
    ]);
}

/// The return leaves one function, so it reaches none past another function,
/// an accessor, an initializer or a class body.
#[test]
fn a_return_does_not_leave_a_function_around_its_own() {
    not_allowed(&[
        "fun f() { fun g() { «return@f» } }",
        "fun f() { val g = fun() { «return@f» } }",
        "fun f() { inl(fun() { «return@f» }) }",
        "fun f() { class C { fun g() { «return@f» } } }",
        "fun f() { class C { init { «return@f» } } }",
        "fun f() { class C { constructor() { «return@f» } } }",
        "fun f() { class C { val p: Int get() { «return@f» } } }",
        "fun f() { class C { var p = 1\n  set(v) { «return@f» } } }",
        "fun f() { class C { val p = inl { «return@f» } } }",
        "fun f() { val o = object { fun g() { «return@f» } } }",
        "fun f() { val o = object { val p = inl { «return@f» } } }",
        "fun f() { inl { fun g() { «return@inl» } } }",
        "fun f() { inl x@{ fun g() { «return@x» } } }",
        "fun f(): Int { fun g(): Int { «return@f 1» }\n return@f 2 }",
        // A function of the same name is the one a return leaves.
        "fun f() { fun f() { return@f } }",
        "fun f() { fun g() { inl { return@g } } }",
    ]);
}

/// A lambda that can't be left is for the flow analysis to report, which
/// knows whether the call inlines it.
#[test]
fn a_return_out_of_a_lambda_that_is_not_inline_is_reported_elsewhere() {
    not_allowed(&[
        "fun f() { run1 { return@f } }",
        "fun f() { stored { return@f } }",
        "fun f() { inl { run1 { return@inl } } }",
        "fun f(x: () -> Unit = { return@f }) {}",
    ]);
}

#[test]
fn both_reports_stand_at_their_own_return() {
    fixture().reports(
        "fun f() { fun g() { «return@f»\n return«@h»\n return@g } }",
        &[
            (DiagnosticKind::KReturnNotAllowed, &[]),
            (DiagnosticKind::KUnresolvedLabel, &["h"]),
        ],
    );
}

#[test]
fn a_label_without_a_name_is_a_syntax_error_alone() {
    let fixture = fixture().malformed();
    for source in ["fun f() { return@ }", "fun f() { return@ f }", "return@"] {
        fixture.silent(source);
    }
}
