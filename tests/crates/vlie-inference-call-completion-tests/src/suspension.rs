// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write as _;

use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_call_completion::kotlin_call_postponed::complete_kotlin_call;
use vlie_inference_call_snapshots::call_snapshot::try_call_attribution;
use vlie_inference_context::{InferenceContext, PostStep, Step, state::NestedCall};
use vlie_inference_flow_facts::{NarrowTarget, Narrowing};
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Type};

use crate::setup::{binding, call, class, kotlin, owner, seed};

fn rejecting_attribution<'db>(ctx: &mut InferenceContext<'db>, expr: ExprId<'db>) {
    assert!(
        ctx.in_progress.expr_tys.get(expr).is_none(),
        "stale result must be cleared before the trial"
    );
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[expr] else {
        panic!("expected call")
    };
    let arg = args[0];
    let error = Type::new_error(ctx.db);
    seed(ctx, expr, error);
    seed(ctx, arg, error);
    ctx.in_progress.call_resolutions.insert(expr, None);
    ctx.nested_calls.remove(&arg);
    let owner = owner(ctx);
    ctx.in_progress
        .method_type_args
        .insert(arg, (owner, vec![error]));
    let resolved = ResolvedName::TopLevelFn {
        file: ctx.func.file(ctx.db),
        item_index: 0,
    };
    ctx.in_progress.path_resolutions.insert(expr, resolved);
    ctx.in_progress.reported_calls.insert(expr);
    ctx.in_progress.diagnostics.push(Diagnostic::new(
        DiagnosticKind::KTypeMismatch,
        ctx.expr_range(expr),
    ));
    let x = NarrowTarget::qualified(NarrowTarget::Local(binding(ctx, "x")), ["prop".into()]);
    let y = NarrowTarget::Local(binding(ctx, "y"));
    ctx.refinements.clear_target(&x);
    ctx.refinements.narrow_target(&y, Narrowing::NotNull);
    ctx.record_implicit_return(ctx.func);
}

fn accepting_attribution<'db>(ctx: &mut InferenceContext<'db>, expr: ExprId<'db>) {
    rejecting_attribution(ctx, expr);
    let owner = owner(ctx);
    let ret = Type::new_unit(ctx.db);
    seed(ctx, expr, ret);
    ctx.nested_calls.insert(
        expr,
        NestedCall {
            call: expr,
            owner,
            declared_bounds: Vec::new(),
            pairs: Vec::new(),
            joined: Vec::new(),
            ret,
            throws: Vec::new(),
            exact: Vec::new(),
            recorded: Vec::new(),
            pending: Vec::new(),
        },
    );
}

#[test]
fn rejected_suspension_rolls_back_trial_writes_and_implicit_return_dependencies() {
    kotlin(
        "class A; fun <T> target(x: A, cb: (T) -> T): T = missing(); fun test(x: A, y: Any?) = \
            outer(target(x) { it })",
        |ctx| {
            let (expr, args) = call(ctx, "target");
            let arg = args[0];
            let unit = Type::new_unit(ctx.db);
            seed(ctx, expr, unit);
            let a = class(ctx, "A");
            seed(ctx, arg, a);
            let x =
                NarrowTarget::qualified(NarrowTarget::Local(binding(ctx, "x")), ["prop".into()]);
            let y = NarrowTarget::Local(binding(ctx, "y"));
            ctx.refinements.narrow_target(&x, Narrowing::NotNull);
            let reads_before = ctx.implicit_returns_read_snapshot();
            let mut steps = Vec::new();
            InferenceWalk::with_post_call_args(rejecting_attribution, || {
                complete_kotlin_call::<InferenceWalk>(ctx, &mut steps, expr, false);
            });
            assert!(ctx.speculative_rollback_entries > 0);
            assert!(matches!(steps.pop(), Some(Step::PushExpected(_))));
            assert!(matches!(steps.pop(), Some(Step::Eval(id)) if id == args[1]));
            assert!(matches!(steps.pop(), Some(Step::PopExpected)));
            assert!(
                matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr: id, resumed: false })) if id == expr)
            );
            assert!(steps.is_empty());
            assert_eq!(ctx.expr_ty(expr), InferTy::Resolved(unit));
            assert_eq!(ctx.expr_ty(arg), InferTy::Resolved(a));
            assert!(ctx.in_progress.call_resolutions.get(expr).is_none());
            assert!(!ctx.in_progress.reported_calls.contains(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert!(ctx.refinements.has_narrowing(&x));
            assert!(!ctx.refinements.has_narrowing(&y));
            assert_eq!(ctx.implicit_returns_read_snapshot(), reads_before);
            assert!(!ctx.kotlin_suspended.contains_key(&expr));
            assert!(!ctx.nested_calls.contains_key(&expr));
        },
    );
}

