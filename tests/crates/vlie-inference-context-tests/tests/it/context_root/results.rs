// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The expressions that give the value of a lambda, of a branching
//! expression, and of a `switch`.

use rustc_hash::FxHashSet;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_context::InferenceContext;
use vlie_inference_context::context::{branch_result_is_postponed, switch_results};

use crate::support::{at, call_of, context, expr_where, java, kotlin, sources, written};

fn java_lambda_results(lambda: &str) -> Vec<String> {
    let (db, file) = java(&format!(
        "class A {{ void f(boolean c, int k) {{ g({lambda}); }} }}"
    ));
    let ctx = context(&*db, file, 0);
    sources(&ctx, ctx.lambda_results.clone())
}

/// JLS 15.27.2 and 15.27.3: the result is the expression body, or the value of
/// each `return` of the block body, and the operands of a poly result.
#[test]
fn a_java_lambda_gives_its_body_or_the_values_it_returns() {
    for (lambda, results) in [
        ("() -> a()", &["a()"][..]),
        ("() -> { return a(); }", &["a()"]),
        ("() -> { if (c) return a(); return b(); }", &["a()", "b()"]),
        ("() -> { for (;;) { return a(); } }", &["a()"]),
        ("() -> { a(); }", &[]),
        ("() -> { return; }", &[]),
        ("() -> c ? a() : b()", &["a()", "b()", "c ? a() : b()"]),
        (
            "() -> switch (k) { default -> a(); }",
            &["a()", "switch (k) { default -> a(); }"],
        ),
    ] {
        assert_eq!(java_lambda_results(lambda), results, "{lambda}");
    }
}

/// A `return` belongs to the nearest lambda, and each lambda has its own.
#[test]
fn a_nested_java_lambda_returns_for_itself() {
    let results = java_lambda_results("() -> { g(() -> { return a(); }); return b(); }");
    assert_eq!(results, ["a()", "b()"]);
    let results = java_lambda_results("() -> () -> a()");
    assert_eq!(results, ["() -> a()", "a()"]);
}

fn kotlin_lambda_results(body: &str) -> Vec<String> {
    let (db, file) = kotlin(&format!("fun f(c: Boolean) {{ {body} }}"));
    let ctx = context(&*db, file, 0);
    sources(&ctx, ctx.lambda_results.clone())
}

/// The value of a Kotlin lambda is its last statement. An earlier one gives a
/// value by `return@`.
#[test]
fn a_kotlin_lambda_gives_its_last_statement_and_what_it_returns() {
    for (body, results) in [
        ("g { a() }", &["a()"][..]),
        ("g { b(); a() }", &["a()"]),
        ("g { if (c) return@g a(); b() }", &["a()", "b()"]),
        ("g { h { a() }; b() }", &["a()", "b()"]),
    ] {
        assert_eq!(kotlin_lambda_results(body), results, "{body}");
    }
}

/// A function with a block body gives only what it returns, and one with an
/// expression body gives the expression.
#[test]
fn a_function_literal_gives_no_last_statement() {
    for (body, results) in [
        ("g(fun(): Int { b(); return a() })", &["a()"][..]),
        ("g(fun(): Int { a() })", &[]),
        ("g(fun() = a())", &["a()"]),
        ("fun h(): Int { b(); return a() }", &["a()"]),
        ("fun h() = a()", &["a()"]),
    ] {
        assert_eq!(kotlin_lambda_results(body), results, "{body}");
    }
}

/// `when (val x = e)` lowers to a block that holds the `when`, whose value is
/// the function's. Such a block is not one that the source writes.
#[test]
fn a_block_that_only_lowering_makes_has_a_value() {
    let results = kotlin_lambda_results("fun h() = when (val x = b()) { else -> a() }");
    assert!(results.contains(&"a()".to_string()), "{results:?}");
    assert!(!results.contains(&"b()".to_string()), "{results:?}");
}

fn branch_results(body: &str) -> Vec<String> {
    let (db, file) = kotlin(&format!("fun f(c: Boolean, k: Int) {{ {body} }}"));
    let ctx = context(&*db, file, 0);
    sources(&ctx, ctx.kotlin_branch_results.clone())
}

/// What each Kotlin form joins: its branches, a block with its last statement,
/// and an annotated expression with the one it annotates.
#[test]
fn each_branch_of_a_kotlin_expression_is_a_result() {
    for (body, results) in [
        ("if (c) a() else b()", &["a()", "b()"][..]),
        ("if (c) a()", &[]),
        ("a() ?: b()", &["a()", "b()"]),
        ("when (k) { 1 -> a(); else -> b() }", &["a()", "b()"]),
        (
            "try { a() } catch (e: E) { b() }",
            &["a()", "b()", "{ a() }", "{ b() }"],
        ),
        (
            "if (c) { d(); a() } else b()",
            &["a()", "b()", "{ d(); a() }"],
        ),
        ("if (c) @S a() else b()", &["@S a()", "a()", "b()"]),
        ("a(); b()", &[]),
    ] {
        assert_eq!(branch_results(body), results, "{body}");
    }
}

