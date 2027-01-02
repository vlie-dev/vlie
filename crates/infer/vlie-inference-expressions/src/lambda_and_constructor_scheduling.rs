// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Schedules deferred lambda attribution and completes constructor signatures.

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_item_tree::TypeRef;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::{Expected, InferenceContext, LambdaFrame};

use vlie_inference_context::expression_walk::{PostStep, Step, push_post};
use vlie_inference_context::state::{Candidate, Site};
use vlie_inference_expression_disambiguation::patterns::infer_pat;

use vlie_inference_call_completion::invocation_and_lambda_attribution::expected_from_overloads;
use vlie_inference_call_completion::invocation_and_lambda_attribution::finish_lambda_body;
use vlie_inference_call_completion::invocation_and_lambda_attribution::infer_lambda_body;
use vlie_inference_call_completion::invocation_and_lambda_attribution::resolve_call_targets;
use vlie_inference_callback_attribution::method_reference_attribution::bind_lambda_implicit_scope;
use vlie_inference_candidate_mapping::lambda_candidate_mapping::map_kotlin_candidate;
use vlie_inference_expression_disambiguation::callback_candidate_filtering::bind_lambda_context_params;
use vlie_inference_expression_disambiguation::callback_candidate_filtering::filter_signature_candidates;
use vlie_inference_flow_attribution::smart_cast_invalidation::begin_lambda_body;
use vlie_inference_functional::reference_targets::lambda_block_return_value_type;
use vlie_inference_functional::reference_targets::refine_sam_return_type_arg;
/// The codes a lambda body that misses its target's result is reported under.
use vlie_inference_invocation_checks::functional_argument_checks::value_function_params;
use vlie_inference_invocation_checks::functional_argument_checks::written_receiver;
use vlie_inference_overload_applicability::functional_descriptors::function_type;
use vlie_inference_receiver_lookup::callback_signatures::anonymous_context_params;
use vlie_inference_receiver_lookup::callback_signatures::coerces_to_unit;
use vlie_inference_receiver_lookup::callback_signatures::extract_function_type;
use vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature;
use vlie_inference_receiver_lookup::callback_signatures::is_function_n;
use vlie_inference_receiver_lookup::callback_signatures::kotlin_literal_result;
use vlie_inference_receiver_lookup::callback_signatures::parameter_type;
use vlie_inference_receiver_lookup::callback_signatures::uses_contextual_function_result;
use vlie_inference_type_attribution::functional_targets::kotlin_sam_target;
use vlie_inference_type_attribution::functional_targets::sam_constructor_parameter;
use vlie_inference_type_attribution::functional_targets::standalone_result;

/// Completes expected types for a superclass creation with the class type
/// arguments `written` in its base type reference. Unknown arguments leave
/// the corresponding parameter types open.
pub fn finish_constructor_signature<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    class: TypeId<'db>,
    written: &[Type<'db>],
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
    candidates: &[Candidate<'db>],
) -> Option<vlie_inference_call_completion::kotlin_call_postponed::Targets<'db>> {
    let mut expected =
        expected_from_overloads::<Walk>(ctx, expr_id, args, known_arg_tys, candidates)?;
    let params: Vec<Option<Type<'db>>> = expected
        .types
        .iter()
        .map(|param| match param {
            Expected::Type(InferTy::Resolved(declared)) => Some(*declared),
            _ => None,
        })
        .collect();
    for (expected, declared) in expected.types.iter_mut().zip(&params) {
        let Some(declared) = *declared else {
            continue;
        };
        let ty =
            vlie_inference_context::utils::substitute_type_params(ctx, class, declared, written);
        let known = !ty.has_error(ctx.db)
            || declared.has_error(ctx.db)
            || matches!(ty.kind(ctx.db), TypeKind::Function { .. });
        *expected = match *declared.kind(ctx.db) {
            _ if known => Expected::Type(InferTy::Resolved(ty)),
            TypeKind::TypeParam { owner, index }
                if owner == class
                    && vlie_inference_type_lookup::implicit_parameter_context::is_uninformed(
                        ctx,
                        class,
                        index,
                        params.iter().copied(),
                        args,
                    ) =>
            {
                Expected::Nothing
            }
            _ => Expected::Unknown,
        };
    }
    Some(expected)
}

