// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn overload_disagreement_withholds_argument_target_until_a_candidate_is_known() {
    kotlin(
        "class A; class B; fun pick(a: A): A = a; fun pick(b: B): B = b; fun test(a: A) = \
        pick(a)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            assert_eq!(
                invocation_and_lambda_attribution::positions_candidates_disagree_on::<InferenceWalk>(
                    ctx,
                    expr,
                    None,
                    "pick",
                    &args,
                    &[None]
                ),
                vec![true]
            );
            let mut steps = Vec::new();
            kotlin_call_postponed::post_call_receiver::<InferenceWalk>(ctx, &mut steps, expr);
            assert!(matches!(
                steps.pop(),
                Some(Step::PushExpected(Expected::Unknown))
            ));
            assert!(matches!(steps.pop(), Some(Step::Eval(id)) if id == args[0]));
            assert!(matches!(steps.pop(), Some(Step::PopExpected)));
            assert!(
                matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr: id, resumed: false })) if id == expr)
            );
            assert!(steps.is_empty());
            for actual in [a, b] {
                seed(ctx, args[0], actual);
                assert_eq!(
                    invocation_and_lambda_attribution::positions_candidates_disagree_on::<
                        InferenceWalk,
                    >(ctx, expr, None, "pick", &args, &[Some(actual)]),
                    vec![false],
                    "actual={actual:?}"
                );
                let chosen = invocation_and_lambda_attribution::chosen_expected_types::<
                    InferenceWalk,
                >(ctx, expr, None, "pick", &args, &[Some(actual)])
                .expect("unique applicable overload");
                assert_eq!(
                    chosen[0].ty(),
                    Some(&InferTy::Resolved(actual)),
                    "actual={actual:?}"
                );
            }
        },
    );
}

#[test]
fn kotlin_callback_scheduler_prioritizes_ready_callable_reference_inputs() {
    kotlin(
        "class A; fun test(f: Any) = f.invoke({ it }, ::make)",
        |ctx| {
            let (expr, args) = call(ctx, "invoke");
            let Expr::Call {
                receiver: Some(receiver),
                ..
            } = ctx.bwsm.body.exprs[expr]
            else {
                panic!("function receiver")
            };
            let a = class(ctx, "A");
            let error = Type::new_error(ctx.db);
            let unknown = function(ctx, None, &[error], a, Nullability::NotNull);
            let ready = function(ctx, None, &[a], a, Nullability::NotNull);
            let f = binding(ctx, "f");
            for (reference, selected) in [(ready, 1), (unknown, 0)] {
                ctx.callee_facts.clear();
                ctx.open_calls.clear();
                let value = function(ctx, None, &[unknown, reference], a, Nullability::NotNull);
                ctx.binding_types.insert(f, InferTy::Resolved(value));
                seed(ctx, receiver, value);
                let mut steps = Vec::new();
                kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                    ctx, &mut steps, expr, false,
                );
                let target = if selected == 0 { unknown } else { reference };
                assert!(
                    matches!(steps.pop(), Some(Step::PushExpected(expected)) if expected.ty() == Some(&InferTy::Resolved(target))),
                    "reference={reference:?}, selected={selected}"
                );
                assert!(
                    matches!(steps.pop(), Some(Step::Eval(id)) if id == args[selected]),
                    "reference={reference:?}, selected={selected}"
                );
                assert!(
                    matches!(steps.pop(), Some(Step::PopExpected)),
                    "reference={reference:?}, selected={selected}"
                );
                assert!(
                    matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr: id, resumed: false })) if id == expr),
                    "reference={reference:?}, selected={selected}"
                );
                assert!(
                    steps.is_empty(),
                    "reference={reference:?}, selected={selected}"
                );
            }
        },
    );
}

