// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_binary_declarations::InvocationKind;
use vlie_core::Language;
use vlie_hir_queries::Expr;
use vlie_inference_call_completion::invocation_and_lambda_attribution::finish_lambda_body;
use vlie_inference_context::context::{Expected, LambdaReturnExit};
use vlie_inference_flow_attribution::smart_cast_invalidation::begin_lambda_body;
use vlie_inference_flow_facts::{NarrowTarget, Narrowing};
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type};

use crate::setup::{binding, call, class, kotlin, seed, with_body};

#[test]
fn review_lambda_normal_exit_joins_or_restores_entry_facts() {
    for invocation in [
        None,
        Some(InvocationKind::ExactlyOnce),
        Some(InvocationKind::Optional),
    ] {
        kotlin("class A; fun test(x: A?, y: A?, z: A?) = f { x }", |ctx| {
            let lambda = call(ctx, "f").1[0];
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
                panic!("lambda")
            };
            let x = NarrowTarget::Local(binding(ctx, "x"));
            let y = NarrowTarget::Local(binding(ctx, "y"));
            let z = NarrowTarget::Local(binding(ctx, "z"));
            let a = class(ctx, "A");
            seed(ctx, body, a);
            ctx.refinements.narrow_target(&x, Narrowing::NotNull);
            ctx.refinements.narrow_target(&y, Narrowing::NotNull);
            if invocation.is_some() {
                ctx.in_place_closures.insert(lambda);
            }
            begin_lambda_body(ctx, lambda, body, invocation, Expected::Unknown);
            ctx.refinements.clear_target(&y);
            ctx.refinements.narrow_target(&z, Narrowing::NotNull);
            assert!(ctx.refinements.has_narrowing(&x), "{invocation:?}");
            assert!(!ctx.refinements.has_narrowing(&y), "{invocation:?}");
            assert!(ctx.refinements.has_narrowing(&z), "{invocation:?}");

            let result = finish_lambda_body::<InferenceWalk>(ctx, lambda, InferTy::Resolved(a));
            assert_eq!(result, InferTy::Resolved(a), "{invocation:?}");
            assert!(ctx.refinements.has_normal_flow(), "{invocation:?}");
            assert!(ctx.refinements.has_narrowing(&x), "{invocation:?}");
            assert_eq!(
                ctx.refinements.has_narrowing(&y),
                invocation.is_none(),
                "{invocation:?}"
            );
            assert!(!ctx.refinements.has_narrowing(&z), "{invocation:?}");
            assert!(ctx.lambda_return_frames.is_empty(), "{invocation:?}");
            let exits = &ctx.lambda_value_exits[&lambda];
            let Expr::Block {
                tail: Some(tail), ..
            } = ctx.bwsm.body.exprs[body]
            else {
                panic!("body block with value tail");
            };
            assert_eq!(exits.tails, vec![tail], "{invocation:?}");
            assert!(exits.returns.is_empty(), "{invocation:?}");
            assert!(exits.frame_target.is_none(), "{invocation:?}");
            assert!(ctx.in_progress.diagnostics.is_empty(), "{invocation:?}");
        });
    }
}

