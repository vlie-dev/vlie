// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The scope tower for unqualified Kotlin calls.

use vlie_inference_call_completion::{
    bare_call_applicability, function_value_dispatch, invocation_and_lambda_attribution,
};
use vlie_inference_context::{context::LambdaReceiver, pcla::bind_receiver, state::CallCandidates};
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, TypeKind};

use crate::setup::{binding, call, class, function, kotlin, seed};

#[test]
fn review_bare_low_priority_member_yields_to_farther_ordinary_function() {
    kotlin(
        "class A; class B; class Near; class Far; class Host { \
         @kotlin.internal.LowPriorityInOverloadResolution fun pick(a: A): Near = Near(); \
         fun test(a: A) = pick(a) }; fun pick(a: A): Far = Far()",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let host = class(ctx, "Host");
            let far = class(ctx, "Far");
            seed(ctx, args[0], a);
            let arg_tys = [InferTy::Resolved(a)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            let selected = bare_call_applicability::callees::<InferenceWalk>(ctx, &request);
            assert!(selected.applicable);
            assert!(selected.extended.is_none());
            assert!(matches!(selected.names.as_slice(), [name]
                if matches!(name.name, ResolvedName::TopLevelFn { .. })));

            let CallCandidates::Functions(candidates) =
                invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
                    ctx,
                    expr,
                    None,
                    "pick",
                    &args,
                    &[Some(a)],
                )
            else {
                panic!("ordinary top-level call candidates");
            };
            assert_eq!(candidates.len(), 1);
            assert_eq!(candidates[0].name, selected.names[0].name);
            assert_eq!(candidates[0].params, vec![a]);
            assert_eq!(candidates[0].result.read(ctx), far);
            let TypeKind::Applied { base, .. } = host.kind(ctx.db) else {
                panic!("Host class")
            };
            assert!(!matches!(selected.names[0].name,
                ResolvedName::Member { owner, .. } if owner == *base));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_bare_low_priority_member_survives_when_ordinary_function_refuses() {
    kotlin(
        "class A; class B; class Near; class Far; class Host { \
         @kotlin.internal.LowPriorityInOverloadResolution fun pick(a: A): Near = Near(); \
         fun test(a: A) = pick(a) }; fun pick(b: B): Far = Far()",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let host = class(ctx, "Host");
            let TypeKind::Applied { base, .. } = host.kind(ctx.db) else {
                panic!("Host class")
            };
            let near = class(ctx, "Near");
            let far = class(ctx, "Far");
            for (actual, result_type, member) in [(a, near, true), (b, far, false)] {
                seed(ctx, args[0], actual);
                let arg_tys = [InferTy::Resolved(actual)];
                let request = ReceiverCall {
                    expr_id: expr,
                    method_name: "pick",
                    args: &args,
                    arg_tys: &arg_tys,
                    type_args: &[],
                    pass: Pass::Declared,
                };
                let selected = bare_call_applicability::callees::<InferenceWalk>(ctx, &request);
                assert!(selected.applicable, "{actual:?}");
                assert!(selected.extended.is_none(), "{actual:?}");
                assert_eq!(selected.names.len(), 1, "{actual:?}");
                assert_eq!(
                    matches!(selected.names[0].name,
                    ResolvedName::Member { owner, .. } if owner == *base),
                    member,
                    "{actual:?}"
                );
                let CallCandidates::Functions(candidates) =
                    invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
                        ctx,
                        expr,
                        None,
                        "pick",
                        &args,
                        &[Some(actual)],
                    )
                else {
                    panic!("function candidate");
                };
                assert_eq!(candidates.len(), 1, "{actual:?}");
                assert_eq!(candidates[0].name, selected.names[0].name, "{actual:?}");
                assert_eq!(candidates[0].result.read(ctx), result_type, "{actual:?}");
            }
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_bare_unrelated_annotation_does_not_deprioritize_member() {
    kotlin(
        "annotation class LowPriorityInOverloadResolution; class A; class Near; class Far; \
         class Host { @LowPriorityInOverloadResolution fun pick(a: A): Near = Near(); \
         fun test(a: A) = pick(a) }; fun pick(a: A): Far = Far()",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let near = class(ctx, "Near");
            let host = class(ctx, "Host");
            seed(ctx, args[0], a);
            let arg_tys = [InferTy::Resolved(a)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            let TypeKind::Applied { base, .. } = host.kind(ctx.db) else {
                panic!("Host class")
            };
            let selected = bare_call_applicability::callees::<InferenceWalk>(ctx, &request);
            assert!(selected.applicable);
            assert!(matches!(selected.names.as_slice(), [name]
                if matches!(name.name, ResolvedName::Member { owner, .. } if owner == *base)));
            let CallCandidates::Functions(candidates) =
                invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
                    ctx,
                    expr,
                    None,
                    "pick",
                    &args,
                    &[Some(a)],
                )
            else {
                panic!("member candidate");
            };
            assert_eq!(candidates.len(), 1);
            assert_eq!(candidates[0].result.read(ctx), near);
            assert_eq!(candidates[0].name, selected.names[0].name);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_bare_nominal_value_uses_top_level_extension_invoke_as_last_applicable_level() {
    kotlin(
        "class A; class B; class F; class Result; \
         operator fun F.invoke(a: A): Result = Result(); \
         fun test(f: F, a: A) { f(a) }",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let f = class(ctx, "F");
            let result = class(ctx, "Result");
            let value = binding(ctx, "f");
            ctx.binding_types.insert(value, InferTy::Resolved(f));
            let name = Reached::declared(ResolvedName::Local(value));
            for (actual, applies) in [(a, true), (b, false)] {
                seed(ctx, args[0], actual);
                let arg_tys = [InferTy::Resolved(actual)];
                let request = ReceiverCall {
                    expr_id: expr,
                    method_name: "f",
                    args: &args,
                    arg_tys: &arg_tys,
                    type_args: &[],
                    pass: Pass::Declared,
                };
                // A top-level extension invoke is deliberately deferred from
                // the ordinary lexical applicability test.
                assert!(
                    !bare_call_applicability::is_applicable::<InferenceWalk>(ctx, &request, &name,),
                    "{actual:?}"
                );
                let selected = bare_call_applicability::callees::<InferenceWalk>(ctx, &request);
                assert_eq!(selected.applicable, applies, "{actual:?}");
                assert_eq!(selected.names.len(), 1, "{actual:?}");
                assert_eq!(selected.names[0].name, name.name, "{actual:?}");
                assert!(selected.extended.is_none());
                assert_eq!(
                    function_value_dispatch::value_call::<InferenceWalk>(ctx, &request, f),
                    applies.then_some(InferTy::Resolved(result)),
                    "{actual:?}",
                );
            }
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_bare_nominal_value_extension_invoke_yields_to_ordinary_function() {
    kotlin(
        "class A; class B; class F; class Result; class Direct; \
         operator fun F.invoke(a: A): Result = Result(); \
         fun f(a: A): Direct = Direct(); fun test(f: F, a: A) = f(a)",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let f = class(ctx, "F");
            let direct = class(ctx, "Direct");
            let local = binding(ctx, "f");
            ctx.binding_types.insert(local, InferTy::Resolved(f));
            seed(ctx, args[0], a);
            let arg_tys = [InferTy::Resolved(a)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            assert!(
                function_value_dispatch::invoked_by_extension::<InferenceWalk>(ctx, &request, f,)
            );
            assert!(!function_value_dispatch::invoked_by_scoped_extension::<
                InferenceWalk,
            >(ctx, &request, f,));
            let selected = bare_call_applicability::callees::<InferenceWalk>(ctx, &request);
            assert!(selected.applicable);
            assert!(matches!(selected.names.as_slice(), [name]
                if matches!(name.name, ResolvedName::TopLevelFn { .. })));
            let CallCandidates::Functions(candidates) =
                invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
                    ctx,
                    expr,
                    None,
                    "f",
                    &args,
                    &[Some(a)],
                )
            else {
                panic!("ordinary function");
            };
            assert_eq!(candidates.len(), 1);
            assert_eq!(candidates[0].result.read(ctx), direct);
            assert_eq!(candidates[0].name, selected.names[0].name);
            assert!(!ctx.invoked_operators.contains_key(&expr));
        },
    );
}

#[test]
fn review_bare_scoped_invoke_stays_with_lexical_value_before_farther_function() {
    kotlin(
        "class A; class F; class Local; class Far; fun f(a: A): Far = Far(); \
         fun test(f: F, a: A) { operator fun F.invoke(a: A): Local { return Local() }\n f(a) }",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let f = class(ctx, "F");
            let local = class(ctx, "Local");
            let value_binding = binding(ctx, "f");
            let extension_binding = binding(ctx, "invoke");
            let signature = function(ctx, Some(f), &[a], local, Nullability::NotNull);
            ctx.binding_types
                .insert(extension_binding, InferTy::Resolved(signature));
            ctx.binding_types
                .insert(value_binding, InferTy::Resolved(f));
            seed(ctx, args[0], a);
            let arg_tys = [InferTy::Resolved(a)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            let name = Reached::declared(ResolvedName::Local(value_binding));
            assert!(bare_call_applicability::is_applicable::<InferenceWalk>(
                ctx, &request, &name
            ));
            let selected = bare_call_applicability::callees::<InferenceWalk>(ctx, &request);
            assert!(selected.applicable);
            assert_eq!(selected.names.len(), 1);
            assert_eq!(selected.names[0].name, name.name);
            assert!(selected.extended.is_none());
            assert_eq!(
                function_value_dispatch::value_call::<InferenceWalk>(ctx, &request, f),
                Some(InferTy::Resolved(local)),
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_bare_local_extension_function_value_precedes_same_block_extension_function() {
    kotlin(
        "class A; class B; class C; class D; \
         fun A.test(value: A.(B) -> C, b: B) { \
             fun A.pick(b: B): D = D(); val pick = value; pick(b) }",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let d = class(ctx, "D");
            let declarations: Vec<_> = ctx
                .bwsm
                .body
                .bindings
                .iter()
                .filter_map(|(id, data)| (data.name == "pick").then_some(id))
                .collect();
            assert_eq!(declarations.len(), 2);
            let declared = declarations
                .iter()
                .copied()
                .find(|&id| ctx.bwsm.scopes.is_local_function(id))
                .expect("local function");
            let value = declarations
                .iter()
                .copied()
                .find(|&id| id != declared)
                .expect("local value");
            let extension_type = function(ctx, Some(a), &[b], d, Nullability::NotNull);
            let value_type = function(ctx, Some(a), &[b], c, Nullability::NotNull);
            ctx.binding_types
                .insert(declared, InferTy::Resolved(extension_type));
            ctx.binding_types
                .insert(value, InferTy::Resolved(value_type));
            seed(ctx, args[0], b);
            let arg_tys = [InferTy::Resolved(b)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            let declared_name = Reached::declared(ResolvedName::Local(declared));
            let value_name = Reached::declared(ResolvedName::Local(value));
            assert!(bare_call_applicability::is_applicable::<InferenceWalk>(
                ctx,
                &request,
                &declared_name,
            ));
            assert!(bare_call_applicability::is_applicable::<InferenceWalk>(
                ctx,
                &request,
                &value_name,
            ));
            let selected = bare_call_applicability::callees::<InferenceWalk>(ctx, &request);
            assert!(selected.applicable);
            assert_eq!(selected.names.len(), 1);
            assert_eq!(selected.names[0].name, ResolvedName::Local(value));
            assert_eq!(
                function_value_dispatch::value_call::<InferenceWalk>(ctx, &request, value_type),
                Some(InferTy::Resolved(c)),
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_bare_local_ordinary_function_precedes_same_block_ordinary_value() {
    kotlin(
        "class A; class B; class C; fun test(value: (A) -> B, a: A) { \
         fun pick(a: A): C = C(); val pick = value; pick(a) }",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let declarations: Vec<_> = ctx
                .bwsm
                .body
                .bindings
                .iter()
                .filter_map(|(id, data)| (data.name == "pick").then_some(id))
                .collect();
            assert_eq!(declarations.len(), 2);
            let declared = declarations
                .iter()
                .copied()
                .find(|&id| ctx.bwsm.scopes.is_local_function(id))
                .expect("local function");
            let value = declarations
                .iter()
                .copied()
                .find(|&id| id != declared)
                .expect("local value");
            let declared_type = function(ctx, None, &[a], c, Nullability::NotNull);
            let value_type = function(ctx, None, &[a], b, Nullability::NotNull);
            ctx.binding_types
                .insert(declared, InferTy::Resolved(declared_type));
            ctx.binding_types
                .insert(value, InferTy::Resolved(value_type));
            seed(ctx, args[0], a);
            let arg_tys = [InferTy::Resolved(a)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            assert!(bare_call_applicability::is_applicable::<InferenceWalk>(
                ctx,
                &request,
                &Reached::declared(ResolvedName::Local(declared)),
            ));
            assert!(bare_call_applicability::is_applicable::<InferenceWalk>(
                ctx,
                &request,
                &Reached::declared(ResolvedName::Local(value)),
            ));
            let selected = bare_call_applicability::callees::<InferenceWalk>(ctx, &request);
            assert!(selected.applicable);
            assert!(selected.extended.is_none());
            assert_eq!(selected.names.len(), 1);
            assert_eq!(selected.names[0].name, ResolvedName::Local(declared));
            let CallCandidates::Functions(candidates) =
                invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
                    ctx,
                    expr,
                    None,
                    "pick",
                    &args,
                    &[Some(a)],
                )
            else {
                panic!("declared local function");
            };
            assert_eq!(candidates.len(), 1);
            assert_eq!(candidates[0].result.read(ctx), c);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_bare_local_extension_function_requires_implicit_receiver() {
    kotlin(
        "class A; class B; class C; fun test(b: B) { \
         fun A.pick(b: B): C { return C() }\n outer { pick(b) } }",
        |ctx| {
            let (outer, outer_args) = call(ctx, "outer");
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let binding = binding(ctx, "pick");
            let signature = function(ctx, Some(a), &[b], c, Nullability::NotNull);
            ctx.binding_types
                .insert(binding, InferTy::Resolved(signature));
            seed(ctx, args[0], b);
            let arg_tys = [InferTy::Resolved(b)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            let reached = Reached::declared(ResolvedName::Local(binding));
            assert!(!bare_call_applicability::is_applicable::<InferenceWalk>(
                ctx, &request, &reached,
            ));
            let before = bare_call_applicability::callees::<InferenceWalk>(ctx, &request);
            assert!(!before.applicable);
            let scope = ctx
                .bwsm
                .scopes
                .lambda_scopes(ctx.bwsm.scopes.scope_of(expr))
                .next()
                .expect("lambda scope");
            assert_ne!(outer, expr);
            bind_receiver(
                ctx,
                scope,
                LambdaReceiver {
                    lambda: outer_args[0],
                    ty: a,
                },
            );
            assert!(bare_call_applicability::is_applicable::<InferenceWalk>(
                ctx, &request, &reached,
            ));
            let after = bare_call_applicability::callees::<InferenceWalk>(ctx, &request);
            assert!(after.applicable);
            assert_eq!(after.names.len(), 1);
            assert_eq!(after.names[0].name, reached.name);
            // The local function owns its receiver slot, rather than a
            // declaration reached through extension receiver lookup.
            assert!(after.extended.is_none());
            let targets = invocation_and_lambda_attribution::resolve_call_targets::<InferenceWalk>(
                ctx,
                expr,
                None,
                "pick",
                &args,
                &[Some(b)],
            )
            .expect("local extension argument target");
            assert_eq!(targets.types[0].ty(), Some(&InferTy::Resolved(b)));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_bare_top_level_extension_prefers_nearest_compatible_implicit_receiver() {
    kotlin(
        "class A; class B; class C; fun A.pick(c: C): A = this; \
         fun B.pick(c: C): B = this; fun test(c: C) = outer { inner { pick(c) } }",
        |ctx| {
            let (_, outer_args) = call(ctx, "outer");
            let (_, inner_args) = call(ctx, "inner");
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let scopes: Vec<_> = ctx
                .bwsm
                .scopes
                .lambda_scopes(ctx.bwsm.scopes.scope_of(expr))
                .collect();
            assert_eq!(scopes.len(), 2);
            bind_receiver(
                ctx,
                scopes[0],
                LambdaReceiver {
                    lambda: inner_args[0],
                    ty: b,
                },
            );
            bind_receiver(
                ctx,
                scopes[1],
                LambdaReceiver {
                    lambda: outer_args[0],
                    ty: a,
                },
            );
            seed(ctx, args[0], c);
            let arg_tys = [InferTy::Resolved(c)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            let selected = bare_call_applicability::callees::<InferenceWalk>(ctx, &request);
            assert!(selected.applicable);
            assert_eq!(selected.names.len(), 1);
            assert_eq!(selected.extended, Some(b));
            let CallCandidates::Functions(candidates) =
                invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
                    ctx,
                    expr,
                    None,
                    "pick",
                    &args,
                    &[Some(c)],
                )
            else {
                panic!("closest implicit extension");
            };
            assert_eq!(candidates.len(), 1);
            assert_eq!(candidates[0].name, selected.names[0].name);
            assert_eq!(candidates[0].result.read(ctx), b);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_bare_unresolved_name_returns_an_empty_inapplicable_level() {
    kotlin("class A; fun test(a: A) = missing(a)", |ctx| {
        let (expr, args) = call(ctx, "missing");
        let a = class(ctx, "A");
        seed(ctx, args[0], a);
        let arg_tys = [InferTy::Resolved(a)];
        let request = ReceiverCall {
            expr_id: expr,
            method_name: "missing",
            args: &args,
            arg_tys: &arg_tys,
            type_args: &[],
            pass: Pass::Final,
        };
        let selected = bare_call_applicability::callees::<InferenceWalk>(ctx, &request);
        assert!(selected.names.is_empty());
        assert!(!selected.applicable);
        assert!(selected.extended.is_none());
        assert!(
            !bare_call_applicability::any_takes_arguments::<InferenceWalk>(ctx, &request, vec![],)
        );
        assert!(ctx.in_progress.call_resolutions.get(expr).is_none());
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}
