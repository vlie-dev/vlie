// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_call_completion::{
    invocation_and_lambda_attribution, java_invocation_completion, kotlin_call_postponed,
    test_utils::{CallSite, Callee, callee},
};
use vlie_inference_context::{
    PostStep, Step,
    context::{Expected, UnstableSmartcast},
};
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{
    InferTy, InferVarFlavour, InferVarId, Nullability, PrimitiveType, Type, TypeKind,
};

use crate::setup::{binding, call, class, function, kotlin, seed, with_body};

fn scheduled_argument<'db>(steps: &mut Vec<Step<'db>>, arg: ExprId<'db>) -> Expected<'db> {
    let Some(Step::PushExpected(expected)) = steps.pop() else {
        panic!("expected argument target")
    };
    assert!(matches!(steps.pop(), Some(Step::Eval(id)) if id == arg));
    assert!(matches!(steps.pop(), Some(Step::PopExpected)));
    expected
}

#[test]
fn function_value_callee_checks_known_types_and_never_has_overload_disagreements() {
    kotlin(
        "class A; class B; fun test(f: (A, (A) -> A) -> A, x: A) = f.invoke(x) { it }",
        |ctx| {
            let (expr, args) = call(ctx, "invoke");
            let Expr::Call {
                receiver: Some(receiver),
                ..
            } = ctx.bwsm.body.exprs[expr]
            else {
                panic!("function receiver")
            };
            let binding = binding(ctx, "f");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let error = Type::new_error(ctx.db);
            let callback = function(ctx, None, &[a], a, Nullability::NotNull);
            let value = function(ctx, None, &[a, callback], a, Nullability::NotNull);
            ctx.binding_types.insert(binding, InferTy::Resolved(value));
            seed(ctx, receiver, value);
            let mut steps = Vec::new();
            kotlin_call_postponed::post_call_receiver::<InferenceWalk>(ctx, &mut steps, expr);
            assert_eq!(
                scheduled_argument(&mut steps, args[0]).ty(),
                Some(&InferTy::Resolved(a))
            );
            assert!(
                matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr: id, resumed: false })) if id == expr)
            );
            assert!(steps.is_empty());
            let known = [Some(a), None];
            let site = CallSite {
                expr_id: expr,
                receiver: Some(receiver),
                name: "invoke",
                args: &args,
                known_args: &known,
                no_known_args: &[None, None],
            };
            let selected = callee::<InferenceWalk>(ctx, &site, Some(InferTy::Resolved(value)));
            assert!(matches!(&selected, Callee::Value(params) if params == &[a, callback]));
            assert_eq!(
                selected.disagreements::<InferenceWalk>(ctx, expr, &args, &known),
                vec![false, false]
            );
            assert!(
                selected
                    .chosen::<InferenceWalk>(ctx, expr, &args, &known)
                    .is_none()
            );
            // The declared type replaces a narrowed type only when the function
            // value takes it. The open-call fact observes that input choice.
            for (narrowed, declared, open) in [(error, a, true), (error, b, false), (a, b, true)] {
                ctx.open_calls.remove(&expr);
                seed(ctx, args[0], narrowed);
                let report = vlie_diagnostics::Diagnostic::new(
                    vlie_diagnostics::DiagnosticKind::KUnsafeCall,
                    ctx.expr_range(args[0]),
                );
                ctx.in_progress
                    .unstable_smartcasts
                    .insert(args[0], UnstableSmartcast { declared, report });
                kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                    ctx, &mut steps, expr, false,
                );
                assert_eq!(
                    scheduled_argument(&mut steps, args[1]).ty(),
                    Some(&InferTy::Resolved(callback))
                );
                assert!(
                    matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr: id, resumed: false })) if id == expr)
                );
                assert!(steps.is_empty());
                assert_eq!(ctx.open_calls.contains(&expr), open);
            }
            assert!(ctx.kotlin_suspended.is_empty());
        },
    );
}