#[test]
fn review_lambda_diverging_in_place_exits_obey_invocation_bounds() {
    for (invocation, caller_reaches) in [
        (Some(InvocationKind::ExactlyOnce), false),
        (Some(InvocationKind::AtLeastOnce), false),
        (Some(InvocationKind::Optional), true),
        (None, true),
    ] {
        kotlin("class A; fun test(x: A?) = f { throw Boom() }", |ctx| {
            let lambda = call(ctx, "f").1[0];
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
                panic!("lambda")
            };
            let target = NarrowTarget::Local(binding(ctx, "x"));
            ctx.refinements.narrow_target(&target, Narrowing::NotNull);
            ctx.in_place_closures.insert(lambda);
            let never = Type::new_never(ctx.db, Nullability::NotNull);
            seed(ctx, body, never);
            begin_lambda_body(ctx, lambda, body, invocation, Expected::Unknown);
            assert!(ctx.refinements.has_normal_flow(), "{invocation:?}");
            ctx.refinements.clear_target(&target);
            ctx.refinements.end_normal_flow();
            let result = finish_lambda_body::<InferenceWalk>(ctx, lambda, InferTy::Resolved(never));
            assert_eq!(result, InferTy::Resolved(never), "{invocation:?}");
            assert_eq!(
                ctx.refinements.has_normal_flow(),
                caller_reaches,
                "{invocation:?}"
            );
            assert!(ctx.refinements.has_narrowing(&target), "{invocation:?}");
            assert!(ctx.lambda_return_frames.is_empty(), "{invocation:?}");
            assert!(
                ctx.lambda_value_exits[&lambda].tails.is_empty(),
                "{invocation:?}"
            );
            assert!(
                ctx.lambda_value_exits[&lambda].returns.is_empty(),
                "{invocation:?}"
            );
            assert!(ctx.in_progress.diagnostics.is_empty(), "{invocation:?}");
        });
    }
}

#[test]
fn review_lambda_live_return_edge_prevents_guaranteed_invocation_from_diverging() {
    for invocation in [InvocationKind::ExactlyOnce, InvocationKind::AtLeastOnce] {
        kotlin("class A; fun test(x: A?, a: A) = f { a }", |ctx| {
            let lambda = call(ctx, "f").1[0];
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
                panic!("lambda")
            };
            let a = class(ctx, "A");
            let target = NarrowTarget::Local(binding(ctx, "x"));
            ctx.refinements.narrow_target(&target, Narrowing::NotNull);
            ctx.in_place_closures.insert(lambda);
            seed(ctx, body, a);
            begin_lambda_body(ctx, lambda, body, Some(invocation), Expected::Unknown);
            ctx.refinements.clear_target(&target);
            let return_node = ctx.refinements.freeze_point();
            let frame = ctx.lambda_return_frames.last_mut().expect("frame");
            frame.returns.push((Some(body), InferTy::Resolved(a)));
            frame.return_exits.push(LambdaReturnExit {
                try_depth: 0,
                node: return_node,
                through_finally: false,
            });
            ctx.refinements.end_normal_flow();
            let never = Type::new_never(ctx.db, Nullability::NotNull);
            let result = finish_lambda_body::<InferenceWalk>(ctx, lambda, InferTy::Resolved(never));
            assert_eq!(result, InferTy::Resolved(a), "{invocation:?}");
            assert!(ctx.refinements.has_normal_flow(), "{invocation:?}");
            assert!(!ctx.refinements.has_narrowing(&target), "{invocation:?}");
            assert!(ctx.lambda_return_frames.is_empty(), "{invocation:?}");
            let exits = &ctx.lambda_value_exits[&lambda];
            assert_eq!(exits.returns, vec![body], "{invocation:?}");
            assert!(exits.tails.is_empty(), "{invocation:?}");
        });
    }
}

#[test]
fn review_lambda_dead_return_edge_cannot_make_mandatory_call_reachable() {
    kotlin("class A; fun test(a: A) = f { a }", |ctx| {
        let lambda = call(ctx, "f").1[0];
        let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
            panic!("lambda")
        };
        let a = class(ctx, "A");
        seed(ctx, body, a);
        ctx.in_place_closures.insert(lambda);
        begin_lambda_body(
            ctx,
            lambda,
            body,
            Some(InvocationKind::ExactlyOnce),
            Expected::Unknown,
        );
        ctx.refinements.end_normal_flow();
        let dead_return = ctx.refinements.freeze_point();
        assert!(!ctx.refinements.reaches(dead_return));
        ctx.lambda_return_frames
            .last_mut()
            .expect("frame")
            .return_exits
            .push(LambdaReturnExit {
                try_depth: 0,
                node: dead_return,
                through_finally: false,
            });
        let never = Type::new_never(ctx.db, Nullability::NotNull);
        assert_eq!(
            finish_lambda_body::<InferenceWalk>(ctx, lambda, InferTy::Resolved(never)),
            InferTy::Resolved(never),
        );
        assert!(!ctx.refinements.has_normal_flow());
        assert!(ctx.lambda_return_frames.is_empty());
        assert!(ctx.lambda_value_exits[&lambda].tails.is_empty());
    });
}

