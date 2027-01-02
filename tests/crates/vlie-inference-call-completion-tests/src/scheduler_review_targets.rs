// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_call_completion::kotlin_call_postponed;
use vlie_inference_context::{InferenceContext, PostStep, Step, context::Expected};
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, Type};

use crate::setup::{binding, call, class, function, kotlin, seed};

fn pop_argument<'db>(steps: &mut Vec<Step<'db>>, arg: ExprId<'db>) -> Expected<'db> {
    let Some(Step::PushExpected(expected)) = steps.pop() else {
        panic!("argument target")
    };
    assert!(matches!(steps.pop(), Some(Step::Eval(id)) if id == arg));
    assert!(matches!(steps.pop(), Some(Step::PopExpected)));
    expected
}

fn assert_continuation<'db>(steps: &mut Vec<Step<'db>>, expr: ExprId<'db>, resumed: bool) {
    assert!(
        matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall {
        expr: scheduled, resumed: again,
    })) if scheduled == expr && again == resumed)
    );
    assert!(steps.is_empty());
}

fn seed_function_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    formals: &[Type<'db>],
    ret: Type<'db>,
) {
    let value = function(ctx, None, formals, ret, Nullability::NotNull);
    let Expr::Call {
        receiver: Some(receiver),
        ..
    } = ctx.bwsm.body.exprs[expr]
    else {
        panic!("function receiver")
    };
    ctx.binding_types
        .insert(binding(ctx, "f"), InferTy::Resolved(value));
    seed(ctx, receiver, value);
}

#[test]
fn review_scheduler_sam_input_beats_unready_function_input_in_source_order() {
    kotlin(
        "class A; fun interface Sam { fun call(x: A): A }; \
         fun test(f: Any) = f.invoke({ it }, { it })",
        |ctx| {
            let (expr, args) = call(ctx, "invoke");
            let a = class(ctx, "A");
            let sam = class(ctx, "Sam");
            let error = Type::new_error(ctx.db);
            let unknown = function(ctx, None, &[error], a, Nullability::NotNull);
            seed_function_receiver(ctx, expr, &[unknown, sam], a);
            let mut steps = Vec::new();
            kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                ctx, &mut steps, expr, false,
            );
            assert_eq!(
                pop_argument(&mut steps, args[1]).ty(),
                Some(&InferTy::Resolved(sam))
            );
            assert_continuation(&mut steps, expr, false);
            assert!(!ctx.kotlin_suspended.contains_key(&expr));
            seed(ctx, args[1], sam);
            kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                ctx, &mut steps, expr, false,
            );
            assert_eq!(
                pop_argument(&mut steps, args[0]).ty(),
                Some(&InferTy::Resolved(unknown))
            );
            assert_continuation(&mut steps, expr, false);
        },
    );
}

#[test]
fn review_scheduler_waits_for_unknown_extension_receiver_despite_explicit_parameters() {
    kotlin(
        "class A; fun test(f: Any) = f.invoke({ x: A -> x }, { it })",
        |ctx| {
            let (expr, args) = call(ctx, "invoke");
            let a = class(ctx, "A");
            let error = Type::new_error(ctx.db);
            let first = function(ctx, Some(error), &[a], a, Nullability::NotNull);
            let second = function(ctx, Some(a), &[a], a, Nullability::NotNull);
            seed_function_receiver(ctx, expr, &[first, second], a);
            let mut steps = Vec::new();
            kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                ctx, &mut steps, expr, false,
            );
            assert_eq!(
                pop_argument(&mut steps, args[1]).ty(),
                Some(&InferTy::Resolved(second))
            );
            assert_continuation(&mut steps, expr, false);
            seed(ctx, args[1], second);
            kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                ctx, &mut steps, expr, false,
            );
            assert_eq!(
                pop_argument(&mut steps, args[0]).ty(),
                Some(&InferTy::Resolved(first))
            );
            assert_continuation(&mut steps, expr, false);
        },
    );
}

#[test]
fn review_scheduler_mixed_written_and_unwritten_parameters_wait_for_unwritten_input() {
    kotlin(
        "class A; fun test(f: Any) = f.invoke({ x: A, y -> x }, { it })",
        |ctx| {
            let (expr, args) = call(ctx, "invoke");
            let a = class(ctx, "A");
            let error = Type::new_error(ctx.db);
            let ready = function(ctx, None, &[a], a, Nullability::NotNull);
            // The first written annotation supplies only the first input.
            for (second, winner) in [(error, 1), (a, 0)] {
                let mixed = function(ctx, None, &[error, second], a, Nullability::NotNull);
                seed_function_receiver(ctx, expr, &[mixed, ready], a);
                ctx.open_calls.clear();
                ctx.callee_facts.clear();
                let mut steps = Vec::new();
                kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                    ctx, &mut steps, expr, false,
                );
                let expected = if winner == 0 { mixed } else { ready };
                assert_eq!(
                    pop_argument(&mut steps, args[winner]).ty(),
                    Some(&InferTy::Resolved(expected)),
                    "second input {second:?}",
                );
                assert_continuation(&mut steps, expr, false);
            }
        },
    );
}

#[test]
fn review_scheduler_bare_extension_function_value_maps_written_receiver_before_callback() {
    kotlin(
        "class A; class B; fun test(f: A.((B) -> B) -> B, a: A) = f(a) { it }",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let callback = function(ctx, None, &[b], b, Nullability::NotNull);
            let value = function(ctx, Some(a), &[callback], b, Nullability::NotNull);
            ctx.binding_types
                .insert(binding(ctx, "f"), InferTy::Resolved(value));
            let mut steps = Vec::new();
            kotlin_call_postponed::post_call_receiver::<InferenceWalk>(ctx, &mut steps, expr);
            assert_eq!(
                pop_argument(&mut steps, args[0]).ty(),
                Some(&InferTy::Resolved(a))
            );
            assert_continuation(&mut steps, expr, false);
            assert!(ctx.callee_facts.contains_key(&expr));
            seed(ctx, args[0], a);
            kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                ctx, &mut steps, expr, false,
            );
            assert_eq!(
                pop_argument(&mut steps, args[1]).ty(),
                Some(&InferTy::Resolved(callback))
            );
            assert_continuation(&mut steps, expr, false);
            assert!(ctx.pcla.is_empty());
            assert!(ctx.kotlin_suspended.is_empty());
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_scheduler_zero_argument_call_skips_callee_snapshot_and_posts_completion() {
    kotlin("class A; fun f(): A = A(); fun test() = f()", |ctx| {
        let (expr, args) = call(ctx, "f");
        assert!(args.is_empty());
        let mut steps = Vec::new();
        kotlin_call_postponed::post_call_receiver::<InferenceWalk>(ctx, &mut steps, expr);
        assert_continuation(&mut steps, expr, false);
        assert!(!ctx.callee_facts.contains_key(&expr));
        assert!(!ctx.open_calls.contains(&expr));
        InferenceWalk::with_post_call_args(
            |ctx, expr| {
                let a = class(ctx, "A");
                seed(ctx, expr, a);
            },
            || {
                kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                    ctx, &mut steps, expr, false,
                );
            },
        );
        assert!(steps.is_empty());
        assert_eq!(ctx.expr_ty(expr), InferTy::Resolved(class(ctx, "A")));
        assert!(!ctx.kotlin_suspended.contains_key(&expr));
    });
}