#[test]
fn callee_uses_value_signature_only_when_arity_matches() {
    kotlin(
        "class A; fun test(f: (A) -> A, x: A) { f.invoke(x); f.invoke() }",
        |ctx| {
            let (expr, args) = ctx
                .bwsm
                .body
                .exprs
                .iter()
                .find_map(|(id, expr)| match expr {
                    Expr::Call {
                        method_name, args, ..
                    } if method_name == "invoke" && args.len() == 1 => Some((id, args.to_vec())),
                    _ => None,
                })
                .expect("one argument");
            let Expr::Call {
                receiver: Some(receiver),
                ..
            } = ctx.bwsm.body.exprs[expr]
            else {
                panic!("function receiver")
            };
            let binding = binding(ctx, "f");
            let a = class(ctx, "A");
            let matching = function(ctx, None, &[a], a, Nullability::NotNull);
            let wrong_arity = function(ctx, None, &[a, a], a, Nullability::NotNull);
            let ext = function(ctx, Some(a), &[], a, Nullability::NotNull);
            for (value, target) in [(matching, Some(a)), (wrong_arity, None), (ext, Some(a))] {
                ctx.binding_types.insert(binding, InferTy::Resolved(value));
                seed(ctx, receiver, value);
                let site = CallSite {
                    expr_id: expr,
                    receiver: Some(receiver),
                    name: "invoke",
                    args: &args,
                    known_args: &[None],
                    no_known_args: &[None],
                };
                let selected = callee::<InferenceWalk>(ctx, &site, Some(InferTy::Resolved(value)));
                match target {
                    Some(ty) => {
                        assert!(matches!(selected, Callee::Value(params) if params == [ty]));
                    }
                    None => assert!(
                        matches!(selected, Callee::Function(Some(InferTy::Resolved(ty)), "invoke") if ty == value)
                    ),
                }
                let mut steps = Vec::new();
                kotlin_call_postponed::post_call_receiver::<InferenceWalk>(ctx, &mut steps, expr);
                assert_eq!(
                    scheduled_argument(&mut steps, args[0]).ty().cloned(),
                    target.map(InferTy::Resolved)
                );
                assert!(
                    matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr: id, resumed: false })) if id == expr)
                );
                assert!(steps.is_empty());
            }
            let (empty, empty_receiver) = ctx
                .bwsm
                .body
                .exprs
                .iter()
                .find_map(|(id, expr)| match expr {
                    Expr::Call {
                        method_name,
                        receiver: Some(receiver),
                        args,
                        ..
                    } if method_name == "invoke" && args.is_empty() => Some((id, *receiver)),
                    _ => None,
                })
                .expect("no arguments");
            ctx.binding_types.insert(binding, InferTy::Resolved(ext));
            seed(ctx, empty_receiver, ext);
            let site = CallSite {
                expr_id: empty,
                receiver: Some(empty_receiver),
                name: "invoke",
                args: &[],
                known_args: &[],
                no_known_args: &[],
            };
            assert!(matches!(
                callee::<InferenceWalk>(ctx, &site, Some(InferTy::Resolved(ext))),
                Callee::Function(Some(InferTy::Resolved(ty)), "invoke") if ty == ext
            ));
            let mut steps = Vec::new();
            kotlin_call_postponed::post_call_receiver::<InferenceWalk>(ctx, &mut steps, empty);
            assert!(
                matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr: id, resumed: false })) if id == empty)
            );
            assert!(steps.is_empty());
        },
    );
}