#[test]
fn review_lambda_dead_lexical_entry_remains_dead_after_live_body() {
    kotlin("class A; fun test(a: A) = f { a }", |ctx| {
        let lambda = call(ctx, "f").1[0];
        let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
            panic!("lambda")
        };
        let a = class(ctx, "A");
        seed(ctx, body, a);
        ctx.in_place_closures.insert(lambda);
        ctx.refinements.end_normal_flow();
        assert!(!ctx.refinements.has_normal_flow());
        begin_lambda_body(
            ctx,
            lambda,
            body,
            Some(InvocationKind::Optional),
            Expected::Unknown,
        );
        assert!(ctx.refinements.has_normal_flow());
        assert_eq!(
            finish_lambda_body::<InferenceWalk>(ctx, lambda, InferTy::Resolved(a)),
            InferTy::Resolved(a),
        );
        assert!(!ctx.refinements.has_normal_flow());
        let Expr::Block {
            tail: Some(tail), ..
        } = ctx.bwsm.body.exprs[body]
        else {
            panic!("body block with value tail");
        };
        assert_eq!(ctx.lambda_value_exits[&lambda].tails, vec![tail]);
        assert!(ctx.lambda_return_frames.is_empty());
    });
}

#[test]
fn review_lambda_join_intersects_two_return_edges_and_normal_tail() {
    kotlin(
        "class A; fun test(x: A?, y: A?, z: A?, a: A) = f { a }",
        |ctx| {
            let lambda = call(ctx, "f").1[0];
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
                panic!("lambda")
            };
            let a = class(ctx, "A");
            let x = NarrowTarget::Local(binding(ctx, "x"));
            let y = NarrowTarget::Local(binding(ctx, "y"));
            let z = NarrowTarget::Local(binding(ctx, "z"));
            for target in [&x, &y, &z] {
                ctx.refinements.narrow_target(target, Narrowing::NotNull);
            }
            ctx.in_place_closures.insert(lambda);
            seed(ctx, body, a);
            begin_lambda_body(
                ctx,
                lambda,
                body,
                Some(InvocationKind::ExactlyOnce),
                Expected::Type(InferTy::Resolved(a)),
            );
            let entry = ctx.refinements.freeze_point();
            ctx.refinements.clear_target(&x);
            let first = ctx.refinements.freeze_point();
            ctx.refinements.follow_point(entry);
            ctx.refinements.clear_target(&y);
            let second = ctx.refinements.freeze_point();
            ctx.refinements.follow_point(entry);
            ctx.refinements.clear_target(&z);
            let frame = ctx.lambda_return_frames.last_mut().expect("frame");
            frame.returns.push((Some(body), InferTy::Resolved(a)));
            for node in [first, second] {
                frame.return_exits.push(LambdaReturnExit {
                    try_depth: 0,
                    node,
                    through_finally: false,
                });
            }
            assert_eq!(
                finish_lambda_body::<InferenceWalk>(ctx, lambda, InferTy::Resolved(a)),
                InferTy::Resolved(a),
            );
            assert!(ctx.refinements.has_normal_flow());
            for target in [&x, &y, &z] {
                assert!(!ctx.refinements.has_narrowing(target), "{target:?}");
            }
            let exits = &ctx.lambda_value_exits[&lambda];
            assert_eq!(exits.returns, vec![body]);
            let Expr::Block {
                tail: Some(tail), ..
            } = ctx.bwsm.body.exprs[body]
            else {
                panic!("body block with value tail");
            };
            assert_eq!(exits.tails, vec![tail]);
            assert_eq!(exits.frame_target, Some(InferTy::Resolved(a)));
            assert!(ctx.lambda_return_frames.is_empty());
        },
    );
}