/// View the target inputs in the callable's written shape. Kotlin function
/// values can use the receiver slot as the first positional parameter.
/// A direct lambda argument is checked against the parameter's written
/// shape, while a branching argument produces a function value. Context
/// parameters precede the receiver slot.
fn adapt_contextual_callback_inputs<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: &mut Option<Type<'db>>,
    expected_params: &mut Vec<Type<'db>>,
    written_receiver: Option<Type<'db>>,
    context_count: usize,
    written_count: usize,
) {
    if vlie_inference_context::utils::is_java(ctx)
        || (!ctx.bwsm.is_function_expression(expr_id)
            && ctx.call_arguments.contains(&expr_id)
            && !ctx.kotlin_branch_results.contains(&expr_id))
    {
        return;
    }
    match (*receiver, written_receiver) {
        (Some(receiver_ty), None)
            if context_count <= expected_params.len()
                && context_count + written_count == expected_params.len() + 1 =>
        {
            expected_params.insert(context_count, receiver_ty);
            *receiver = None;
        }
        (None, Some(_)) if context_count + written_count + 1 == expected_params.len() => {
            *receiver = Some(expected_params.remove(context_count));
        }
        _ => {}
    }
}

/// Infer lambda deferred.
pub fn infer_lambda_deferred<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
) {
    // Phase 2: if the lambda's type was unified with a concrete target since
    // deferral, bind its implicit receiver/`it` and params once and re-analyze
    // the body so sub-expressions get correct types.
    let current = ctx.in_progress.expr_tys.get(expr_id).cloned();
    let resolved = current.map(|ty| ctx.table.shallow_resolve(ty));

    let expr = ctx.bwsm.body.exprs[expr_id].clone();
    let Expr::Lambda {
        params,
        param_types,
        body,
        ..
    } = expr
    else {
        return;
    };

    let is_java = vlie_inference_context::utils::is_java(ctx);
    let written_recv = written_receiver(ctx, expr_id);
    let function_expression = !is_java && ctx.bwsm.is_function_expression(expr_id);
    let context_count = anonymous_context_params(ctx, expr_id).len();
    let fn_target = resolved.and_then(|ty| match ty {
        InferTy::Resolved(t) => match t.kind(ctx.db) {
            TypeKind::Function {
                receiver,
                params: target_params,
                ret,
                suspend,
            } => {
                let mut receiver = *receiver;
                let mut target_params = target_params.to_vec();
                adapt_contextual_callback_inputs(
                    ctx,
                    expr_id,
                    &mut receiver,
                    &mut target_params,
                    written_recv,
                    context_count,
                    params.len(),
                );
                (target_params.len() == context_count + params.len()).then(|| {
                    (
                        receiver,
                        target_params[context_count..].to_vec(),
                        *ret,
                        *suspend,
                        None,
                    )
                })
            }
            // In Kotlin, branch/elvis unification does not perform SAM
            // conversion against an arbitrary interface (only a real
            // `FunctionN` class acts as a function type, with matching arity).
            // For Java, keep SAM conversion so deferred lambdas (including
            // wrong-arity ones, as javac does) still have their body checked
            // against the functional interface's return type.
            _ if is_java => {
                let (sam_params, sam_ret) = extract_sam_signature(t, ctx)?;
                Some((None, sam_params, sam_ret, false, Some(t)))
            }
            _ if is_function_n(ctx, t) => {
                let (mut sam_receiver, mut sam_params, sam_ret, _) =
                    vlie_inference_context::walk_query_hooks::sam_function_shape(t, ctx)?;
                adapt_contextual_callback_inputs(
                    ctx,
                    expr_id,
                    &mut sam_receiver,
                    &mut sam_params,
                    written_recv,
                    context_count,
                    params.len(),
                );
                (sam_params.len() == context_count + params.len()).then_some((
                    sam_receiver,
                    sam_params.into_iter().skip(context_count).collect(),
                    sam_ret,
                    false,
                    Some(t),
                ))
            }
            _ => None,
        },
        _ => None,
    });

    let Some((target_recv, mut fn_params, fn_ret, target_suspend, sam_target)) = fn_target else {
        return;
    };

    let at = ctx.expr_position(expr_id);
    for (idx, pty) in fn_params.iter_mut().enumerate() {
        if let Some(Some(tr)) = param_types.get(idx)
            && !tr.is_var()
        {
            *pty = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, tr, at);
        }
    }

    let literal = !is_java && !function_expression;
    let effective_recv = if literal { target_recv } else { written_recv };
    let suspend = literal && target_suspend;
    bind_lambda_implicit_scope(
        ctx,
        expr_id,
        body,
        effective_recv,
        Some(fn_params.as_slice()),
    );

    // Bind params to their now-known types and re-infer the body.
    for (pat_id, pty) in params.iter().zip(fn_params.iter()) {
        infer_pat::<Walk>(ctx, *pat_id, InferTy::Resolved(*pty));
    }
    ctx.lambda_targets.insert(expr_id, fn_ret);
    ctx.push_expected(Expected::Type(InferTy::Resolved(fn_ret)));
    ctx.push_return_target(Some(InferTy::Resolved(fn_ret)));
    let raw_body_ty = infer_lambda_body::<Walk>(ctx, expr_id, body);
    ctx.pop_return_target();
    ctx.pop_expected();
    let body_ty = lambda_block_return_value_type(ctx, body).unwrap_or(raw_body_ty);
    let body_ty = match body_ty {
        InferTy::Resolved(_) | InferTy::Var(_) => body_ty,
        literal if is_java => standalone_result(ctx, literal),
        literal => InferTy::Resolved(kotlin_literal_result(ctx, literal, Some(fn_ret))),
    };

    // Case C's own return-position postponed recording (see
    // `record_lambda_return_postponed_bindings`'s doc comment) — Cases A/B
    // record this inline, right after their own body evaluation finishes;
    // this is the same recording for a lambda whose body had to be
    // deferred to Phase 2 instead. The call's own return type (recorded
    // during Phase 1, before Phase 2 runs) still reads any solved id as
    // unsolved at this point — the fixup phase re-substitutes it
    // afterward (see `InferenceContext::fixup`).
    if let InferTy::Resolved(actual_ret) = body_ty {
        vlie_inference_call_completion::call_result_completion::record_lambda_return_postponed_bindings::<Walk>(
            ctx, expr_id, fn_ret, actual_ret,
        );
    }

    // Update the lambda's recorded type with the resolved return, receiver,
    // and suspend flag.
    let new_ty = match sam_target {
        Some(target) if !is_function_n(ctx, target) => {
            refine_sam_return_type_arg(ctx, target, fn_ret, &body_ty)
        }
        _ => {
            let ret_ty = match body_ty {
                InferTy::Resolved(t)
                    if !coerces_to_unit(ctx, expr_id, fn_ret)
                        && !uses_contextual_function_result(ctx, expr_id, fn_ret, t) =>
                {
                    t
                }
                _ => fn_ret,
            };
            Type::new(
                ctx.db,
                TypeKind::Function {
                    receiver: effective_recv,
                    params: value_function_params(ctx, expr_id, fn_params),
                    ret: ret_ty,
                    suspend,
                },
                Nullability::NotNull,
            )
        }
    };
    ctx.in_progress
        .expr_tys
        .insert(expr_id, InferTy::Resolved(new_ty));
}

