// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a result says of the body's function literals: the parameter and the
//! receiver, how each runs and completes, and whether its value is used.

use vlie_binary_declarations::InvocationKind;
use vlie_hir_queries::{ExprId, ParameterlessLambda, ScopeIdx};
use vlie_inference_context::InferenceContext;
use vlie_inference_context::context::LambdaReceiver;
use vlie_inference_context::state::ImplicitIt;
use vlie_salsa::Db;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

use super::{boolean, int, java, kotlin};
use crate::support::{at, class_id, class_of, context, finished, receiver_capture};

fn function<'db>(db: &'db dyn Db, params: &[Type<'db>]) -> Type<'db> {
    let kind = TypeKind::Function {
        params: params.into(),
        ret: int(db),
        receiver: None,
        suspend: false,
    };
    Type::new(db, kind, Nullability::NotNull)
}

const SOURCE: &str = "fun f() { val a = { 1 }; val b = { 2 } }
class Sam";

/// The parameter of a lambda that converts to an interface is in no function
/// type, so it is a fact of its own.
#[test]
fn only_a_converted_lambda_has_its_parameter_recorded() {
    let (db, file) = kotlin(SOURCE);
    let sam = class_of(&context(&*db, file, 0), "Sam", &[]);
    let boolean = boolean(&*db);
    let one = function(&*db, &[boolean]);
    let two = function(&*db, &[boolean, boolean]);
    for (name, target, own, ty, recorded, parameter) in [
        (
            "an interface",
            sam,
            true,
            Some(int(&*db)),
            true,
            Some(int(&*db)),
        ),
        (
            "a function of one",
            one,
            true,
            Some(int(&*db)),
            false,
            Some(boolean),
        ),
        ("a function of two", two, true, Some(int(&*db)), false, None),
        (
            "the parameter of another",
            sam,
            false,
            Some(int(&*db)),
            false,
            None,
        ),
        ("an unknown parameter", sam, true, None, false, None),
    ] {
        let mut ctx = context(&*db, file, 0);
        let (lambda, other) = (at(&ctx, "{ 1 }"), at(&ctx, "{ 2 }"));
        ctx.in_progress
            .record_expr(lambda, InferTy::Resolved(target));
        let of = if own { lambda } else { other };
        let it = ImplicitIt {
            lambda: ParameterlessLambda::Own(of),
            ty,
        };
        ctx.implicit_its.insert(lambda, Some(it));
        ctx.implicit_its.insert(other, None);
        let result = finished(ctx);
        assert_eq!(result.has_extras(), recorded, "{name}");
        assert_eq!(
            result.implicit_lambda_param(lambda, &*db),
            parameter,
            "{name}"
        );
    }
}

/// The parameter of a lambda around the class belongs to the body around it.
#[test]
fn the_parameter_of_an_enclosing_lambda_is_not_recorded() {
    let (db, file) = kotlin(SOURCE);
    let mut ctx = context(&*db, file, 0);
    let it = ImplicitIt {
        lambda: ParameterlessLambda::Enclosing,
        ty: Some(int(&*db)),
    };
    let lambda = at(&ctx, "{ 1 }");
    ctx.implicit_its.insert(lambda, Some(it));
    assert!(!finished(ctx).has_extras());
}

fn receiver_of<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    value: ExprId<'db>,
    ty: Type<'db>,
) -> ScopeIdx<'db> {
    let scope = ctx.bwsm.scopes.scope_of(value);
    let receiver = LambdaReceiver { lambda, ty };
    ctx.lambda_receiver_scopes.insert(scope, receiver);
    scope
}

/// `this@label` finds the receiver by the label written on the literal, or by
/// the name of the call it is an argument of.
#[test]
fn a_receiver_has_the_label_of_its_literal() {
    let (db, file) = kotlin("fun f() { g({ 1 }, own@{ 2 }); val x = { 3 } }");
    let mut ctx = context(&*db, file, 0);
    let scopes = [("{ 1 }", "1"), ("{ 2 }", "2"), ("{ 3 }", "3")].map(|(lambda, value)| {
        let (lambda, value) = (at(&ctx, lambda), at(&ctx, value));
        receiver_of(&mut ctx, lambda, value, int(&*db))
    });
    let result = finished(ctx);
    let labels = scopes.map(|scope| result.lambda_receiver_with_label(scope));
    let int = int(&*db);
    assert_eq!(
        labels,
        [
            Some((int, Some("g"))),
            Some((int, Some("own"))),
            Some((int, None))
        ]
    );
}