#[test]
fn accepted_suspension_keeps_joint_state_but_discards_trial_diagnostics() {
    kotlin(
        "class A; fun <T> target(x: A, cb: (T) -> T): T = missing(); fun test(x: A, y: Any?) = \
            outer(target(x) { it })",
        |ctx| {
            let (expr, args) = call(ctx, "target");
            let unit = Type::new_unit(ctx.db);
            let error = Type::new_error(ctx.db);
            let a = class(ctx, "A");
            seed(ctx, args[0], a);
            let x =
                NarrowTarget::qualified(NarrowTarget::Local(binding(ctx, "x")), ["prop".into()]);
            let y = NarrowTarget::Local(binding(ctx, "y"));
            ctx.refinements.narrow_target(&x, Narrowing::NotNull);
            let mut steps = Vec::new();
            InferenceWalk::with_post_call_args(accepting_attribution, || {
                complete_kotlin_call::<InferenceWalk>(ctx, &mut steps, expr, false);
            });
            assert!(steps.is_empty());
            assert_eq!(ctx.expr_ty(expr), InferTy::Resolved(unit));
            assert_eq!(ctx.expr_ty(args[0]), InferTy::Resolved(error));
            assert_eq!(ctx.in_progress.call_resolutions.get(expr), Some(&None));
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert!(
                !ctx.in_progress.reported_calls.contains(&expr),
                "speculative diagnostic must not suppress production report"
            );
            assert!(!ctx.refinements.has_narrowing(&x));
            assert!(ctx.refinements.has_narrowing(&y));
            assert!(ctx.implicit_returns_read_snapshot().contains(&ctx.func));
            assert!(ctx.nested_calls.contains_key(&expr));
            assert!(ctx.kotlin_suspended.contains_key(&expr));
            ctx.in_progress.reported_calls.insert(expr);
            seed(ctx, args[0], a);
            InferenceWalk::with_post_call_args(accepting_attribution, || {
                complete_kotlin_call::<InferenceWalk>(ctx, &mut steps, expr, false);
            });
            assert!(steps.is_empty());
            assert!(
                ctx.in_progress.reported_calls.contains(&expr),
                "an existing report survives suspension"
            );
        },
    );
}

fn rollback_entries(preceding: usize) -> usize {
    let mut source = String::from("fun test(x: Any?, y: Any?) {\n");
    for i in 0..preceding {
        writeln!(source, "val value{i} = previous(x)").expect("write to string");
    }
    source.push_str("target(x)\n}");
    let mut entries = 0;
    kotlin(&source, |ctx| {
        let (expr, args) = call(ctx, "target");
        let unit = Type::new_unit(ctx.db);
        let resolved = ResolvedName::TopLevelFn {
            file: ctx.func.file(ctx.db),
            item_index: 0,
        };
        let ids: Vec<_> = ctx.bwsm.body.exprs.iter().map(|(id, _)| id).collect();
        for id in ids {
            if id == expr || id == args[0] {
                continue;
            }
            seed(ctx, id, unit);
            ctx.in_progress.call_resolutions.insert(id, None);
            ctx.in_progress
                .call_candidates
                .insert(id, vec![resolved.clone()]);
            ctx.in_progress
                .path_resolutions
                .insert(id, resolved.clone());
            ctx.smart_casts.insert(id);
            ctx.targeted_calls.insert(id);
            ctx.open_calls.insert(id);
        }
        seed(ctx, args[0], unit);
        assert!(!try_call_attribution(ctx, expr, |ctx| {
            rejecting_attribution(ctx, expr);
            ctx.nested_calls.contains_key(&expr)
        }));
        assert!(ctx.in_progress.expr_tys.get(expr).is_none());
        assert_eq!(ctx.expr_ty(args[0]), InferTy::Resolved(unit));
        assert!(ctx.in_progress.expr_tys.iter().count() >= preceding);
        entries = ctx.speculative_rollback_entries;
    });
    entries
}

#[test]
fn suspension_rollback_work_depends_on_call_subtree_instead_of_surrounding_body() {
    let small = rollback_entries(2);
    let large = rollback_entries(50);
    assert!(small > 0);
    assert!(large < 64, "rollback entries: {large}");
    assert_eq!(small, large);
}