/// A lambda's step once its body is typed: leave the lambda and record its
/// type from the frame [`schedule_lambda`] pushed for it.
pub fn post_lambda<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    body: ExprId<'db>,
) {
    // Lambdas nest, and each one's body completes before its enclosing
    // lambda's, so the top frame is this lambda's: `schedule_lambda` pushed
    // it with the post step that runs here.
    let raw_body_ty = ctx.expr_ty(body);
    let effective_body_ty = finish_lambda_body::<Walk>(ctx, expr_id, raw_body_ty);
    let popped = ctx.lambda_frames.pop();
    debug_assert!(
        popped
            .as_ref()
            .is_some_and(|(lambda, _)| *lambda == expr_id),
        "post_lambda runs for the lambda whose frame is on top"
    );
    let Some((_, frame)) = popped else {
        return;
    };
    ctx.lambda_depth = ctx.lambda_depth.saturating_sub(1);
    let body_ty = lambda_block_return_value_type(ctx, body).unwrap_or(effective_body_ty);
    let ty = match frame {
        LambdaFrame::Explicit {
            params,
            receiver,
            declared_ret,
            postponed_target,
            suspend,
        } => {
            let body_ty = match body_ty {
                InferTy::Resolved(_) | InferTy::Var(_) => body_ty,
                literal if vlie_inference_context::utils::is_java(ctx) => {
                    standalone_result(ctx, literal)
                }
                literal => InferTy::Resolved(kotlin_literal_result(ctx, literal, postponed_target)),
            };
            if let Some(expected_ret) = postponed_target
                && let InferTy::Resolved(actual_ret) = body_ty
            {
                vlie_inference_call_completion::call_result_completion::record_lambda_return_postponed_bindings::<Walk>(
                    ctx,
                    expr_id,
                    expected_ret,
                    actual_ret,
                );
            }
            let coerced = postponed_target.filter(|ret| {
                coerces_to_unit(ctx, expr_id, *ret)
                    || matches!(body_ty, InferTy::Resolved(actual)
                        if uses_contextual_function_result(ctx, expr_id, *ret, actual))
            });
            let ret_ty = declared_ret
                .or(coerced.map(InferTy::Resolved))
                .map(|t| match t {
                    InferTy::Resolved(ty) => ty,
                    _ => Type::new_error(ctx.db),
                })
                .unwrap_or_else(|| match body_ty {
                    InferTy::Resolved(t) => t,
                    _ => Type::new_error(ctx.db),
                });
            Type::new(
                ctx.db,
                TypeKind::Function {
                    receiver,
                    params: value_function_params(ctx, expr_id, params),
                    ret: ret_ty,
                    suspend,
                },
                Nullability::NotNull,
            )
        }
        LambdaFrame::FunctionType {
            receiver,
            params,
            ret,
            suspend,
        } => {
            if let InferTy::Resolved(actual_ret) = body_ty {
                vlie_inference_call_completion::call_result_completion::record_lambda_return_postponed_bindings::<Walk>(
                    ctx, expr_id, ret, actual_ret,
                );
            }
            let ret_ty = match body_ty {
                InferTy::Resolved(t)
                    if !coerces_to_unit(ctx, expr_id, ret)
                        && !uses_contextual_function_result(ctx, expr_id, ret, t) =>
                {
                    t
                }
                _ => ret,
            };
            Type::new(
                ctx.db,
                TypeKind::Function {
                    receiver,
                    params: value_function_params(ctx, expr_id, params),
                    ret: ret_ty,
                    suspend,
                },
                Nullability::NotNull,
            )
        }
        LambdaFrame::Sam { target, ret } => {
            let body_ty = standalone_result(ctx, body_ty);
            if let InferTy::Resolved(actual_ret) = body_ty {
                vlie_inference_call_completion::call_result_completion::record_lambda_return_postponed_bindings::<Walk>(
                    ctx, expr_id, ret, actual_ret,
                );
            }
            // Return the SAM interface type (not a function type), but
            // let the body's own concretely-inferred return type refine
            // whichever interface type argument the SAM method's return
            // position left unconstrained — mirroring the function-type
            // case, which already lets the body win over an unconstrained
            // expected return.
            refine_sam_return_type_arg(ctx, target, ret, &body_ty)
        }
    };
    if ctx.bwsm.is_function_expression(expr_id)
        && let Some((source, _)) = ctx.sam_conversions.get_mut(&expr_id)
    {
        *source = ty;
    }
    ctx.in_progress.record_expr(expr_id, InferTy::Resolved(ty));
}