/// A receiver that no result can hold is no receiver.
#[test]
fn a_receiver_of_an_undecided_type_is_left_out() {
    let (db, file) = java("class Box<T> { void f() { Runnable a = () -> g(1); } }");
    let mut ctx = context(&*db, file, 0);
    let (lambda, value) = (at(&ctx, "() -> g(1)"), at(&ctx, "g(1)"));
    let class = class_of(&ctx, "Box", &[]);
    let capture = receiver_capture(&*db, class_id(&*db, file, "Box"), class);
    let scope = receiver_of(&mut ctx, lambda, value, capture);
    assert_eq!(finished(ctx).lambda_receiver(scope), None);
}

/// A literal that runs in place has the count its contract gives, if any. One
/// that is stored doesn't run here at all.
#[test]
fn a_literal_says_how_often_it_runs_in_place() {
    let (db, file) = kotlin("fun f() { a { 1 }; b { 2 }; c { 3 }; d { 4 } }");
    let mut ctx = context(&*db, file, 0);
    let literals = ["{ 1 }", "{ 2 }", "{ 3 }", "{ 4 }"].map(|source| at(&ctx, source));
    let [once, repeated, uncounted, stored] = literals;
    ctx.in_place_closures.extend([once, repeated, uncounted]);
    for (lambda, kind) in [
        (once, InvocationKind::ExactlyOnce),
        (repeated, InvocationKind::AtLeastOnce),
        (stored, InvocationKind::ExactlyOnce),
    ] {
        ctx.in_place_lambdas.insert(lambda, kind);
    }
    let result = finished(ctx);
    assert_eq!(
        literals.map(|lambda| result.lambda_invocation(lambda)),
        [
            Some(Some(InvocationKind::ExactlyOnce)),
            Some(Some(InvocationKind::AtLeastOnce)),
            Some(None),
            None,
        ]
    );
}

/// A literal completes when its exit can be reached. One that the walk didn't
/// attribute has no outcome.
#[test]
fn a_literal_says_whether_it_completes() {
    let (db, file) = kotlin("fun f() { a { 1 }; b { 2 }; c { 3 }; d { 4 } }");
    let mut ctx = context(&*db, file, 0);
    let literals = ["{ 1 }", "{ 2 }", "{ 3 }", "{ 4 }"].map(|source| at(&ctx, source));
    let [live, dead, without_exit, _] = literals;
    let exit = ctx.refinements.freeze_point();
    ctx.refinements.record_lambda_exit(live, Some(exit));
    ctx.refinements.record_lambda_exit(without_exit, None);
    ctx.refinements.end_normal_flow();
    let exit = ctx.refinements.freeze_point();
    ctx.refinements.record_lambda_exit(dead, Some(exit));
    let result = finished(ctx);
    assert_eq!(
        literals.map(|lambda| result.lambda_completes_normally(lambda)),
        [Some(true), Some(false), Some(false), None]
    );
}

/// The bodies of inner classes ask which closures run in place only to learn
/// when a captured local is written, so a body with no such local says none.
#[test]
fn closures_are_listed_for_captured_writes_alone() {
    for (source, captured) in [
        ("fun f() { var x = 1; a { x = 2 } }", true),
        ("fun f() { var x = 1; a { g() } }", false),
    ] {
        let (db, file) = kotlin(source);
        let mut ctx = context(&*db, file, 0);
        let lambda = at(&ctx, if captured { "{ x = 2 }" } else { "{ g() }" });
        ctx.in_place_closures.insert(lambda);
        let result = finished(ctx);
        assert_eq!(result.has_capture_candidates(), captured, "{source}");
        let listed: &[ExprId<'_>] = if captured { &[lambda] } else { &[] };
        assert_eq!(result.capture_in_place_closures(), listed, "{source}");
    }
}

/// Whether a lambda's value is dropped follows from its published type, which
/// the caller reads with the finished walk.
#[test]
fn a_discarded_value_is_decided_from_the_published_types() {
    let (db, file) = kotlin("fun f() { a { 1 }; b { 2 } }");
    let mut ctx = context(&*db, file, 0);
    let (first, second) = (at(&ctx, "{ 1 }"), at(&ctx, "{ 2 }"));
    for (lambda, ty) in [
        (first, InferTy::IntLiteral),
        (second, InferTy::DoubleLiteral),
    ] {
        ctx.in_progress.record_expr(lambda, ty);
    }
    let (result, _) = ctx.fixup_with_lowering_facts(
        Vec::new(),
        |ctx, types| {
            let of = |lambda: ExprId<'_>| types[lambda.into_raw().into_u32() as usize];
            assert_eq!(types.len(), ctx.bwsm.body.exprs.len());
            [first, second]
                .into_iter()
                .filter(|lambda| of(*lambda) == Some(ctx.value_type(PrimitiveType::Int)))
                .collect()
        },
        |_| panic!("lowering facts were not asked for"),
    );
    assert!(result.discards_lambda_value(first));
    assert!(!result.discards_lambda_value(second));
}