#[test]
fn kotlin_call_with_all_arguments_complete_dispatches_immediately() {
    kotlin("fun test(x: Any?, y: Any?) { target(x) }", |ctx| {
        let (expr, args) = call(ctx, "target");
        let unit = Type::new_unit(ctx.db);
        seed(ctx, args[0], unit);
        let mut steps = Vec::new();
        InferenceWalk::with_post_call_args(rejecting_attribution, || {
            complete_kotlin_call::<InferenceWalk>(ctx, &mut steps, expr, false);
        });
        assert!(steps.is_empty());
        assert_eq!(
            ctx.expr_ty(expr),
            InferTy::Resolved(Type::new_error(ctx.db))
        );
        assert!(ctx.in_progress.reported_calls.contains(&expr));
    });
}

fn contract_attribution<'db>(ctx: &mut InferenceContext<'db>, expr: ExprId<'db>) {
    let unit = Type::new_unit(ctx.db);
    seed(ctx, expr, unit);
    ctx.in_progress.call_resolutions.insert(expr, None);
    let resolved = ResolvedName::TopLevelFn {
        file: ctx.func.file(ctx.db),
        item_index: 0,
    };
    ctx.in_progress.path_resolutions.insert(expr, resolved);
    let y = NarrowTarget::Local(binding(ctx, "y"));
    ctx.refinements.narrow_target(&y, Narrowing::NotNull);
}

#[test]
fn rejected_nested_and_contract_trials_restore_each_calls_state() {
    kotlin(
        "fun test(x: Any?, y: Any?) { target(inner()); check(y) }",
        |ctx| {
            let (target, args) = call(ctx, "target");
            let (check, _) = call(ctx, "check");
            let nested = args[0];
            let unit = Type::new_unit(ctx.db);
            let owner = owner(ctx);
            ctx.nested_calls.insert(
                nested,
                NestedCall {
                    call: nested,
                    owner,
                    declared_bounds: Vec::new(),
                    pairs: Vec::new(),
                    joined: Vec::new(),
                    ret: unit,
                    throws: Vec::new(),
                    exact: Vec::new(),
                    recorded: Vec::new(),
                    pending: Vec::new(),
                },
            );
            seed(ctx, nested, unit);
            let property =
                NarrowTarget::qualified(NarrowTarget::Local(binding(ctx, "x")), ["prop".into()]);
            let y = NarrowTarget::Local(binding(ctx, "y"));
            ctx.refinements.narrow_target(&property, Narrowing::NotNull);
            let reads_before = ctx.implicit_returns_read_snapshot();
            assert!(!try_call_attribution(ctx, target, |ctx| {
                rejecting_attribution(ctx, target);
                ctx.nested_calls.contains_key(&target)
            }));
            assert!(ctx.in_progress.expr_tys.get(target).is_none());
            assert_eq!(ctx.expr_ty(nested), InferTy::Resolved(unit));
            assert!(ctx.in_progress.call_resolutions.get(target).is_none());
            assert!(ctx.in_progress.path_resolutions.get(target).is_none());
            assert!(!ctx.in_progress.method_type_args.contains_key(&nested));
            assert_eq!(ctx.nested_calls.len(), 1);
            assert!(ctx.nested_calls.contains_key(&nested));
            assert!(ctx.refinements.has_narrowing(&property));
            assert!(!ctx.refinements.has_narrowing(&y));
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert_eq!(ctx.implicit_returns_read_snapshot(), reads_before);
            assert!(!try_call_attribution(ctx, check, |ctx| {
                contract_attribution(ctx, check);
                ctx.nested_calls.contains_key(&check)
            }));
            assert!(ctx.in_progress.expr_tys.get(check).is_none());
            assert!(ctx.in_progress.call_resolutions.get(check).is_none());
            assert!(ctx.in_progress.path_resolutions.get(check).is_none());
            assert!(ctx.refinements.has_narrowing(&property));
            assert!(!ctx.refinements.has_narrowing(&y));

            // The scripted attribution writes every tested fact absent rollback.
            rejecting_attribution(ctx, target);
            assert!(ctx.in_progress.expr_tys.get(target).is_some());
            assert!(!ctx.nested_calls.contains_key(&nested));
            assert!(ctx.in_progress.method_type_args.contains_key(&nested));
            assert!(!ctx.refinements.has_narrowing(&property));
            assert!(!ctx.in_progress.diagnostics.is_empty());
            assert!(ctx.implicit_returns_read_snapshot().len() > reads_before.len());
            ctx.refinements.clear_target(&y);
            contract_attribution(ctx, check);
            assert!(ctx.refinements.has_narrowing(&y));
        },
    );
}

