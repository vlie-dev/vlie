// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Publication of selected call results and completion of their nested arguments.

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_call_completion::{
    call_result_completion::{
        ResultReceiver, finalize_nested_kotlin_args_against_params, infer_call_result,
        type_selected_member,
    },
    invocation_and_lambda_attribution::call_candidates,
};
use vlie_inference_context::{
    InferenceContext,
    state::{Applicability, CallCandidates, Candidate, NestedCall, Receiver, Site},
};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::setup::{call, class, kotlin, owner, seed};

fn pending<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> NestedCall<'db> {
    let owner = owner(ctx);
    NestedCall {
        call: expr,
        owner,
        declared_bounds: vec![Vec::new()],
        pairs: Vec::new(),
        joined: Vec::new(),
        ret: Type::new(
            ctx.db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::NotNull,
        ),
        throws: Vec::new(),
        exact: Vec::new(),
        recorded: Vec::new(),
        pending: Vec::new(),
    }
}

fn member_candidate<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    name: &str,
) -> Candidate<'db> {
    let TypeKind::Applied { base, .. } = receiver.kind(ctx.db) else {
        panic!("receiver class");
    };
    let member_index = ctx
        .type_decl(*base)
        .members(ctx.db)
        .iter()
        .find(|m| m.name.as_str() == name)
        .expect("fixture member")
        .member_index;
    let selected = ResolvedName::Member {
        owner: *base,
        member_index,
    };
    Candidate::of(ctx, &selected, Site::Receiver(Receiver::written(receiver)))
        .expect("member candidate")
}

fn written_receiver<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> ExprId<'db> {
    let Expr::Call {
        receiver: Some(receiver),
        ..
    } = ctx.bwsm.body.exprs[expr]
    else {
        panic!("written receiver")
    };
    receiver
}

fn assert_finished<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>, ty: Type<'db>) {
    assert_eq!(ctx.expr_ty(expr), InferTy::Resolved(ty));
    assert!(!ctx.nested_calls.contains_key(&expr));
    assert_eq!(ctx.in_progress.method_type_args[&expr].1, vec![ty]);
}