#[test]
fn callback_atoms_resume_only_when_inputs_are_known() {
    kotlin(
        "class A; fun test(f: Any, x: A) { f.invoke(x, { a: A -> a }, { it }) }",
        |ctx| {
            let (expr, args) = call(ctx, "invoke");
            let Expr::Call {
                receiver: Some(receiver),
                ..
            } = ctx.bwsm.body.exprs[expr]
            else {
                panic!("function receiver")
            };
            let binding = binding(ctx, "f");
            let a = class(ctx, "A");
            let err = Type::new_error(ctx.db);
            let known_input = function(ctx, None, &[a], err, Nullability::NotNull);
            let unknown_input = function(ctx, None, &[err], a, Nullability::NotNull);
            let unknown_receiver = function(ctx, Some(err), &[a], a, Nullability::NotNull);
            let variable = Type::new(
                ctx.db,
                TypeKind::InferVar {
                    id: InferVarId::new(1),
                    flavour: InferVarFlavour::BuilderReceiver,
                },
                Nullability::NotNull,
            );
            seed(ctx, args[0], a);
            for (first, second, ready, selected) in [
                (known_input, known_input, Some(1), 1),
                (unknown_input, unknown_input, Some(1), 1),
                (unknown_receiver, known_input, Some(2), 2),
                (unknown_receiver, unknown_input, None, 1),
                (unknown_receiver, variable, None, 2),
            ] {
                let value = function(ctx, None, &[a, first, second], a, Nullability::NotNull);
                ctx.binding_types.insert(binding, InferTy::Resolved(value));
                seed(ctx, receiver, value);
                let targets = Callee::Value(vec![a, first, second]).expected::<InferenceWalk>(
                    ctx,
                    expr,
                    &args,
                    &[Some(a), None, None],
                );
                assert_eq!(targets.ready_atom(ctx, &args, &[]), None);
                assert_eq!(targets.ready_atom(ctx, &args, &targets.types[..1]), None);
                assert_eq!(
                    targets.ready_atom(ctx, &args, &targets.types[..2]),
                    ready.filter(|&index| index < 2)
                );
                assert_eq!(targets.ready_atom(ctx, &args, &targets.types), ready);
                if ready.is_none() {
                    assert_eq!(
                        targets.forced_atom(ctx, &args, &targets.types),
                        Some(selected)
                    );
                }
                let mut steps = Vec::new();
                kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                    ctx, &mut steps, expr, false,
                );
                let target = [a, first, second][selected];
                assert_eq!(
                    scheduled_argument(&mut steps, args[selected]).ty(),
                    Some(&InferTy::Resolved(target))
                );
                assert!(
                    matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr: id, resumed: false })) if id == expr)
                );
                assert!(steps.is_empty());
                assert!(ctx.pcla.is_empty());
            }
            seed(ctx, args[1], known_input);
            let remaining = Callee::Value(vec![a, known_input, unknown_input])
                .expected::<InferenceWalk>(ctx, expr, &args, &[Some(a), Some(known_input), None]);
            assert_eq!(remaining.ready_atom(ctx, &args, &remaining.types), None);
            assert_eq!(
                remaining.ready_atom(ctx, &args, &remaining.types[..2]),
                None
            );
            assert_eq!(
                remaining.ready_atom(
                    ctx,
                    &args,
                    &[Expected::Unknown, Expected::Unknown, Expected::Unknown],
                ),
                None,
            );
            assert_eq!(remaining.forced_atom(ctx, &args, &remaining.types), Some(2));
            let mut steps = Vec::new();
            kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                ctx, &mut steps, expr, true,
            );
            assert_eq!(
                scheduled_argument(&mut steps, args[2]).ty(),
                Some(&InferTy::Resolved(variable))
            );
            assert!(
                matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr: id, resumed: true })) if id == expr)
            );
            assert!(steps.is_empty());
            seed(ctx, args[2], known_input);
            InferenceWalk::with_post_call_args(
                |ctx, expr| {
                    ctx.in_progress
                        .record_expr(expr, InferTy::Resolved(Type::new_unit(ctx.db)));
                },
                || {
                    kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                        ctx, &mut steps, expr, true,
                    );
                },
            );
            assert!(steps.is_empty());
            assert_eq!(ctx.expr_ty(expr), InferTy::Resolved(Type::new_unit(ctx.db)));
        },
    );
}

#[test]
fn receiver_and_outer_instance_schedule_as_standalone_before_call_completion() {
    kotlin("fun test() { f() }", |ctx| {
        let (expr, _) = call(ctx, "f");
        let outer = ctx.bwsm.body.body_expr.expect("body");
        let mut steps = Vec::new();
        kotlin_call_postponed::schedule_call::<InferenceWalk>(
            &mut steps,
            expr,
            Some(expr),
            Some(outer),
        );
        for child in [outer, expr] {
            assert!(matches!(
                steps.pop(),
                Some(Step::PushExpected(Expected::Nothing))
            ));
            assert!(matches!(steps.pop(), Some(Step::Eval(id)) if id == child));
            assert!(matches!(steps.pop(), Some(Step::PopExpected)));
        }
        assert!(matches!(steps.pop(), Some(Step::Post(PostStep::Expr(id))) if id == expr));
        assert!(steps.is_empty());
        kotlin_call_postponed::schedule_call::<InferenceWalk>(&mut steps, expr, None, None);
        assert!(matches!(steps.pop(), Some(Step::Post(PostStep::Expr(id))) if id == expr));
        assert!(steps.is_empty());
    });
}

#[test]
fn non_generic_targets_repeat_vararg_element_and_keep_fixed_formals() {
    kotlin(
        "class A; class B; fun f(a: A, vararg bs: B): A = a; fun test(a: A, b: B) { f(a, b, b) }",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let instantiation = invocation_and_lambda_attribution::resolve_call_targets::<
                InferenceWalk,
            >(ctx, expr, None, "f", &args, &[None, None, None])
            .expect("vararg targets");
            let types: Vec<_> = instantiation
                .types
                .iter()
                .map(|expected| expected.ty().cloned())
                .collect();
            assert_eq!(
                types,
                vec![
                    Some(InferTy::Resolved(a)),
                    Some(InferTy::Resolved(b)),
                    Some(InferTy::Resolved(b))
                ]
            );
            assert!(instantiation.input_fixations().is_empty());
            assert!(instantiation.input_views().is_empty());
            assert!(ctx.pcla.is_empty());
        },
    );
}