#[test]
fn ready_nested_call_resumes_before_later_ready_callback_and_discards_trial_facts() {
    kotlin(
        "class A; fun take(x: A, cb: (A) -> A): A = x; fun test() = take(make { it }) { it }",
        |ctx| {
            let (outer, args) = call(ctx, "take");
            let (nested, _) = call(ctx, "make");
            assert_eq!(args[0], nested);
            let a = class(ctx, "A");
            let flow = ctx.refinements.freeze_point();
            ctx.kotlin_suspended.insert(nested, flow);
            ctx.kotlin_nested_no_information
                .insert(nested, vec![(0, "T".into())]);
            ctx.open_calls.insert(nested);
            ctx.in_progress.call_resolutions.insert(nested, None);
            seed(ctx, nested, a);
            let mut steps = Vec::new();
            complete_kotlin_call::<InferenceWalk>(ctx, &mut steps, outer, false);
            assert!(
                matches!(steps.pop(), Some(Step::PushExpected(vlie_inference_context::context::Expected::Type(InferTy::Resolved(ty)))) if ty == a)
            );
            assert!(
                matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr, resumed: true })) if expr == nested)
            );
            assert!(matches!(steps.pop(), Some(Step::PopExpected)));
            assert!(matches!(steps.pop(), Some(Step::CheckFlowReachability(id)) if id == nested));
            assert!(
                matches!(steps.pop(), Some(Step::Post(PostStep::JoinRefinements(id))) if id == nested)
            );
            assert!(
                matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr, resumed: false })) if expr == outer)
            );
            assert!(steps.is_empty());
            assert!(!ctx.kotlin_suspended.contains_key(&nested));
            assert!(!ctx.kotlin_nested_no_information.contains_key(&nested));
            assert!(!ctx.open_calls.contains(&nested));
            assert!(ctx.in_progress.call_resolutions.get(nested).is_none());
            assert!(ctx.in_progress.expr_tys.get(nested).is_none());
        },
    );
}

#[test]
fn resumed_call_and_proper_target_force_callback_without_another_trial() {
    kotlin(
        "class A; fun <T> target(x: A, cb: (T) -> T): A = x; fun test(x: A) = outer(target(x) { \
            it })",
        |ctx| {
            let (expr, args) = call(ctx, "target");
            let a = class(ctx, "A");
            seed(ctx, args[0], a);
            for (resumed, expected) in [
                (true, vlie_inference_context::context::Expected::Nothing),
                (
                    false,
                    vlie_inference_context::context::Expected::Type(InferTy::Resolved(a)),
                ),
            ] {
                ctx.push_expected(expected);
                let mut steps = Vec::new();
                complete_kotlin_call::<InferenceWalk>(ctx, &mut steps, expr, resumed);
                ctx.pop_expected();
                assert!(matches!(steps.pop(), Some(Step::PushExpected(_))));
                assert!(matches!(steps.pop(), Some(Step::Eval(id)) if id == args[1]));
                assert!(matches!(steps.pop(), Some(Step::PopExpected)));
                assert!(
                    matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr: id, resumed: actual })) if id == expr && actual == resumed)
                );
                assert!(steps.is_empty());
                assert_eq!(ctx.speculative_rollback_entries, 0);
                assert!(!ctx.kotlin_suspended.contains_key(&expr));
            }
        },
    );
}

#[test]
fn forced_nested_call_resumes_with_unknown_target_before_unready_callback() {
    kotlin("fun test() = missing(make { it }, { it })", |ctx| {
        let (outer, args) = call(ctx, "missing");
        let nested = args[0];
        let flow = ctx.refinements.freeze_point();
        ctx.kotlin_suspended.insert(nested, flow);
        ctx.kotlin_nested_no_information
            .insert(nested, vec![(0, "T".into())]);
        ctx.open_calls.insert(nested);
        ctx.in_progress.call_resolutions.insert(nested, None);
        let mut steps = Vec::new();
        complete_kotlin_call::<InferenceWalk>(ctx, &mut steps, outer, true);
        assert!(matches!(
            steps.pop(),
            Some(Step::PushExpected(
                vlie_inference_context::context::Expected::Unknown,
            ))
        ));
        assert!(
            matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall {
            expr, resumed: true,
        })) if expr == nested)
        );
        assert!(matches!(steps.pop(), Some(Step::PopExpected)));
        assert!(matches!(steps.pop(), Some(Step::CheckFlowReachability(id)) if id == nested));
        assert!(
            matches!(steps.pop(), Some(Step::Post(PostStep::JoinRefinements(id)))
            if id == nested)
        );
        assert!(
            matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall {
            expr, resumed: true,
        })) if expr == outer)
        );
        assert!(steps.is_empty());
        assert!(!ctx.kotlin_suspended.contains_key(&nested));
        assert!(!ctx.kotlin_nested_no_information.contains_key(&nested));
        assert!(!ctx.open_calls.contains(&nested));
        assert!(ctx.in_progress.call_resolutions.get(nested).is_none());
    });
}