#[test]
fn callback_scheduling_ignores_non_call_expressions() {
    kotlin("class A; fun test(a: A) = a", |ctx| {
        let expr = ctx.bwsm.body.body_expr.expect("body");
        let mut steps = Vec::new();
        kotlin_call_postponed::post_call_receiver::<InferenceWalk>(ctx, &mut steps, expr);
        kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(ctx, &mut steps, expr, false);
        assert!(steps.is_empty());
        assert!(ctx.open_calls.is_empty());
        assert!(ctx.callee_facts.is_empty());
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}

#[test]
fn generic_callback_targets_respect_explicit_and_inferred_witnesses() {
    kotlin(
        "class A; class B; fun <T, R> apply(t: T, f: (T) -> R): R = f(t); fun test(a: A) = \
        apply<A, _>(a) { B() }",
        |ctx| {
            let (expr, args) = call(ctx, "apply");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let candidate = declared_candidate(ctx, expr, "apply", &args, &[Some(a), None]);
            let own = candidate.type_params.as_ref().expect("generic method");
            let Expr::Call { type_args, .. } = &ctx.bwsm.body.exprs[expr] else {
                panic!("call")
            };
            let witnesses = type_args.to_vec();
            seed(ctx, args[0], a);
            let targets = invocation_and_lambda_attribution::resolve_call_targets::<InferenceWalk>(
                ctx,
                expr,
                None,
                "apply",
                &args,
                &[Some(a), None],
            )
            .expect("partial targets");
            assert_eq!(targets.types[0].ty(), Some(&InferTy::Resolved(a)));
            assert!(
                matches!(targets.types[1].ty(), Some(InferTy::Resolved(ty)) if matches!(ty.kind(ctx.db), TypeKind::Function { params, ret, .. } if params.as_ref() == [a] && matches!(ret.kind(ctx.db), TypeKind::InferVar { id, .. } if *id == ctx.pcla.variable(expr, 1))))
            );
            let actual = function(ctx, None, &[a], b, Nullability::NotNull);
            seed(ctx, args[1], actual);
            let result = call_result_completion::resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[InferTy::Resolved(a), InferTy::Resolved(actual)],
                &args,
                &witnesses,
                Applicability::Applies,
            );
            assert_eq!(result, Some(InferTy::Resolved(b)));
            assert_eq!(
                ctx.in_progress.method_type_args.get(&expr),
                Some(&(own.owner, vec![a, b]))
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn extension_overloads_share_callback_input_without_imposing_result() {
    kotlin(
        "class A; class B; class C; fun A.pick(cb: (A) -> B): B = cb(this); fun A.pick(cb: (A) \
        -> C): C = cb(this); fun test(a: A) = a.pick { B() }",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let Expr::Call {
                receiver: Some(receiver),
                ..
            } = ctx.bwsm.body.exprs[expr]
            else {
                panic!("extension receiver")
            };
            let a = class(ctx, "A");
            seed(ctx, receiver, a);
            let target = invocation_and_lambda_attribution::resolve_call_targets::<InferenceWalk>(
                ctx,
                expr,
                Some(&InferTy::Resolved(a)),
                "pick",
                &args,
                &[None],
            )
            .expect("shared callback inputs");
            assert!(
                matches!(&target.types[0], Expected::CallbackInputs(inputs) if inputs.receiver.is_none() && inputs.params.as_ref() == [a] && !inputs.suspend)
            );
            assert_eq!(
                invocation_and_lambda_attribution::positions_candidates_disagree_on::<InferenceWalk>(
                    ctx,
                    expr,
                    Some(&InferTy::Resolved(a)),
                    "pick",
                    &args,
                    &[None]
                ),
                vec![true]
            );
            let mut steps = Vec::new();
            kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                ctx, &mut steps, expr, false,
            );
            assert!(
                matches!(steps.pop(), Some(Step::PushExpected(Expected::CallbackInputs(inputs))) if inputs.params.as_ref() == [a])
            );
            assert!(matches!(steps.pop(), Some(Step::Eval(id)) if id == args[0]));
            assert!(matches!(steps.pop(), Some(Step::PopExpected)));
            assert!(
                matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr: id, resumed: false })) if id == expr)
            );
            assert!(steps.is_empty());
        },
    );
}