#[test]
fn call_target_selection_has_no_unique_candidate_for_an_unresolved_name() {
    kotlin("class A; fun test(x: A) = missing(x)", |ctx| {
        let (expr, args) = call(ctx, "missing");
        let a = class(ctx, "A");
        let mut steps = Vec::new();
        kotlin_call_postponed::post_call_receiver::<InferenceWalk>(ctx, &mut steps, expr);
        assert!(matches!(
            scheduled_argument(&mut steps, args[0]),
            Expected::Unknown
        ));
        assert!(
            matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr: id, resumed: false })) if id == expr)
        );
        assert!(steps.is_empty());
        let site = CallSite {
            expr_id: expr,
            receiver: None,
            name: "missing",
            args: &args,
            known_args: &[Some(a)],
            no_known_args: &[None],
        };
        let selected = callee::<InferenceWalk>(ctx, &site, None);
        assert!(matches!(&selected, Callee::Function(None, "missing")));
        assert!(!selected.takes::<InferenceWalk>(ctx, expr, &args, &[Some(a)]));
        assert!(
            invocation_and_lambda_attribution::chosen_expected_types::<InferenceWalk>(
                ctx,
                expr,
                None,
                "missing",
                &args,
                &[Some(a)]
            )
            .is_none()
        );
        assert_eq!(
            invocation_and_lambda_attribution::positions_candidates_disagree_on::<InferenceWalk>(
                ctx,
                expr,
                None,
                "missing",
                &args,
                &[Some(a)]
            ),
            vec![false]
        );
    });
}

#[test]
fn java_formal_check_records_only_proper_targets_and_replaces_prior_target() {
    with_body("class C { void test() { f(1); } }", Language::Java, |ctx| {
        let (call, args) = call(ctx, "f");
        let arg = args[0];
        let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
        let long = Type::new_primitive(ctx.db, PrimitiveType::Long);
        seed(ctx, arg, int);
        java_invocation_completion::check_against_formal::<InferenceWalk>(
            ctx, call, arg, int, false,
        );
        assert!(!ctx.call_arg_targets.contains_key(&call));
        ctx.record_lowering_facts = true;
        java_invocation_completion::check_against_formal::<InferenceWalk>(
            ctx, call, arg, int, false,
        );
        assert_eq!(ctx.call_arg_targets.get(&call), Some(&vec![(arg, int)]));
        java_invocation_completion::check_against_formal::<InferenceWalk>(
            ctx, call, arg, long, false,
        );
        assert_eq!(ctx.call_arg_targets.get(&call), Some(&vec![(arg, long)]));
        let error = Type::new_error(ctx.db);
        java_invocation_completion::check_against_formal::<InferenceWalk>(
            ctx, call, arg, error, false,
        );
        assert_eq!(ctx.call_arg_targets.get(&call), Some(&vec![(arg, long)]));
    });
}

#[test]
fn java_lambda_attribution_refuses_non_lambda_and_non_functional_target() {
    with_body(
        "interface F { int apply(); } class C { void test() { f(1, () -> 1); } }",
        Language::Java,
        |ctx| {
            let (call_expr, args) = call(ctx, "f");
            assert!(matches!(ctx.bwsm.body.exprs[args[1]], Expr::Lambda { .. }));
            let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
            let sam = class(ctx, "F");
            java_invocation_completion::check_against_formal::<InferenceWalk>(
                ctx, call_expr, args[0], sam, false,
            );
            java_invocation_completion::check_against_formal::<InferenceWalk>(
                ctx, call_expr, args[1], int, false,
            );
            assert!(ctx.lambda_targets.is_empty());
            assert!(ctx.in_progress.expr_tys.get(args[1]).is_none());
            assert!(ctx.attributed_lambdas.is_empty());
        },
    );
}