/// The expected type at each argument of the Kotlin call `expr_id` to
/// `method_name`, pushed into the arguments so a lambda gets its parameter
/// types and a builder lambda its receiver (PCLA, G2): the parameter types
/// of a method the call can invoke, read from its [`Candidate`] whatever
/// declares it, a generic one's own type parameters solved from what the
/// call already says. `None` when no method of the name fits.
pub fn resolve_call_signature<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_ty: Option<&InferTy<'db>>,
    method_name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> Option<Vec<Expected<'db>>> {
    resolve_call_targets::<Walk>(ctx, expr_id, receiver_ty, method_name, args, known_arg_tys)
        .map(|target| target.types)
}

/// Schedule a lambda in the non-recursive walk.
///
/// Cases A (all param types explicit) and B (param types from the expected
/// function/SAM type) evaluate the body inline, so they bind the implicit
/// `it`/receiver scope and parameters, then schedule the body (with the
/// return type as expected and the lambda-nesting depth raised and a
/// [`LambdaFrame`] pushed for its duration), then build the function type in
/// [`post_lambda`]. Case C defers the body to Phase 2
/// ([`infer_lambda_deferred`]), which binds the implicit `it`/receiver scope
/// once the lambda's target is unified and runs as a separate top-level walk.
pub fn schedule_lambda<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    params: &[vlie_hir_queries::PatId<'db>],
    param_types: &[Option<vlie_item_tree::TypeRef>],
    return_type: Option<&vlie_item_tree::TypeRef>,
    body: ExprId<'db>,
) {
    bind_lambda_context_params::<Walk>(ctx, expr_id);
    let context_count = anonymous_context_params(ctx, expr_id).len();
    // `param_types.len() == params.len()` guards against `param_types`
    // having fewer entries than `params` (a lambda with implicit-typed
    // parameters `c -> ...`) — `Iterator::all` is vacuously true on a
    // shorter-than-`params` slice, which would wrongly take the
    // all-types-known Case A below with zero parameters actually bound. A
    // `var` parameter is implicitly typed (JLS 15.27.1), its type the
    // target's like a bare one's.
    let all_explicit = param_types.len() == params.len()
        && param_types
            .iter()
            .all(|pt| pt.as_ref().is_some_and(|t| !t.is_var()));

    // The receiver a Kotlin anonymous or local function writes is its own,
    // whatever its context expects.
    let written_recv = written_receiver(ctx, expr_id);
    // A param-less lambda (`{ add(x) }`) makes `all_explicit` vacuously true,
    // so Case A must still pick up a receiver from the expected type — the
    // exact shape a zero-parameter builder lambda (`buildList { add(x) }`)
    // takes. Bind it into `lambda_receiver_scopes` so `this`, `this@label`,
    // bare property paths and bare calls resolve against it (see that field's
    // doc comment).
    let mut expected_fn = match ctx.expected() {
        Expected::CallbackInputs(inputs) => Some((
            inputs.receiver,
            inputs.params.to_vec(),
            None,
            inputs.suspend,
        )),
        _ => ctx
            .current_expected()
            .and_then(|e| extract_function_type(e, ctx))
            .map(|(receiver, params, ret, suspend)| (receiver, params, Some(ret), suspend)),
    };
    let is_java = vlie_inference_context::utils::is_java(ctx);
    let function_expression = !is_java && ctx.bwsm.is_function_expression(expr_id);
    if let Some((receiver, expected_params, _, _)) = &mut expected_fn {
        adapt_contextual_callback_inputs(
            ctx,
            expr_id,
            receiver,
            expected_params,
            written_recv,
            context_count,
            params.len(),
        );
    }
    let sam_target = ctx.current_expected().and_then(|expected| match expected {
        InferTy::Resolved(target) => Some(*target),
        _ => None,
    });
    let mut sam_fn = sam_target.and_then(|target| function_type(target, ctx));
    if function_expression && let Some(sam) = &mut sam_fn {
        adapt_contextual_callback_inputs(
            ctx,
            expr_id,
            &mut sam.receiver,
            &mut sam.params,
            written_recv,
            context_count,
            params.len(),
        );
    }
    // A lambda is a suspending one where one is expected. An anonymous `fun`
    // never is, so `fun() = 1` mismatches a `suspend () -> Int`, as kotlinc
    // reports.
    let literal = !is_java && !function_expression;
    let literal_sam = sam_fn.as_ref().filter(|_| literal && expected_fn.is_none());
    let expected_recv = if literal {
        expected_fn
            .as_ref()
            .and_then(|(recv, _, _, _)| *recv)
            .or_else(|| literal_sam.and_then(|sam| sam.receiver))
    } else {
        written_recv
    };
    let suspend = literal
        && (expected_fn
            .as_ref()
            .is_some_and(|(_, _, _, suspend)| *suspend)
            || literal_sam.is_some_and(|sam| sam.suspend));
    let taken = expected_fn
        .as_ref()
        .and_then(|(_, params, _, _)| params.get(context_count..))
        .or_else(|| literal_sam.map(|sam| sam.params.as_slice()));

    // The expected return type this lambda argument was pushed with, if any
    // — read once, up front, for every case below to record a return-
    // position postponed binding against once the body finishes (see
    // `record_lambda_return_postponed_bindings`'s own doc comment). A plain
    // no-op whenever that expected return doesn't itself carry a
    // `TypeKind::InferVar` (`BuilderReceiver`) variable anywhere in its
    // structure — recorded regardless of which case ends up handling this
    // lambda.
    let expected_ret_for_postponed = expected_fn
        .as_ref()
        .and_then(|(_, _, ret, _)| *ret)
        .or_else(|| match ctx.current_expected() {
            Some(InferTy::Resolved(t)) => extract_sam_signature(*t, ctx).map(|(_, ret)| ret),
            _ => None,
        });

    // Case A: all param types explicit — bind params and schedule the body.
    // The types are written in the body, so they resolve in its scope (JLS
    // 6.5.5.1): jenkins' `(SearchResult r) -> ..` names a member type of the
    // enclosing class, which the file's imports alone don't see.
    if all_explicit {
        let implicit_param = bind_lambda_implicit_scope(ctx, expr_id, body, expected_recv, taken);
        let at = ctx.expr_position(expr_id);
        let mut param_tys: Vec<Type<'db>> = Vec::new();
        let hir = ctx.bwsm.clone();
        let signature = match &hir.body.exprs[expr_id] {
            Expr::Lambda { signature, .. } => signature.as_deref(),
            _ => None,
        };
        for (pat_id, type_ref_opt) in params.iter().zip(param_types.iter()) {
            let ty = type_ref_opt
                .as_ref()
                .map(|tr| {
                    vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, tr, at)
                })
                .map(|written| parameter_type(ctx, signature, *pat_id, written))
                .unwrap_or_else(|| Type::new_error(ctx.db));
            param_tys.push(ty);
            infer_pat::<Walk>(ctx, *pat_id, InferTy::Resolved(ty));
        }
        if let Some(signature) = signature {
            for &(pat, default) in &signature.param_defaults {
                crate::parameter_default_attribution::infer_param_default::<Walk>(
                    ctx, pat, default,
                );
            }
        }
        param_tys.extend(implicit_param);
        let ret_expected = return_type.map(|tr| {
            InferTy::Resolved(
                vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, tr, at),
            )
        });
        if let Some(target) = expected_ret_for_postponed {
            ctx.lambda_targets.insert(expr_id, target);
        }
        // A Kotlin lambda converted to a functional interface has that
        // interface's type. An anonymous function retains its written
        // function type and records the conversion at the use site.
        let sam = kotlin_sam_target(ctx, expr_id, params.len());
        if let Some((target, ret)) = sam
            && ctx.record_lowering_facts
        {
            let fn_ty = Type::new(
                ctx.db,
                TypeKind::Function {
                    receiver: expected_recv,
                    params: param_tys.clone().into_boxed_slice(),
                    ret,
                    suspend,
                },
                vlie_type_model::Nullability::NotNull,
            );
            ctx.sam_conversions.insert(expr_id, (fn_ty, target));
        }
        let frame = match sam {
            Some((target, ret)) if !function_expression => LambdaFrame::Sam { target, ret },
            _ => LambdaFrame::Explicit {
                receiver: expected_recv,
                params: param_tys,
                declared_ret: ret_expected.clone(),
                postponed_target: expected_ret_for_postponed,
                suspend,
            },
        };
        ctx.lambda_depth += 1;
        ctx.lambda_frames.push((expr_id, frame));
        let in_place = ctx.in_place_lambdas.get(&expr_id).copied();
        let target = match ret_expected.or(expected_ret_for_postponed.map(InferTy::Resolved)) {
            Some(target) => Expected::Type(target),
            None if matches!(ctx.expected(), Expected::CallbackInputs(_))
                || vlie_inference_callback_attribution::implicit_parameter_entry::gives_no_target(ctx) =>
            {
                Expected::Nothing
            }
            None => Expected::Unknown,
        };
        begin_lambda_body(ctx, expr_id, body, in_place, target.clone());
        push_post(stack, PostStep::Expr(expr_id));
        // JLS 15.27.3: the body's target is the function type's result. A
        // Java lambda declares none, so it comes from the expected type; a
        // `() -> new NodeList<>()` takes this case and left its diamond with
        // no target.
        vlie_inference_context::expression_walk::sched_body(stack, body, target);
        return;
    }

    // Case B: param types from the expected context.
    if let Some((_, mut expected_params, expected_ret, _)) = expected_fn
        && expected_params.len() == context_count + params.len()
    {
        expected_params.drain(..context_count);
        let at = ctx.expr_position(expr_id);
        for (idx, pty) in expected_params.iter_mut().enumerate() {
            if let Some(Some(tr)) = param_types.get(idx)
                && !tr.is_var()
            {
                *pty = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, tr, at);
            }
        }
        bind_lambda_implicit_scope(
            ctx,
            expr_id,
            body,
            expected_recv,
            Some(expected_params.as_slice()),
        );
        for (pat_id, pty) in params.iter().zip(expected_params.iter()) {
            infer_pat::<Walk>(ctx, *pat_id, InferTy::Resolved(*pty));
        }
        let (frame, target) = if let Some(ret) = expected_ret {
            ctx.lambda_targets.insert(expr_id, ret);
            (
                LambdaFrame::FunctionType {
                    receiver: expected_recv,
                    params: expected_params,
                    ret,
                    suspend,
                },
                Expected::Type(InferTy::Resolved(ret)),
            )
        } else {
            (
                LambdaFrame::Explicit {
                    receiver: expected_recv,
                    params: expected_params,
                    declared_ret: None,
                    postponed_target: None,
                    suspend,
                },
                Expected::Nothing,
            )
        };
        ctx.lambda_depth += 1;
        ctx.lambda_frames.push((expr_id, frame));
        let in_place = ctx.in_place_lambdas.get(&expr_id).copied();
        begin_lambda_body(ctx, expr_id, body, in_place, target.clone());
        push_post(stack, PostStep::Expr(expr_id));
        vlie_inference_context::expression_walk::sched_body(stack, body, target);
        return;
    } else if let Some(expected_ty) = sam_target
        && let Some(sam) = sam_fn
        && context_count == 0
        && sam.params.len() == params.len()
    {
        let mut sam_params = sam.params;
        let sam_ret = sam.ret;
        let expected_recv = if literal {
            expected_recv.or(sam.receiver)
        } else {
            expected_recv
        };
        let suspend = literal && sam.suspend;
        let at = ctx.expr_position(expr_id);
        for (idx, pty) in sam_params.iter_mut().enumerate() {
            if let Some(Some(tr)) = param_types.get(idx)
                && !tr.is_var()
            {
                *pty = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, tr, at);
            }
        }
        bind_lambda_implicit_scope(
            ctx,
            expr_id,
            body,
            expected_recv,
            Some(sam_params.as_slice()),
        );
        for (pat_id, pty) in params.iter().zip(sam_params.iter()) {
            infer_pat::<Walk>(ctx, *pat_id, InferTy::Resolved(*pty));
        }
        ctx.lambda_targets.insert(expr_id, sam_ret);
        ctx.lambda_depth += 1;
        let function_class = is_function_n(ctx, expected_ty);
        if !function_class && ctx.record_lowering_facts && !is_java {
            let fn_ty = Type::new(
                ctx.db,
                TypeKind::Function {
                    receiver: expected_recv,
                    params: sam_params.clone().into_boxed_slice(),
                    ret: sam_ret,
                    suspend,
                },
                vlie_type_model::Nullability::NotNull,
            );
            ctx.sam_conversions.insert(expr_id, (fn_ty, expected_ty));
        }
        let frame = if function_class || function_expression {
            LambdaFrame::FunctionType {
                receiver: expected_recv,
                params: sam_params,
                ret: sam_ret,
                suspend,
            }
        } else {
            LambdaFrame::Sam {
                target: expected_ty,
                ret: sam_ret,
            }
        };
        ctx.lambda_frames.push((expr_id, frame));
        let in_place = ctx.in_place_lambdas.get(&expr_id).copied();
        let target = Expected::Type(InferTy::Resolved(sam_ret));
        begin_lambda_body(ctx, expr_id, body, in_place, target.clone());
        push_post(stack, PostStep::Expr(expr_id));
        vlie_inference_context::expression_walk::sched_body(stack, body, target);
        return;
    }

    // Case C: defer — fresh Var params, push to the deferred list, record a
    // fresh Var. The body is not scheduled here; Phase 2 re-infers it.
    let entry = ctx.refinements.reserve_lambda_entry(expr_id);
    vlie_inference_flow_attribution::smart_cast_invalidation::clear_assigned_narrowings(ctx, body);
    let param_vars: Vec<InferTy<'_>> = params.iter().map(|_| ctx.table.fresh_var()).collect();
    for (pat_id, var) in params.iter().zip(param_vars.iter()) {
        infer_pat::<Walk>(ctx, *pat_id, var.clone());
    }
    ctx.deferred_lambdas
        .push(vlie_inference_context::context::DeferredLambda {
            expr_id,
            visit_count: 0,
            entry,
        });
    let var = ctx.table.fresh_var();
    ctx.in_progress.record_expr(expr_id, var);
}