#[test]
fn infer_call_result_non_generic_member_finishes_nested_argument_against_formal() {
    kotlin(
        "class A; class B; class Host { fun take(x: A): B = B() }; \
         fun test(h: Host) = h.take(factory())",
        |ctx| {
            let (expr, args) = call(ctx, "take");
            let (factory, _) = call(ctx, "factory");
            assert_eq!(args, vec![factory]);
            let host = class(ctx, "Host");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let recv = written_receiver(ctx, expr);
            seed(ctx, recv, host);
            let error = Type::new_error(ctx.db);
            seed(ctx, factory, error);
            let nested = pending(ctx, factory);
            ctx.nested_calls.insert(factory, nested);
            let candidate = member_candidate(ctx, host, "take");
            assert!(!candidate.is_generic());
            let name = candidate.name.clone();
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "take",
                args: &args,
                arg_tys: &[InferTy::Resolved(error)],
                type_args: &[],
                pass: Pass::Declared,
            };
            ctx.record_lowering_facts = true;
            let resolved = infer_call_result::<InferenceWalk>(
                ctx,
                &call,
                &ResultReceiver {
                    expr: Some(recv),
                    inferred: &Some(InferTy::Resolved(host)),
                    resolved: Some(host),
                },
                &name,
                Some(candidate),
                Applicability::Applies,
            );
            assert_eq!(resolved, InferTy::Resolved(b));
            assert_finished(ctx, factory, a);
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert_eq!(ctx.call_arg_targets[&expr], vec![(factory, a)]);
            assert_eq!(
                ctx.kotlin_invocations[&expr]
                    .signature_parameters
                    .as_deref(),
                Some(&[a][..])
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn type_selected_member_non_generic_vararg_finishes_nested_fixed_and_repeated_values() {
    kotlin(
        "class A; class B; class C; class Host { fun take(x: A, vararg ys: B): C = C() }; \
         fun test(h: Host) = h.take(first(), second(), third())",
        |ctx| {
            let (expr, args) = call(ctx, "take");
            let host = class(ctx, "Host");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let recv = written_receiver(ctx, expr);
            seed(ctx, recv, host);
            let error = Type::new_error(ctx.db);
            for &arg in &args {
                seed(ctx, arg, error);
                let nested = pending(ctx, arg);
                ctx.nested_calls.insert(arg, nested);
            }
            let CallCandidates::Functions(mut candidates) = call_candidates::<InferenceWalk>(
                ctx,
                expr,
                Some(&InferTy::Resolved(host)),
                "take",
                &args,
                &[None, None, None],
            ) else {
                panic!("mapped receiver candidate")
            };
            assert_eq!(candidates.len(), 1);
            let candidate = candidates.pop().expect("mapped vararg candidate");
            assert_eq!(candidate.params, vec![a, b, b]);
            assert!(
                candidate
                    .kotlin_mapping
                    .as_ref()
                    .is_some_and(|mapping| mapping.varargs)
            );
            assert!(!candidate.is_generic());
            let ResolvedName::Member {
                owner,
                member_index,
            } = candidate.name
            else {
                panic!("member candidate")
            };
            ctx.record_lowering_facts = true;
            let result = type_selected_member::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &vec![InferTy::Resolved(error); args.len()],
                &args,
                &[],
                Some(host),
            );
            assert_eq!(result, Some(InferTy::Resolved(c)));
            assert_finished(ctx, args[0], a);
            assert_finished(ctx, args[1], b);
            assert_finished(ctx, args[2], b);
            assert_eq!(
                ctx.in_progress.call_resolutions.get(expr),
                Some(&Some((owner, member_index)))
            );
            assert_eq!(
                ctx.call_arg_targets[&expr],
                vec![(args[0], a), (args[1], b), (args[2], b)],
            );
            let fact = &ctx.kotlin_invocations[&expr];
            assert_eq!(fact.member, (owner, member_index));
            assert_eq!(fact.vararg_element, Some(b));
            assert!(!fact.awaits_completion);
            assert!(!fact.is_constructor);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn infer_call_result_generic_constructor_publishes_instantiation_and_lowering_facts() {
    kotlin(
        "class A; class Box<T>(val value: T); fun test(a: A) = Box(a)",
        |ctx| {
            let (expr, args) = call(ctx, "Box");
            let a = class(ctx, "A");
            let ty = class(ctx, "Box");
            let TypeKind::Applied { base, .. } = *ty.kind(ctx.db) else {
                panic!("constructor class")
            };
            seed(ctx, args[0], a);
            let CallCandidates::Functions(mut candidates) =
                call_candidates::<InferenceWalk>(ctx, expr, None, "Box", &args, &[Some(a)])
            else {
                panic!("constructor candidate");
            };
            assert_eq!(candidates.len(), 1);
            let selected = candidates.pop().expect("generic constructor");
            assert!(selected.is_generic());
            assert_eq!(
                selected.method_name.as_str(),
                vlie_item_tree::CONSTRUCTOR_NAME
            );
            let owner = selected
                .type_params
                .as_ref()
                .expect("class parameters")
                .owner;
            let name = selected.name.clone();
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "Box",
                args: &args,
                arg_tys: &[InferTy::Resolved(a)],
                type_args: &[],
                pass: Pass::Declared,
            };
            ctx.record_lowering_facts = true;
            let result = infer_call_result::<InferenceWalk>(
                ctx,
                &call,
                &ResultReceiver {
                    expr: None,
                    inferred: &None,
                    resolved: None,
                },
                &name,
                Some(selected),
                Applicability::Applies,
            );
            let InferTy::Resolved(result) = result else {
                panic!("constructor result")
            };
            assert!(
                matches!(result.kind(ctx.db), TypeKind::Applied { base: actual, args, .. }
                if *actual == base && args.as_ref() == [TypeArg::Invariant(a)])
            );
            assert_eq!(ctx.in_progress.method_type_args[&expr], (owner, vec![a]));
            let fact = &ctx.kotlin_invocations[&expr];
            assert_eq!(fact.member.0, base);
            assert!(fact.is_constructor);
            assert!(!fact.awaits_completion);
            assert_eq!(ctx.call_arg_targets[&expr], vec![(args[0], a)]);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn constructor_explicit_type_argument_finishes_nested_argument_and_records_constructor() {
    kotlin(
        "class A; class Box<T>(val value: T); fun test() = Box<A>(make())",
        |ctx| {
            let (expr, args) = call(ctx, "Box");
            let (make, _) = call(ctx, "make");
            let a = class(ctx, "A");
            let ty = class(ctx, "Box");
            let TypeKind::Applied { base, .. } = *ty.kind(ctx.db) else {
                panic!("constructor class")
            };
            let Expr::Call { type_args, .. } = &ctx.bwsm.body.exprs[expr] else {
                panic!("call")
            };
            let witnesses = type_args.to_vec();
            assert_eq!(witnesses.len(), 1);
            let error = Type::new_error(ctx.db);
            seed(ctx, make, error);
            let nested = pending(ctx, make);
            ctx.nested_calls.insert(make, nested);
            let CallCandidates::Functions(mut candidates) =
                call_candidates::<InferenceWalk>(ctx, expr, None, "Box", &args, &[None])
            else {
                panic!("constructor candidate")
            };
            assert_eq!(candidates.len(), 1);
            let selected = candidates.pop().expect("generic constructor");
            let name = selected.name.clone();
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "Box",
                args: &args,
                arg_tys: &[InferTy::Resolved(error)],
                type_args: &witnesses,
                pass: Pass::Declared,
            };
            ctx.record_lowering_facts = true;
            let result = infer_call_result::<InferenceWalk>(
                ctx,
                &call,
                &ResultReceiver {
                    expr: None,
                    inferred: &None,
                    resolved: None,
                },
                &name,
                Some(selected),
                Applicability::Applies,
            );
            let InferTy::Resolved(result) = result else {
                panic!("constructor result")
            };
            assert!(
                matches!(result.kind(ctx.db), TypeKind::Applied { base: actual, args, .. }
                if *actual == base && args.as_ref() == [TypeArg::Invariant(a)])
            );
            assert_finished(ctx, make, a);
            assert_eq!(ctx.in_progress.method_type_args[&expr].1, vec![a]);
            assert_eq!(ctx.call_arg_targets[&expr], vec![(make, a)]);
            let fact = &ctx.kotlin_invocations[&expr];
            assert_eq!(fact.member.0, base);
            assert!(fact.is_constructor);
            assert!(!fact.awaits_completion);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn nested_completion_without_problem_returns_false_and_preserves_expression() {
    kotlin("class A; fun test(a: A) = outer(a)", |ctx| {
        let (_, args) = call(ctx, "outer");
        let a = class(ctx, "A");
        seed(ctx, args[0], a);
        assert!(
            !finalize_nested_kotlin_args_against_params::<InferenceWalk>(ctx, &[a], false, &args,)
        );
        assert_eq!(ctx.expr_ty(args[0]), InferTy::Resolved(a));
        assert!(ctx.nested_calls.is_empty());
        assert!(ctx.in_progress.method_type_args.is_empty());
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}

#[test]
fn nested_completion_does_not_consume_unmapped_or_unrelated_calls() {
    kotlin(
        "class A; fun test() { other(); outer(first(), second()) }",
        |ctx| {
            let (_, args) = call(ctx, "outer");
            let (other, _) = call(ctx, "other");
            let a = class(ctx, "A");
            let error = Type::new_error(ctx.db);
            for &expr in args.iter().chain(std::iter::once(&other)) {
                seed(ctx, expr, error);
                let nested = pending(ctx, expr);
                ctx.nested_calls.insert(expr, nested);
            }
            assert!(finalize_nested_kotlin_args_against_params::<InferenceWalk>(
                ctx,
                &[a],
                false,
                &args,
            ));
            assert_finished(ctx, args[0], a);
            for expr in [args[1], other] {
                assert!(ctx.nested_calls.contains_key(&expr));
                assert_eq!(ctx.expr_ty(expr), InferTy::Resolved(error));
                assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            }
            assert_eq!(ctx.nested_calls.len(), 2);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn nested_completion_completes_both_conditional_leaves_and_republishes_join() {
    kotlin(
        "class A; fun test(p: Boolean) = outer(if (p) first() else second())",
        |ctx| {
            let (_, args) = call(ctx, "outer");
            let (first, _) = call(ctx, "first");
            let (second, _) = call(ctx, "second");
            let branch = args[0];
            assert!(matches!(ctx.bwsm.body.exprs[branch], Expr::If { .. }));
            let a = class(ctx, "A");
            let error = Type::new_error(ctx.db);
            for leaf in [first, second] {
                seed(ctx, leaf, error);
                let nested = pending(ctx, leaf);
                ctx.nested_calls.insert(leaf, nested);
            }
            seed(ctx, branch, error);
            assert!(finalize_nested_kotlin_args_against_params::<InferenceWalk>(
                ctx,
                &[a],
                false,
                &args,
            ));
            assert_finished(ctx, first, a);
            assert_finished(ctx, second, a);
            assert_eq!(ctx.expr_ty(branch), InferTy::Resolved(a));
            assert!(!ctx.in_progress.method_type_args.contains_key(&branch));
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert!(ctx.nested_calls.is_empty());
        },
    );
}

#[test]
fn nested_completion_refreshes_solved_branch_even_when_another_leaf_is_contradictory() {
    kotlin(
        "class A; class B; fun test(p: Boolean) = outer(if (p) first() else second())",
        |ctx| {
            let (_, args) = call(ctx, "outer");
            let (first, _) = call(ctx, "first");
            let (second, _) = call(ctx, "second");
            let branch = args[0];
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let error = Type::new_error(ctx.db);
            seed(ctx, first, error);
            seed(ctx, second, error);
            seed(ctx, branch, b);
            let one = pending(ctx, first);
            let mut reject = pending(ctx, second);
            reject.exact.push((0, b));
            ctx.nested_calls.insert(first, one);
            ctx.nested_calls.insert(second, reject);
            let refreshed = finalize_nested_kotlin_args_against_params::<InferenceWalk>(
                ctx,
                &[a],
                false,
                &args,
            );
            assert!(refreshed);
            assert_finished(ctx, first, a);
            assert!(ctx.nested_calls.contains_key(&second));
            assert_eq!(ctx.expr_ty(second), InferTy::Resolved(error));
            assert!(!ctx.in_progress.method_type_args.contains_key(&second));
            assert_eq!(ctx.expr_ty(branch), InferTy::Resolved(a));
            assert!(!ctx.in_progress.method_type_args.contains_key(&branch));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn nested_completion_all_contradictory_branch_leaves_keep_old_type_and_problem() {
    kotlin(
        "class A; class B; fun test(p: Boolean) = outer(if (p) first() else second())",
        |ctx| {
            let (_, args) = call(ctx, "outer");
            let (first, _) = call(ctx, "first");
            let (second, _) = call(ctx, "second");
            let branch = args[0];
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let error = Type::new_error(ctx.db);
            seed(ctx, branch, b);
            for leaf in [first, second] {
                seed(ctx, leaf, error);
                let mut nested = pending(ctx, leaf);
                nested.exact.push((0, b));
                ctx.nested_calls.insert(leaf, nested);
            }
            assert!(
                !finalize_nested_kotlin_args_against_params::<InferenceWalk>(
                    ctx,
                    &[a],
                    false,
                    &args,
                )
            );
            for leaf in [first, second] {
                assert!(ctx.nested_calls.contains_key(&leaf));
                assert_eq!(ctx.expr_ty(leaf), InferTy::Resolved(error));
                assert!(!ctx.in_progress.method_type_args.contains_key(&leaf));
            }
            assert_eq!(ctx.expr_ty(branch), InferTy::Resolved(b));
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert!(finalize_nested_kotlin_args_against_params::<InferenceWalk>(
                ctx,
                &[b],
                false,
                &args,
            ));
            assert_finished(ctx, first, b);
            assert_finished(ctx, second, b);
            assert!(ctx.nested_calls.is_empty());
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn nested_completion_elvis_left_target_is_nullable_but_fallback_target_is_not() {
    kotlin("class A; fun test() = outer(first() ?: second())", |ctx| {
        let (_, args) = call(ctx, "outer");
        let (first, _) = call(ctx, "first");
        let (second, _) = call(ctx, "second");
        let branch = args[0];
        let a = class(ctx, "A");
        let nullable = a.or_null(ctx.db);
        let error = Type::new_error(ctx.db);
        for expr in [first, second, branch] {
            seed(ctx, expr, error);
        }
        let mut one = pending(ctx, first);
        one.exact.push((0, nullable));
        let two = pending(ctx, second);
        ctx.nested_calls.insert(first, one);
        ctx.nested_calls.insert(second, two);
        assert!(finalize_nested_kotlin_args_against_params::<InferenceWalk>(
            ctx,
            &[a],
            false,
            &args,
        ));
        assert_finished(ctx, first, nullable);
        assert_finished(ctx, second, a);
        assert_eq!(ctx.expr_ty(branch), InferTy::Resolved(a));
        assert!(!ctx.in_progress.method_type_args.contains_key(&branch));
        assert!(ctx.nested_calls.is_empty());
    });
}

#[test]
fn nested_completion_malformed_vararg_formal_does_not_invent_an_element_type() {
    kotlin(
        "class A; class B; fun test() = outer(first(), second())",
        |ctx| {
            let (_, args) = call(ctx, "outer");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let error = Type::new_error(ctx.db);
            for &arg in &args {
                seed(ctx, arg, error);
                let nested = pending(ctx, arg);
                ctx.nested_calls.insert(arg, nested);
            }
            assert!(finalize_nested_kotlin_args_against_params::<InferenceWalk>(
                ctx,
                &[a, b],
                true,
                &args,
            ));
            assert_finished(ctx, args[0], a);
            assert!(ctx.nested_calls.contains_key(&args[1]));
            assert_eq!(ctx.expr_ty(args[1]), InferTy::Resolved(error));
            assert!(!ctx.in_progress.method_type_args.contains_key(&args[1]));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}