/// The value of `finally` is never the value of the `try`.
#[test]
fn a_finally_block_gives_no_result() {
    let results = branch_results("try { a() } finally { b() }");
    assert_eq!(results, ["a()", "{ a() }"]);
}

fn results_of_switch(arms: &str) -> Vec<String> {
    let source = format!("class A {{ int f(int k) {{ return switch (k) {{ {arms} }}; }} }}");
    let (db, file) = java(&source);
    let ctx = context(&*db, file, 0);
    let Expr::Match { arms, .. } = &ctx.bwsm.body.exprs[outer_switch(&ctx)] else {
        panic!("a switch")
    };
    sources(&ctx, switch_results(&ctx.bwsm.body, arms))
}

fn outer_switch<'db>(ctx: &InferenceContext<'db>) -> ExprId<'db> {
    let exprs = ctx.bwsm.body.exprs.iter();
    exprs
        .filter(|(_, expr)| matches!(expr, Expr::Match { .. }))
        .map(|(id, _)| id)
        .max_by_key(|&id| written(ctx, id).len())
        .expect("a switch")
}

/// JLS 15.28.1: an arm gives its expression, or what its block yields at any
/// depth of statements. An arm that throws gives nothing.
#[test]
fn a_switch_gives_the_value_of_each_arm() {
    for (arms, results) in [
        ("case 0 -> a(); default -> b();", &["a()", "b()"][..]),
        ("case 0 -> throw a(); default -> b();", &["b()"]),
        ("default -> { yield a(); }", &["a()"]),
        (
            "default -> { if (k > 1) { yield a(); } while (true) yield b(); }",
            &["a()", "b()"],
        ),
        ("default -> { a(); throw b(); }", &[]),
        (
            "case 0: yield a(); default: { c(); yield b(); }",
            &["a()", "b()"],
        ),
    ] {
        assert_eq!(results_of_switch(arms), results, "{arms}");
    }
}

/// JLS 14.21: a `yield` leaves the nearest `switch` expression, and none
/// leaves a lambda or a class around it. A `switch` statement is no target.
#[test]
fn a_nested_body_yields_for_itself() {
    for (arms, results) in [
        (
            "default -> { g(switch (k) { default -> { yield a(); } }); yield b(); }",
            &["b()"][..],
        ),
        (
            "default -> { g(() -> switch (k) { default -> { yield a(); } }); yield b(); }",
            &["b()"],
        ),
        (
            "default -> { new A() { int h() { return switch (1) { default -> { yield a(); } }; } };
             yield b(); }",
            &["b()"],
        ),
        (
            "default -> { switch (k) { default: yield a(); } }",
            &["a()"],
        ),
    ] {
        assert_eq!(results_of_switch(arms), results, "{arms}");
    }
}

/// A nested `switch` that an arm yields is one result, whose own results are
/// its own.
#[test]
fn a_yielded_switch_is_one_result() {
    let inner = "switch (k) { default -> a(); }";
    assert_eq!(
        results_of_switch(&format!("default -> {{ yield {inner}; }}")),
        [inner]
    );
    assert_eq!(results_of_switch(&format!("default -> {inner};")), [inner]);
}

/// A block and an annotation have the completion state of the value in them.
#[test]
fn a_wrapped_result_is_postponed_with_its_value() {
    let source = "fun f(c: Boolean) { if (c) { b(); @S a() } else b() }";
    let (db, file) = kotlin(source);
    let ctx = context(&*db, file, 0);
    let body = &ctx.bwsm.body;
    let value = call_of(&ctx, "a");
    let block = at(&ctx, "{ b(); @S a() }");
    let postponed = FxHashSet::from_iter([value]);
    assert!(branch_result_is_postponed(body, &postponed, value));
    assert!(branch_result_is_postponed(body, &postponed, block));
    let annotated = expr_where(&ctx, |expr| matches!(expr, Expr::Annotated { .. }));
    assert!(branch_result_is_postponed(body, &postponed, annotated));
    assert!(!branch_result_is_postponed(
        body,
        &postponed,
        call_of(&ctx, "b")
    ));
    assert!(!branch_result_is_postponed(
        body,
        &FxHashSet::default(),
        block
    ));
}

/// A block whose last statement has no value is a result by itself: what it
/// holds says nothing of it.
#[test]
fn a_block_without_a_value_is_not_postponed_by_its_statements() {
    let (db, file) = kotlin("fun f(c: Boolean) { if (c) { a(); val x = 1 } else b() }");
    let ctx = context(&*db, file, 0);
    let block = at(&ctx, "{ a(); val x = 1 }");
    let postponed = FxHashSet::from_iter([call_of(&ctx, "a")]);
    assert!(!branch_result_is_postponed(
        &ctx.bwsm.body,
        &postponed,
        block
    ));
    let postponed = FxHashSet::from_iter([block]);
    assert!(branch_result_is_postponed(
        &ctx.bwsm.body,
        &postponed,
        block
    ));
}
