// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The value in tail position.

use vlie_hir_queries::Expr;
use vlie_inference_nullability_kotlin::collect_lambda_returned_exprs;

use super::assert_returned;
use crate::support::{Code, literal, sources};

#[test]
fn a_lambda_returns_its_last_expression() {
    assert_returned(&[
        ("run { a }", &["a"]),
        ("run { a(); b(1) }", &["b(1)"]),
        ("run { a.b }", &["a.b"]),
        ("run { a?.b }", &["a?.b"]),
        ("run { a as String? }", &["a as String?"]),
        ("run { null }", &["null"]),
        ("run { x -> x }", &["x"]),
        ("run { val a = b; a }", &["a"]),
        // Their value is `Unit`.
        ("run { a = b }", &["a = b"]),
        ("run { while (c) { a() } }", &["while (c) { a() }"]),
    ]);
}

#[test]
fn a_lambda_that_ends_with_a_statement_returns_nothing() {
    assert_returned(&[
        ("run { }", &[]),
        ("run { val a = b }", &[]),
        ("run { for (a in b) { c(a) } }", &[]),
    ]);
}

#[test]
fn a_choice_in_tail_position_returns_each_of_its_branches() {
    assert_returned(&[
        ("run { if (c) a else b }", &["a", "b"]),
        ("run { if (c) { x(); a } else { y(); b } }", &["a", "b"]),
        ("run { if (c) a else if (d) b else e }", &["a", "b", "e"]),
        ("run { if (c) a }", &["a"]),
        (
            "run { when { c -> a; d -> b; else -> e } }",
            &["a", "b", "e"],
        ),
        (
            "run { when (c) { 1 -> a; 2 -> { x(); b } else -> e } }",
            &["a", "b", "e"],
        ),
        (
            "run { if (c) { when { d -> a; else -> b } } else e }",
            &["a", "b", "e"],
        ),
    ]);
}

#[test]
fn a_choice_that_is_an_operand_is_returned_as_a_whole() {
    assert_returned(&[
        ("run { a ?: b }", &["a ?: b"]),
        (
            "run { try { a } catch (e: E) { b } }",
            &["try { a } catch (e: E) { b }"],
        ),
        ("run { a(if (c) x else y) }", &["a(if (c) x else y)"]),
        ("run { (if (c) a else b).d }", &["(if (c) a else b).d"]),
    ]);
}

#[test]
fn an_annotation_around_the_value_does_not_hide_it() {
    let bodies = [
        "run { @Suppress(\"q\") a }",
        "run { @Suppress(\"q\") @Suppress(\"r\") a }",
    ];
    for body in bodies {
        let code = Code::kotlin(&format!("fun test() {{ {body} }}"));
        let ctx = code.context();
        let literal = literal(&ctx);
        let Expr::Lambda { body: root, .. } = ctx.bwsm.body.exprs[literal] else {
            panic!("a function literal");
        };
        let mut returned = Vec::new();
        collect_lambda_returned_exprs(&ctx, literal, root, &mut returned);
        let [value] = returned[..] else {
            panic!("one value of `{body}`");
        };
        assert!(
            !matches!(ctx.bwsm.body.exprs[value], Expr::Annotated { .. }),
            "the value itself, not with its annotation: `{body}`"
        );
        assert!(sources(&ctx, &[value])[0].ends_with('a'), "`{body}`");
    }
    assert_returned(&[("run { (a) }", &["a"]), ("run { l@ a }", &["a"])]);
}

#[test]
fn a_function_returns_its_expression_body_but_not_the_end_of_its_block() {
    assert_returned(&[
        ("val f = fun(): String = a", &["a"]),
        ("fun local(): String = a", &["a"]),
        ("fun local() = if (c) a else b", &["a", "b"]),
        ("val f = fun(): String { a() }", &[]),
        ("fun local() { a() }", &[]),
        ("fun local() { if (c) a() else b() }", &[]),
        ("fun local(): String { a(); return b }", &["b"]),
    ]);
}

#[test]
fn what_was_collected_before_is_kept() {
    let code = Code::kotlin("fun test() { run { a } }");
    let ctx = code.context();
    let literal = literal(&ctx);
    let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[literal] else {
        panic!("a function literal");
    };
    let mut returned = vec![literal];
    collect_lambda_returned_exprs(&ctx, literal, body, &mut returned);
    assert_eq!(sources(&ctx, &returned), ["{ a }", "a"]);
}