/// The expected type at each argument a Kotlin object expression gives the
/// constructor of its superclass `class`, as [`resolve_call_signature`] gives
/// a call's. `None` in Java, whose creation types its arguments itself.
pub fn superclass_constructor_signature<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    class: &TypeRef,
    args: &[ExprId<'db>],
) -> Option<Vec<Expected<'db>>> {
    if vlie_inference_context::utils::is_java(ctx) || args.is_empty() {
        return None;
    }
    let at = ctx.expr_position(expr_id);
    let class = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, class, at);
    let TypeKind::Applied {
        base,
        args: written,
        ..
    } = class.kind(ctx.db)
    else {
        return None;
    };
    let written: Vec<Type<'db>> = written
        .iter()
        .filter_map(vlie_inference_receiver_lookup::call_site::type_arg_inner)
        .collect();
    if let [_] = args
        && let Some(function) = sam_constructor_parameter(ctx, *base, &written)
    {
        return Some(vec![Expected::Type(InferTy::Resolved(function))]);
    }
    let candidates = ctx
        .type_decl(*base)
        .members(ctx.db)
        .iter()
        .filter(|m| {
            matches!(
                m.kind,
                vlie_declaration_types::MemberDeclKind::Constructor { .. }
            )
        })
        .filter_map(|m| {
            let name = ResolvedName::Member {
                owner: *base,
                member_index: m.member_index,
            };
            let candidate = Candidate::of(ctx, &name, Site::ImplicitSelf)?;
            map_kotlin_candidate(ctx, expr_id, args, candidate)
        })
        .filter(|c| c.takes_arity(args.len()))
        .collect();
    let known = vec![None; args.len()];
    let candidates = filter_signature_candidates(ctx, args, &known, candidates);
    finish_constructor_signature::<Walk>(ctx, expr_id, *base, &written, args, &known, &candidates)
        .map(|target| target.types)
}
