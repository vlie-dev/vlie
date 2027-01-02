// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixture::{applied, context, java, nominal};
use vlie_hir_queries::Expr;
use vlie_inference_receiver_lookup::call_site::invocation_is_unchecked;
use vlie_inference_receiver_lookup::java_invocation_parts::*;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

#[test]
fn unknown_type_arguments_replace_only_matching_owner_and_index() {
    let (fixture, _) = java("class C {}");
    let db = fixture.db();
    let owner = nominal(db, "p", "C");
    let other = nominal(db, "p", "Other");
    let t0 = placeholder(db, owner, 0);
    let t1 = placeholder(db, owner, 1);
    let u0 = placeholder(db, other, 0);
    let nested = applied(db, other, &[TypeArg::Invariant(t0)]);
    let ty = applied(
        db,
        owner,
        &[
            TypeArg::Invariant(t0),
            TypeArg::Invariant(t1),
            TypeArg::Invariant(u0),
            TypeArg::Covariant(nested),
            TypeArg::Star,
        ],
    );
    let result = unknown_where(db, owner, ty, &|index| index == 0);
    let expected_nested = applied(db, other, &[TypeArg::Star]);
    let expected = applied(
        db,
        owner,
        &[
            TypeArg::Star,
            TypeArg::Invariant(t1),
            TypeArg::Invariant(u0),
            TypeArg::Covariant(expected_nested),
            TypeArg::Star,
        ],
    );
    assert_eq!(result, expected);
    assert_eq!(unknown_where(db, owner, t0, &|_| true), t0);
    assert_eq!(t0.nullability(db), Nullability::NotNull);
    assert!(
        matches!(t0.kind(db), TypeKind::TypeParam { owner: actual, index: 0 } if *actual == owner)
    );
}

#[test]
fn unchecked_reduction_records_call_even_before_invocation_is_available() {
    let (fixture, file) = java("class X { void f() { g(); h(); } }");
    let mut ctx = context(fixture.db(), file, 0, 0);
    let calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter(|(_, expr)| matches!(expr, Expr::Call { .. }))
        .map(|(id, _)| id)
        .collect();
    assert_eq!(calls.len(), 2);
    assert!(!invocation_is_unchecked(&ctx, calls[0]));
    mark_invocation_unchecked(&mut ctx, calls[0]);
    assert!(invocation_is_unchecked(&ctx, calls[0]));
    assert!(!invocation_is_unchecked(&ctx, calls[1]));
}

#[test]
fn nested_invocation_replacement_rewrites_direct_pair_and_lambda_result() {
    use vlie_hir_queries::Body;
    use vlie_inference_context::state::{
        Joined, JoinedKind, JoinedLambda, LambdaResult, NestedCall,
    };
    use vlie_type_model::PrimitiveType;
    let (fixture, _) = java("class X {}");
    let db = fixture.db();
    let mut body = Body::default();
    let target = body.exprs.alloc(Expr::Missing);
    let sibling = body.exprs.alloc(Expr::Missing);
    let owner = nominal(db, "p", "Method");
    let formal = placeholder(db, owner, 0);
    let replaced = Type::new_primitive(db, PrimitiveType::Int);
    let call = |id| {
        Box::new(NestedCall {
            call: id,
            owner,
            declared_bounds: vec![],
            pairs: vec![],
            joined: vec![],
            ret: formal,
            throws: vec![],
            exact: vec![],
            recorded: vec![],
            pending: vec![],
        })
    };
    let mut pairs = [(formal, formal), (formal, formal)];
    let mut joined = vec![
        Joined {
            pair: 0,
            kind: JoinedKind::Call(call(target)),
        },
        Joined {
            pair: 1,
            kind: JoinedKind::Call(call(sibling)),
        },
    ];
    assert!(replace_nested_call_in_joined(
        &mut joined,
        &mut pairs,
        target,
        replaced
    ));
    assert_eq!(pairs, [(formal, replaced), (formal, formal)]);
    assert_eq!(joined.len(), 1);
    assert!(matches!(&joined[0].kind, JoinedKind::Call(call) if call.call == sibling));
    assert!(!replace_nested_call_in_joined(
        &mut joined,
        &mut pairs,
        target,
        replaced
    ));
    let mut joined = vec![Joined {
        pair: 0,
        kind: JoinedKind::Lambda(JoinedLambda {
            params: None,
            results: vec![
                LambdaResult::Call(call(target)),
                LambdaResult::Call(call(sibling)),
            ],
        }),
    }];
    assert!(replace_nested_call_in_joined(
        &mut joined,
        &mut pairs,
        target,
        replaced
    ));
    let JoinedKind::Lambda(lambda) = &joined[0].kind else {
        panic!("expected preserved lambda")
    };
    assert!(matches!(lambda.results[0], LambdaResult::Type(ty) if ty == replaced));
    assert!(matches!(&lambda.results[1], LambdaResult::Call(call) if call.call == sibling));
}

#[test]
fn invocation_schedule_visits_outer_receiver_and_arguments_before_call() {
    use vlie_hir_queries::Body;
    use vlie_inference_context::{
        context::Expected,
        expression_walk::{PostStep, Step},
    };
    let mut body = Body::default();
    let outer = body.exprs.alloc(Expr::Missing);
    let receiver = body.exprs.alloc(Expr::Missing);
    let first = body.exprs.alloc(Expr::Missing);
    let second = body.exprs.alloc(Expr::Missing);
    let call = body.exprs.alloc(Expr::Missing);
    let mut stack = Vec::new();
    schedule_call(
        &mut stack,
        call,
        Some(receiver),
        Some(outer),
        &[first, second],
    );
    for child in [outer, receiver, first, second] {
        assert!(matches!(
            stack.pop(),
            Some(Step::PushExpected(Expected::Nothing))
        ));
        assert!(matches!(stack.pop(), Some(Step::Eval(id)) if id == child));
        assert!(matches!(stack.pop(), Some(Step::PopExpected)));
    }
    assert!(matches!(stack.pop(), Some(Step::Post(PostStep::CallAfterArgs(id))) if id == call));
    assert!(stack.is_empty());
    schedule_call(&mut stack, call, None, None, &[]);
    assert!(matches!(stack.pop(), Some(Step::Post(PostStep::CallAfterArgs(id))) if id == call));
    assert!(stack.is_empty());
}

#[test]
fn mark_unchecked_updates_existing_invocation_record() {
    use vlie_inference_context::context::Invocation;
    let (fixture, file) = java("class X { void f() { g(); } }");
    let db = fixture.db();
    let mut ctx = context(db, file, 0, 0);
    let call = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Call { .. }))[0];
    ctx.in_progress.invocations.insert(
        call,
        Invocation {
            polymorphic_signature: false,
            member: (nominal(db, "p", "C"), 0),
            vararg_element: None,
            method_type_params: None,
            signature_parameters: None,
            signature_result: None,
            unchecked_args: vec![],
            unchecked_bound: false,
        },
    );
    assert!(!ctx.in_progress.invocations[&call].is_unchecked());
    mark_invocation_unchecked(&mut ctx, call);
    assert!(ctx.in_progress.invocations[&call].unchecked_bound);
    assert!(ctx.in_progress.invocations[&call].is_unchecked());
}