#[test]
fn targetless_callback_is_ready_and_its_value_informs_the_next_atom() {
    kotlin(
        "class A; fun <T> drop(first: T, second: T) {} ; fun test() { drop({ A() }, { A() }) }",
        |ctx| {
            let (expr, args) = call(ctx, "drop");
            let a = class(ctx, "A");
            let targets = invocation_and_lambda_attribution::resolve_call_targets::<InferenceWalk>(
                ctx,
                expr,
                None,
                "drop",
                &args,
                &[None, None],
            )
            .expect("targetless callback targets");
            assert!(matches!(targets.types.first(), Some(Expected::Nothing)));
            assert_eq!(targets.ready_atom(ctx, &args, &targets.types), Some(0));
            assert_eq!(targets.ready_atom(ctx, &args, &[]), None);
            let mut steps = Vec::new();
            kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                ctx, &mut steps, expr, false,
            );
            assert!(matches!(
                scheduled_argument(&mut steps, args[0]),
                Expected::Nothing
            ));
            assert!(
                matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr: id, resumed: false })) if id == expr)
            );
            assert!(steps.is_empty());
            let standalone = function(ctx, None, &[], a, Nullability::NotNull);
            seed(ctx, args[0], standalone);
            kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                ctx, &mut steps, expr, true,
            );
            let target = scheduled_argument(&mut steps, args[1]);
            assert!(
                matches!(target.ty(), Some(InferTy::Resolved(ty)) if matches!(ty.kind(ctx.db), TypeKind::Function { receiver: None, params, ret, .. } if params.is_empty() && *ret == a))
            );
            assert!(
                matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr: id, resumed: true })) if id == expr)
            );
            assert!(steps.is_empty());
        },
    );
}

#[test]
fn unresolved_callback_targets_force_only_the_first_remaining_atom() {
    kotlin("class A; fun test() = missing({ A() }, { A() })", |ctx| {
        let (expr, args) = call(ctx, "missing");
        let a = class(ctx, "A");
        let mut steps = Vec::new();
        for (index, resumed) in [false, true].into_iter().enumerate() {
            let known: Vec<_> = args
                .iter()
                .map(|&arg| match ctx.in_progress.expr_tys.get(arg) {
                    Some(InferTy::Resolved(ty)) => Some(*ty),
                    _ => None,
                })
                .collect();
            let targets = Callee::Function(None, "missing")
                .expected::<InferenceWalk>(ctx, expr, &args, &known);
            assert!(targets.types.is_empty());
            assert!(targets.input_fixations().is_empty());
            assert!(targets.input_views().is_empty());
            assert_eq!(targets.ready_atom(ctx, &args, &targets.types), None);
            assert_eq!(targets.forced_atom(ctx, &args, &targets.types), Some(index));
            kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                ctx, &mut steps, expr, resumed,
            );
            assert!(matches!(
                scheduled_argument(&mut steps, args[index]),
                Expected::Unknown
            ));
            assert!(
                matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr: id, resumed: actual })) if id == expr && actual == resumed)
            );
            assert!(steps.is_empty());
            let result = function(ctx, None, &[], a, Nullability::NotNull);
            seed(ctx, args[index], result);
        }
        InferenceWalk::with_post_call_args(
            |ctx, expr| {
                let error = ctx.error_ty();
                ctx.in_progress.record_expr(expr, error);
            },
            || {
                kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                    ctx, &mut steps, expr, true,
                );
            },
        );
        assert!(steps.is_empty());
        assert_eq!(ctx.expr_ty(expr), ctx.error_ty());
    });
}

#[test]
fn scoped_invoke_callback_target_precedes_same_named_function_but_top_level_invoke_defers() {
    for (source, scoped) in [
        (
            "class A; class B; class F; fun f(cb: (A) -> A): A = A(); operator fun F.invoke(cb: (B) -> B): B = B(); fun test(f: F) = f { it }",
            false,
        ),
        (
            "class A; class B; class F; fun f(cb: (A) -> A): A = A(); fun test(f: F) { operator fun F.invoke(cb: (B) -> B): B { return B() }\n f { it } }",
            true,
        ),
    ] {
        kotlin(source, |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let f = class(ctx, "F");
            let value_binding = binding(ctx, "f");
            ctx.binding_types
                .insert(value_binding, InferTy::Resolved(f));
            if scoped {
                let local = binding(ctx, "invoke");
                let callback = function(ctx, None, &[b], b, Nullability::NotNull);
                let signature = function(ctx, Some(f), &[callback], b, Nullability::NotNull);
                ctx.binding_types
                    .insert(local, InferTy::Resolved(signature));
            }
            let expected = if scoped { b } else { a };
            let mut steps = Vec::new();
            kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                ctx, &mut steps, expr, false,
            );
            let target = scheduled_argument(&mut steps, args[0]);
            assert!(
                matches!(target.ty(), Some(InferTy::Resolved(ty)) if matches!(ty.kind(ctx.db), TypeKind::Function { receiver: None, params, ret, .. } if params.as_ref() == [expected] && *ret == expected))
            );
            assert!(
                matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr: id, resumed: false })) if id == expr)
            );
            assert!(steps.is_empty());
        });
    }
}
