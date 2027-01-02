// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The label a Kotlin function literal has without writing it.

use vlie_hir_queries::Expr;

use crate::support::{context, java, kotlin, written};

/// The implicit labels of the literals of `body`, each by its source.
fn labels(body: &str) -> Vec<(String, String)> {
    let (db, file) = kotlin(&format!("fun f() {{ {body} }}"));
    let ctx = context(&*db, file, 0);
    let mut labels: Vec<_> = ctx
        .implicit_lambda_labels
        .iter()
        .map(|(&lambda, label)| {
            assert!(matches!(ctx.bwsm.body.exprs[lambda], Expr::Lambda { .. }));
            (written(&ctx, lambda), label.to_string())
        })
        .collect();
    labels.sort();
    labels
}

/// Kotlin specification, "Return expressions": a lambda argument is labeled
/// with the name of the function it is passed to, in either place.
#[test]
fn an_argument_is_labeled_with_the_name_of_its_call() {
    for body in ["run { 1 }", "run({ 1 })", "x.run { 1 }", "x?.run { 1 }"] {
        assert_eq!(
            labels(body),
            [("{ 1 }".to_string(), "run".to_string())],
            "{body}"
        );
    }
}

#[test]
fn each_argument_has_the_label_of_its_own_call() {
    let expected = [
        ("{ 1 }", "a"),
        ("{ 2 }", "a"),
        ("{ b { 3 } }", "c"),
        ("{ 3 }", "b"),
    ];
    let mut expected = expected.map(|(lambda, label)| (lambda.to_string(), label.to_string()));
    expected.sort();
    assert_eq!(labels("a({ 1 }) { 2 }; c { b { 3 } }"), expected);
}

/// A written `label@` takes the place of the name.
#[test]
fn a_literal_with_a_label_of_its_own_has_no_other() {
    assert!(labels("run l@{ 1 }").is_empty());
}

#[test]
fn a_literal_that_is_no_argument_has_no_label() {
    assert!(labels("val g = { 1 }").is_empty());
}

/// An annotation stands between the call and the literal.
#[test]
fn an_annotated_argument_is_labeled() {
    assert_eq!(
        labels("run(@A { 1 })"),
        [("{ 1 }".to_string(), "run".to_string())]
    );
}

/// `return@h` leaves the local function `h`. A property that holds a literal
/// gives it no name.
#[test]
fn a_local_function_is_labeled_with_its_name() {
    let source = "fun h(): Int { return@h 1 }";
    assert_eq!(labels(source), [(source.to_string(), "h".to_string())]);
}

/// Java has no labels of lambdas.
#[test]
fn a_java_lambda_has_no_label() {
    let (db, file) = java("class A { void f() { run(() -> 1); } }");
    let ctx = context(&*db, file, 0);
    assert!(ctx.implicit_lambda_labels.is_empty());
}