#[test]
fn review_java_finish_lambda_restores_entry_and_keeps_raw_body_type() {
    with_body(
        "class C { void test(C x, C y) { f(() -> x); } }",
        Language::Java,
        |ctx| {
            let lambda = call(ctx, "f").1[0];
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
                panic!("lambda")
            };
            let x = NarrowTarget::Local(binding(ctx, "x"));
            let y = NarrowTarget::Local(binding(ctx, "y"));
            let c = class(ctx, "C");
            let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
            ctx.refinements.narrow_target(&x, Narrowing::NotNull);
            seed(ctx, body, c);

            ctx.in_place_closures.insert(lambda);
            begin_lambda_body(
                ctx,
                lambda,
                body,
                Some(InvocationKind::ExactlyOnce),
                Expected::Unknown,
            );
            ctx.lambda_return_frames
                .last_mut()
                .expect("frame")
                .returns
                .push((Some(body), InferTy::Resolved(int)));
            ctx.refinements.clear_target(&x);
            ctx.refinements.narrow_target(&y, Narrowing::NotNull);
            ctx.refinements.end_normal_flow();
            assert_eq!(
                finish_lambda_body::<InferenceWalk>(ctx, lambda, InferTy::Resolved(c)),
                InferTy::Resolved(c),
            );
            assert!(ctx.refinements.has_normal_flow());
            assert!(ctx.refinements.has_narrowing(&x));
            assert!(!ctx.refinements.has_narrowing(&y));
            assert!(ctx.lambda_return_frames.is_empty());
            assert!(!ctx.lambda_value_exits.contains_key(&lambda));
            assert!(!ctx.kotlin_joined_lambda_results.contains_key(&lambda));
        },
    );
}

#[test]
fn review_nested_lambda_finish_preserves_outer_return_frame_and_entry() {
    kotlin(
        "class A; fun test(a: A, b: A?) = outer { inner { a } }",
        |ctx| {
            let outer = call(ctx, "outer").1[0];
            let inner = call(ctx, "inner").1[0];
            let Expr::Lambda {
                body: outer_body, ..
            } = ctx.bwsm.body.exprs[outer]
            else {
                panic!("outer")
            };
            let Expr::Lambda {
                body: inner_body, ..
            } = ctx.bwsm.body.exprs[inner]
            else {
                panic!("inner")
            };
            let a = class(ctx, "A");
            let b = NarrowTarget::Local(binding(ctx, "b"));
            seed(ctx, outer_body, a);
            seed(ctx, inner_body, a);
            begin_lambda_body(ctx, outer, outer_body, None, Expected::Unknown);
            ctx.refinements.narrow_target(&b, Narrowing::NotNull);
            let outer_frame = ctx.lambda_return_frames.last_mut().expect("outer frame");
            outer_frame
                .returns
                .push((Some(outer_body), InferTy::Resolved(a)));
            begin_lambda_body(ctx, inner, inner_body, None, Expected::Unknown);
            ctx.refinements.clear_target(&b);

            assert_eq!(
                finish_lambda_body::<InferenceWalk>(ctx, inner, InferTy::Resolved(a)),
                InferTy::Resolved(a),
            );
            assert_eq!(ctx.lambda_return_frames.len(), 1);
            let frame = &ctx.lambda_return_frames[0];
            assert_eq!(frame.lambda, outer);
            assert_eq!(
                frame.returns,
                vec![(Some(outer_body), InferTy::Resolved(a))]
            );
            assert!(ctx.refinements.has_narrowing(&b));
            assert!(ctx.lambda_value_exits.contains_key(&inner));
            assert!(!ctx.lambda_value_exits.contains_key(&outer));

            assert_eq!(
                finish_lambda_body::<InferenceWalk>(ctx, outer, InferTy::Resolved(a)),
                InferTy::Resolved(a),
            );
            assert!(!ctx.refinements.has_narrowing(&b));
            assert!(ctx.lambda_return_frames.is_empty());
            assert!(ctx.lambda_value_exits.contains_key(&outer));
        },
    );
}
