// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The arguments of a selected call against the parameter types it has.

use vlie_hir_queries::Expr;
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::walk_query_hooks::SamSignatureProvider;
use vlie_inference_nullability_kotlin::check_call_arguments_for_warning_mismatch;
use vlie_type_model::InferTy;

use crate::support::{Code, literal, reported, ty};

// The method of a functional interface is read through a hook that the crate
// of the bodies links. `lib.Source` is the only such interface here.
inventory::submit! {
    SamSignatureProvider {
        sam_function_shape: |interface, ctx| {
            (interface == ty(ctx, "lib.Source!"))
                .then(|| (None, Vec::new(), ty(ctx, "String!"), false))
        },
    }
}

/// Check the arguments of the call in the body of `ctx`, which have the types
/// `arguments`, against the parameter types `params`.
fn check(ctx: &mut InferenceContext<'_>, params: &[&str], varargs: bool, arguments: &[&str]) {
    let args = (ctx.bwsm.body.exprs.iter())
        .find_map(|(_, expr)| match expr {
            Expr::Call { args, .. } => Some(args.clone()),
            _ => None,
        })
        .expect("a call");
    let params: Vec<_> = params.iter().map(|param| ty(ctx, param)).collect();
    let arguments: Vec<_> = (arguments.iter())
        .map(|argument| InferTy::Resolved(ty(ctx, argument)))
        .collect();
    check_call_arguments_for_warning_mismatch(ctx, &params, varargs, &args, &arguments);
}

/// What is reported of the arguments `x`, `y` and `z`.
fn reports(params: &[&str], varargs: bool, arguments: &[&str]) -> Vec<String> {
    let code = Code::kotlin("fun test(x: Any, y: Any, z: Any) { call(x, y, z) }");
    let mut ctx = code.context();
    check(&mut ctx, params, varargs, arguments);
    reported(&ctx)
}

#[test]
fn each_argument_is_checked_against_its_own_parameter() {
    let nullable = "@Nullable String";
    for (params, arguments, expected) in [
        (
            ["String", "String", "String"],
            [nullable, "String", nullable],
            &["type `x` String? / String", "type `z` String? / String"][..],
        ),
        (
            ["String?", "Any", "String"],
            [nullable, nullable, "String"],
            &["type `y` String? / Any"],
        ),
        (
            ["@NotNull String", "String", "@NotNull String"],
            ["String", "String!", "String?"],
            &["type `z` String? / String"],
        ),
        (
            ["String", "String", "String"],
            ["String", "arg String", "String"],
            &["argument `y` String? / String"],
        ),
    ] {
        assert_eq!(
            reports(&params, false, &arguments),
            expected,
            "{arguments:?} for {params:?}"
        );
    }
}

#[test]
fn arguments_without_a_parameter_are_left_to_other_checks() {
    let arguments = ["@Nullable String"; 3];
    for (params, expected) in [
        (&[][..], &[][..]),
        (&["String"][..], &["type `x` String? / String"][..]),
        (&["String?", "String"][..], &["type `y` String? / String"]),
    ] {
        assert_eq!(reports(params, false, &arguments), expected, "{params:?}");
    }
    assert!(
        reports(&[], true, &arguments).is_empty(),
        "no parameter to repeat"
    );
}

#[test]
fn a_repeated_parameter_takes_each_argument_from_its_position_on() {
    let nullable = "@Nullable String";
    for (params, arguments, expected) in [
        (
            &["Array<String>"][..],
            [nullable; 3],
            &[
                "type `x` String? / String",
                "type `y` String? / String",
                "type `z` String? / String",
            ][..],
        ),
        (
            &["String?", "Array<String>"],
            [nullable, "String", nullable],
            &["type `z` String? / String"],
        ),
        (
            &["String?", "Array<@NotNull String>"],
            ["String?", "String?", "String"],
            &["type `y` String? / String"],
        ),
        (&["Array<String?>"], [nullable; 3], &[]),
        // The element type, when the caller took it out of the array.
        (
            &["String?", "String?", "String"],
            [nullable; 3],
            &["type `z` String? / String"],
        ),
    ] {
        assert_eq!(
            reports(params, true, &arguments),
            expected,
            "{arguments:?} for {params:?}"
        );
    }
}