#[test]
fn postponed_callback_fixes_lower_bounded_input_but_only_views_upper_bound() {
    for lower in [true, false] {
        kotlin(
            "class A; fun <T> forward(value: T, f: (T) -> Unit) {}; fun test() = outer { \
            forward(value()) { it } }",
            |ctx| {
                let (outer, _) = call(ctx, "outer");
                let (inner, args) = call(ctx, "forward");
                let a = class(ctx, "A");
                let id = ctx.pcla.variable(outer, 0);
                let variable = Type::new(
                    ctx.db,
                    TypeKind::InferVar {
                        id,
                        flavour: InferVarFlavour::BuilderReceiver,
                    },
                    Nullability::NotNull,
                );
                let bound = if lower {
                    Bound::lower(a, BoundSource::Receiver)
                } else {
                    Bound::upper(a, BoundSource::Receiver)
                };
                assert!(ctx.pcla.record(ctx.db, id, bound, args[0]), "lower={lower}");
                assert_eq!(
                    ctx.pcla.callback_input_type(ctx.db, id),
                    Some((a, lower)),
                    "lower={lower}"
                );
                seed(ctx, args[0], variable);
                let mut steps = Vec::new();
                kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                    ctx, &mut steps, inner, false,
                );
                let Some(Step::PushExpected(expected)) = steps.pop() else {
                    panic!("callback target")
                };
                let actual_input = if lower { a } else { variable };
                assert!(
                    matches!(expected.ty(), Some(InferTy::Resolved(ty)) if matches!(ty.kind(ctx.db), TypeKind::Function { params, .. } if params.as_ref() == [actual_input])),
                    "lower={lower}"
                );
                assert!(
                    matches!(steps.pop(), Some(Step::Eval(expr)) if expr == args[1]),
                    "lower={lower}"
                );
                assert!(
                    matches!(steps.pop(), Some(Step::PopExpected)),
                    "lower={lower}"
                );
                if lower {
                    assert_eq!(
                        ctx.pcla.substitute_fixed(ctx.db, variable),
                        a,
                        "lower={lower}"
                    );
                    assert!(
                        ctx.pcla.bounds(id).any(|bound| bound.kind
                            == vlie_inference_constraints::BoundKind::Equal
                            && bound.ty == a),
                        "lower={lower}"
                    );
                } else {
                    assert_eq!(
                        ctx.pcla.substitute_fixed(ctx.db, variable),
                        variable,
                        "lower={lower}"
                    );
                    assert_eq!(
                        ctx.pcla.receiver_lookup_type(ctx.db, variable),
                        a,
                        "lower={lower}"
                    );
                    assert!(
                        matches!(
                            steps.pop(),
                            Some(Step::Post(PostStep::EndCallbackInputView))
                        ),
                        "lower={lower}"
                    );
                    ctx.pcla.pop_input_view();
                    assert_eq!(
                        ctx.pcla.receiver_lookup_type(ctx.db, variable),
                        variable,
                        "lower={lower}"
                    );
                }
                assert!(
                    matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr, resumed: false })) if expr == inner),
                    "lower={lower}"
                );
                assert!(steps.is_empty(), "lower={lower}");
                assert!(ctx.in_progress.diagnostics.is_empty(), "lower={lower}");
            },
        );
    }
}

#[test]
fn overload_expected_targets_skip_unusable_callback_inputs() {
    kotlin("class A; class B; fun test() = take { it }", |ctx| {
        let (expr, args) = call(ctx, "take");
        let a = class(ctx, "A");
        let b = class(ctx, "B");
        let unknown = Type::new_error(ctx.db);
        let bad = function(ctx, None, &[unknown], b, Nullability::NotNull);
        let good = function(ctx, None, &[a], b, Nullability::NotNull);
        let candidate = |parameter| {
            let value = function(ctx, None, &[parameter], b, Nullability::NotNull);
            function_invoke_candidate(ctx, value, vec![parameter], b)
        };
        assert!(
            invocation_and_lambda_attribution::expected_from_overloads::<InferenceWalk>(
                ctx,
                expr,
                &args,
                &[None],
                &[],
            )
            .is_none()
        );
        let candidates = [candidate(bad), candidate(good)];
        let targets = invocation_and_lambda_attribution::expected_from_overloads::<InferenceWalk>(
            ctx,
            expr,
            &args,
            &[None],
            &candidates,
        )
        .expect("usable callback inputs");
        assert_eq!(targets.types[0].ty(), Some(&InferTy::Resolved(good)));
        assert!(ctx.pcla.is_empty());
        let targets = invocation_and_lambda_attribution::expected_from_overloads::<InferenceWalk>(
            ctx,
            expr,
            &args,
            &[None],
            &candidates[..1],
        )
        .expect("one declaration retains its error target");
        assert_eq!(targets.types[0].ty(), Some(&InferTy::Resolved(bad)));
    });
}

