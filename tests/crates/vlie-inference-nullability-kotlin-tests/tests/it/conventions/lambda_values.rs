// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a function literal returns against the result type it has.

use vlie_inference_nullability_kotlin::check_kotlin_lambda_returns;
use vlie_type_model::InferTy;

use crate::support::{Code, literal, reported, ty};

/// What is reported in the body of `test`, whose outermost literal has to
/// return `target` and where `v` and every choice has the type `value`.
fn reports(body: &str, target: Option<&str>, value: &str) -> Vec<String> {
    let code = Code::kotlin(&format!("fun test(c: Boolean, v: Any) {{ {body} }}"));
    let mut ctx = code.context();
    if let Some(target) = target {
        let (literal, target) = (literal(&ctx), ty(&ctx, target));
        ctx.lambda_targets.insert(literal, target);
    }
    let value = ty(&ctx, value);
    for (expr, _) in ctx.bwsm.clone().body.exprs.iter() {
        ctx.in_progress.record_expr(expr, InferTy::Resolved(value));
    }
    check_kotlin_lambda_returns(&mut ctx);
    reported(&ctx)
}

const NULLABLE: &str = "@Nullable String";
const VALUE: &[&str] = &["type `v` String? / String"];

#[test]
fn the_last_value_of_a_lambda_has_to_fit_its_result_type() {
    for (target, value, expected) in [
        ("String", NULLABLE, VALUE),
        ("Any", NULLABLE, &["type `v` String? / Any"]),
        ("String?", NULLABLE, &[]),
        ("String!", NULLABLE, &[]),
        ("@NotNull String", "String?", VALUE),
        ("@NotNull String", "String", &[]),
        ("String", "String!", &[]),
        ("String", "arg String", &["argument `v` String? / String"]),
    ] {
        assert_eq!(
            reports("run { v }", Some(target), value),
            expected,
            "`{value}` returned for `{target}`"
        );
    }
}

#[test]
fn each_returned_value_is_reported_at_itself() {
    for (body, count) in [
        ("run { return@run v }", 1),
        ("run { if (c) { return@run v }; v }", 2),
        ("run { if (c) return@run v else return@run v }", 2),
        ("run { c ?: return@run v; v }", 2),
        ("run l@{ return@l v }", 1),
    ] {
        assert_eq!(
            reports(body, Some("String"), NULLABLE),
            vec![VALUE[0]; count],
            "`{body}`"
        );
    }
}

#[test]
fn a_choice_and_its_branches_are_not_reported() {
    for choice in [
        "if (c) v else v",
        "when { c -> v; else -> v }",
        "when (c) { true -> v; else -> v }",
        "try { v } catch (e: Exception) { v }",
        "v ?: v",
    ] {
        for body in [
            format!("run {{ {choice} }}"),
            format!("run {{ return@run {choice} }}"),
        ] {
            assert_eq!(
                reports(&body, Some("String"), NULLABLE),
                [""; 0],
                "`{body}`"
            );
        }
    }
}

#[test]
fn a_literal_without_a_settled_result_type_is_not_checked() {
    let body = "run { v }";
    for (what, target) in [
        ("none", None),
        ("one that did not resolve", Some("error")),
        ("one with an argument that did not", Some("List<error>")),
        ("an open variable", Some("var")),
        ("a list of one", Some("List<var>")),
        // The value is dropped.
        ("`Unit`", Some("Unit")),
    ] {
        assert_eq!(reports(body, target, NULLABLE), [""; 0], "{what}");
    }
}

#[test]
fn a_value_without_a_type_is_not_reported() {
    let code = Code::kotlin("fun test(v: Any, w: Any) { run { if (c) return@run w; v } }");
    let mut ctx = code.context();
    let (lambda, target) = (literal(&ctx), ty(&ctx, "String"));
    ctx.lambda_targets.insert(lambda, target);
    let (open, v) = (ctx.table.fresh_var(), crate::support::expr(&ctx, "v"));
    ctx.in_progress.record_expr(v, open.clone());
    check_kotlin_lambda_returns(&mut ctx);
    assert_eq!(reported(&ctx), [""; 0], "nothing is known of the values");

    let nullable = InferTy::Resolved(ty(&ctx, NULLABLE));
    assert!(ctx.table.unify(ctx.db, open, nullable));
    check_kotlin_lambda_returns(&mut ctx);
    assert_eq!(reported(&ctx), VALUE, "the variable of `v` solved");
}

#[test]
fn a_function_has_to_return_what_it_declares() {
    // As kotlinc reads each, whatever a call expects of the literal.
    for (body, expected) in [
        ("val f = fun(): String { return v }", VALUE),
        ("val f = fun(): String = v", VALUE),
        ("fun local(): String { return v }", VALUE),
        ("fun local(): String = v", VALUE),
        (
            "fun local(): String { if (c) return v; return v }",
            &[VALUE[0]; 2],
        ),
        ("fun local(): Any { return v }", &["type `v` String? / Any"]),
        ("fun local(): String? { return v }", &[]),
        ("fun local(): String = if (c) v else v", &[]),
        ("fun local() = v", &[]),
        ("fun local() { v }", &[]),
        ("fun local(): Missing { return v }", &[]),
        ("call(fun(): String? { return v })", &[]),
        ("call(fun(): String { return v })", VALUE),
    ] {
        for target in [None, Some("String"), Some("String?")] {
            assert_eq!(
                reports(body, target, NULLABLE),
                expected,
                "`{body}` where `{target:?}` is expected"
            );
        }
    }
}

#[test]
fn a_return_in_a_nested_literal_is_checked_for_the_function_it_leaves() {
    for (what, body, target, expected) in [
        (
            "the outer lambda",
            "run { each { return@run v }; \"\" }",
            "String",
            VALUE,
        ),
        (
            "the inner lambda",
            "run { each { return@each v }; \"\" }",
            "Int",
            &[],
        ),
        (
            "the function around a lambda",
            "fun local(): String { each { return v }; return \"\" }",
            "Int",
            VALUE,
        ),
        (
            "a function in the lambda",
            "run { fun local(): String? { return v }; \"\" }",
            "String",
            &[],
        ),
    ] {
        let reported: Vec<_> = (reports(body, Some(target), NULLABLE).into_iter())
            .filter(|report| report.contains("`v`"))
            .collect();
        assert_eq!(reported, expected, "{what}: `{body}`");
    }
}

#[test]
fn literals_are_checked_in_the_order_of_the_source() {
    let code = Code::kotlin("fun test(v: Any, w: Any, u: Any) { a { v }; b { w }; c { u } }");
    let mut ctx = code.context();
    let literals: Vec<_> = (ctx.bwsm.body.exprs.iter())
        .filter(|(_, expr)| matches!(expr, vlie_hir_queries::Expr::Lambda { .. }))
        .map(|(literal, _)| literal)
        .collect();
    let (target, value) = (ty(&ctx, "String"), ty(&ctx, NULLABLE));
    for &literal in literals.iter().rev() {
        ctx.lambda_targets.insert(literal, target);
    }
    for (expr, _) in ctx.bwsm.clone().body.exprs.iter() {
        ctx.in_progress.record_expr(expr, InferTy::Resolved(value));
    }
    check_kotlin_lambda_returns(&mut ctx);
    assert_eq!(
        reported(&ctx),
        ["v", "w", "u"].map(|value| format!("type `{value}` String? / String"))
    );
}