#[test]
fn an_argument_without_a_type_yet_is_not_reported() {
    let code = Code::kotlin("fun test(x: Any, y: Any) { call(x, y) }");
    let mut ctx = code.context();
    let args = (ctx.bwsm.body.exprs.iter())
        .find_map(|(_, expr)| match expr {
            Expr::Call { args, .. } => Some(args.clone()),
            _ => None,
        })
        .expect("a call");
    let params = [ty(&ctx, "String"); 2];
    let nullable = InferTy::Resolved(ty(&ctx, "@Nullable String"));
    let (open, solved) = (ctx.table.fresh_var(), ctx.table.fresh_var());
    assert!(ctx.table.unify(ctx.db, solved.clone(), nullable));
    check_call_arguments_for_warning_mismatch(&mut ctx, &params, false, &args, &[open, solved]);
    assert_eq!(reported(&ctx), ["type `y` String? / String"]);
}

#[test]
fn an_annotated_argument_is_reported_as_it_is_written() {
    let code = Code::kotlin("fun test(x: Any) { call(@Suppress(\"a\") x) }");
    let mut ctx = code.context();
    check(&mut ctx, &["String"], false, &["@Nullable String"]);
    let [report] = &reported(&ctx)[..] else {
        panic!("one report");
    };
    assert!(report.ends_with(" String? / String"), "{report}");
}

/// The result type recorded for the literal of `test(argument)` when the
/// parameter is `param` and `known` was recorded before.
fn recorded(argument: &str, param: &str, known: Option<&str>) -> Option<String> {
    let code = Code::kotlin(&format!("fun test() {{ call({argument}) }}"));
    let mut ctx = code.context();
    let lambda = literal(&ctx);
    if let Some(known) = known {
        let known = ty(&ctx, known);
        ctx.lambda_targets.insert(lambda, known);
    }
    check(&mut ctx, &[param], false, &["() -> String"]);
    assert_eq!(reported(&ctx), [""; 0], "the literal itself is not a value");
    (ctx.lambda_targets.get(&lambda)).map(|&result| ctx.type_printer().display_type(result))
}

#[test]
fn a_lambda_argument_records_what_its_parameter_has_it_return() {
    for (what, argument, param, expected) in [
        ("a function type", "{ 1 }", "() -> String", Some("String")),
        (
            "a nullable function type",
            "{ 1 }",
            "(() -> String)?",
            Some("String"),
        ),
        (
            "a functional interface",
            "{ 1 }",
            "lib.Source!",
            Some("String!"),
        ),
        (
            "a parameter in parentheses",
            "({ 1 })",
            "() -> String",
            Some("String"),
        ),
        (
            "an annotated lambda",
            "@Suppress(\"a\") { 1 }",
            "() -> String",
            Some("String"),
        ),
        (
            "a labeled lambda",
            "l@{ 1 }",
            "() -> String",
            Some("String"),
        ),
        (
            "an anonymous function",
            "fun(): Int { return 1 }",
            "() -> String",
            Some("String"),
        ),
        ("a class without a single method", "{ 1 }", "String", None),
    ] {
        assert_eq!(
            recorded(argument, param, None).as_deref(),
            expected,
            "{what}: `{argument}` for `{param}`"
        );
    }
}

#[test]
fn a_recorded_result_type_is_replaced_only_when_it_was_open() {
    for (known, param, expected) in [
        ("Int", "() -> String", "Int"),
        ("var", "() -> String", "String"),
        ("j.List<var>", "() -> String", "String"),
        ("Int", "() -> var", "Int"),
    ] {
        assert_eq!(
            recorded("{ 1 }", param, Some(known)).as_deref(),
            Some(expected),
            "`{known}` recorded before `{param}`"
        );
    }
    let open = recorded("{ 1 }", "() -> var", None);
    assert_eq!(
        recorded("{ 1 }", "() -> j.List<var>", Some("var")),
        open,
        "an open type stays for another open one"
    );
}