#[test]
fn selection_narrows_disagreeing_callback_targets_to_more_specific_overload() {
    kotlin(
        "open class A; class B : A(); \
         fun pick(x: A, f: (B) -> A): A = x; \
         fun pick(x: B, f: (A) -> A): A = x; fun test(b: B) = pick(b) { it }",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            seed(ctx, args[0], b);
            let CallCandidates::Functions(candidates) =
                invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
                    ctx,
                    expr,
                    None,
                    "pick",
                    &args,
                    &[Some(b), None],
                )
            else {
                panic!("function candidates");
            };
            assert_eq!(candidates.len(), 2);
            assert_ne!(candidates[0].params, candidates[1].params);
            assert_eq!(
                invocation_and_lambda_attribution::positions_candidates_disagree_on::<InferenceWalk>(
                    ctx,
                    expr,
                    None,
                    "pick",
                    &args,
                    &[Some(b), None],
                ),
                vec![false, false],
            );
            let targets = invocation_and_lambda_attribution::resolve_call_targets::<InferenceWalk>(
                ctx,
                expr,
                None,
                "pick",
                &args,
                &[Some(b), None],
            )
            .expect("specific overload");
            assert_eq!(targets.types[0].ty(), Some(&InferTy::Resolved(b)));
            let callback = function(ctx, None, &[a], a, Nullability::NotNull);
            assert_eq!(targets.types[1].ty(), Some(&InferTy::Resolved(callback)));
            let mut steps = Vec::new();
            kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                ctx, &mut steps, expr, false,
            );
            assert!(matches!(steps.pop(), Some(Step::PushExpected(target))
                if target.ty() == Some(&InferTy::Resolved(callback))));
            assert!(matches!(steps.pop(), Some(Step::Eval(id)) if id == args[1]));
        },
    );
}

#[test]
fn overloaded_generic_callbacks_agree_on_enclosing_input_fixation_and_view() {
    kotlin(
        "class A; class B; class C; \
         fun <T> forward(x: T, f: (T) -> B): B = TODO(); \
         fun <T> forward(x: T, f: (T) -> C): C = TODO(); \
         fun test() = outer { forward(value()) { it } }",
        |ctx| {
            let (outer, _) = call(ctx, "outer");
            let (inner, args) = call(ctx, "forward");
            let a = class(ctx, "A");
            let id = ctx.pcla.variable(outer, 0);
            let variable = Type::new(
                ctx.db,
                TypeKind::InferVar {
                    id,
                    flavour: InferVarFlavour::BuilderReceiver,
                },
                Nullability::NotNull,
            );
            seed(ctx, args[0], variable);
            // Both overloads have identical callback inputs but different
            // result targets. Each must agree on the same enclosing variable.
            let CallCandidates::Functions(candidates) =
                invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
                    ctx,
                    inner,
                    None,
                    "forward",
                    &args,
                    &[Some(variable), None],
                )
            else {
                panic!("function overloads");
            };
            assert_eq!(candidates.len(), 2);
            assert!(
                ctx.pcla
                    .record(ctx.db, id, Bound::upper(a, BoundSource::Receiver), args[0])
            );
            let mut steps = Vec::new();
            kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                ctx, &mut steps, inner, false,
            );
            assert_eq!(ctx.pcla.substitute_fixed(ctx.db, variable), variable);
            assert_eq!(ctx.pcla.receiver_lookup_type(ctx.db, variable), a);
            assert!(
                matches!(steps.pop(), Some(Step::PushExpected(Expected::CallbackInputs(inputs)))
                if inputs.params.as_ref() == [variable])
            );
            assert!(matches!(steps.pop(), Some(Step::Eval(expr)) if expr == args[1]));
            assert!(matches!(steps.pop(), Some(Step::PopExpected)));
            assert!(matches!(
                steps.pop(),
                Some(Step::Post(PostStep::EndCallbackInputView))
            ));
            ctx.pcla.pop_input_view();
            assert_eq!(ctx.pcla.receiver_lookup_type(ctx.db, variable), variable);
            ctx.callee_facts.clear();
            ctx.open_calls.clear();
            assert!(
                ctx.pcla
                    .record(ctx.db, id, Bound::lower(a, BoundSource::Receiver), args[0])
            );
            steps.clear();
            kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                ctx, &mut steps, inner, false,
            );
            assert_eq!(ctx.pcla.substitute_fixed(ctx.db, variable), a);
            assert!(
                matches!(steps.pop(), Some(Step::PushExpected(Expected::CallbackInputs(inputs)))
                if inputs.params.as_ref() == [a])
            );
            assert!(matches!(steps.pop(), Some(Step::Eval(expr)) if expr == args[1]));
            assert!(matches!(steps.pop(), Some(Step::PopExpected)));
            assert!(
                matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall {
                expr, resumed: false,
            })) if expr == inner)
            );
            assert!(steps.is_empty());
        },
    );
}
