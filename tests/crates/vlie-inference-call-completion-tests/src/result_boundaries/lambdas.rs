// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn kotlin_anonymous_function_block_discards_tail_but_expression_body_retains_it() {
    for (source, block) in [
        ("class A; fun test(a: A) = f(fun() { a })", true),
        ("class A; fun test(a: A) = f(fun() = a)", false),
    ] {
        kotlin(source, |ctx| {
            let (_, args) = call(ctx, "f");
            let lambda = args[0];
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
                panic!("anonymous function")
            };
            let a = class(ctx, "A");
            seed(ctx, body, a);
            let result = invocation_and_lambda_attribution::infer_lambda_body::<InferenceWalk>(
                ctx, lambda, body,
            );
            let expected = if block { ctx.unit_type() } else { a };
            assert_eq!(result, InferTy::Resolved(expected), "{source}");
            assert!(ctx.lambda_return_frames.is_empty(), "{source}");
            assert!(ctx.refinements.has_normal_flow(), "{source}");
            let exits = &ctx.lambda_value_exits[&lambda];
            assert!(exits.returns.is_empty(), "{source}");
            if block {
                assert!(exits.tails.is_empty(), "{source}");
            } else {
                assert_eq!(exits.tails, vec![body], "{source}");
            }
        });
    }
}

#[test]
fn finish_lambda_joins_local_returns_with_normal_tail_or_divergence() {
    kotlin(
        "open class A; class B : A(); fun test(a: A, b: B) = f { b }",
        |ctx| {
            let (_, args) = call(ctx, "f");
            let lambda = args[0];
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
                panic!("lambda")
            };
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            seed(ctx, body, b);
            for diverges in [false, true] {
                begin_lambda_body(ctx, lambda, body, None, Expected::Unknown);
                let frame = ctx.lambda_return_frames.last_mut().expect("active lambda");
                frame.returns.push((Some(body), InferTy::Resolved(a)));
                if diverges {
                    ctx.refinements.end_normal_flow();
                }
                let result = invocation_and_lambda_attribution::finish_lambda_body::<InferenceWalk>(
                    ctx,
                    lambda,
                    InferTy::Resolved(b),
                );
                assert_eq!(result, InferTy::Resolved(a), "diverges={diverges}");
                assert!(ctx.lambda_return_frames.is_empty(), "diverges={diverges}");
                assert!(ctx.refinements.has_normal_flow(), "diverges={diverges}");
                let exits = &ctx.lambda_value_exits[&lambda];
                assert_eq!(exits.returns, vec![body], "diverges={diverges}");
                assert_eq!(exits.tails.is_empty(), diverges, "diverges={diverges}");
            }
        },
    );
}
