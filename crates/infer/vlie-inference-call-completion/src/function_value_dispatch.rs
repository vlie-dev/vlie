// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Dispatches calls through function values, scoped extensions or invoke members.

use vlie_hir_queries::{Expr, ExprId};
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use crate::kotlin_receiver_completion::type_receiver_call;
use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_inference_context::state::ImplicitIt;
use vlie_inference_invocation_checks::receiver_and_constructor_selection::SelectionLookup;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback;
use vlie_inference_type_attribution::invocation_types::Pass;

use vlie_inference_candidate_mapping::property_invoke_candidates::member_invokes;
use vlie_inference_candidate_mapping::property_invoke_candidates::takes_callback_shapes;
use vlie_inference_expression_disambiguation::function_value_applicability::holds_so_far;
use vlie_inference_functional::function_value_checks::report_nullable_function;
/// The type of `call` as a call of a property `receiver` has: the value of a
/// member property, or of the property of a Java getter, invoked with the
/// call's arguments. `on` says which receiver of the call that is. `None` when the receiver has no such property that the
/// call can access, or its value doesn't take them.
use vlie_inference_member_attribution::function_receiver_calls::function_invocations;
use vlie_inference_member_attribution::function_receiver_calls::receiver_function_params;
use vlie_inference_receiver_lookup::callable_type::unwrap_callable_type;
use vlie_inference_type_attribution::function_value_shapes::extension_function_of;
use vlie_inference_type_attribution::function_value_shapes::function_value_params;

/// [`invoke_applicable`] for the call `expr_id` while it is scheduled, with
/// the types its arguments have so far. One not yet typed fits any parameter.
pub(crate) fn applicable_so_far<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    value: Type<'db>,
) -> bool {
    holds_so_far(ctx, expr_id, &[], |call| {
        invoke_applicable::<Walk>(ctx, call, value)
    })
}

/// Diagnose a function value's rejected arity once applicable callable and
/// extension candidates have been exhausted. Its receiver may be supplied by
/// the written arguments or an implicit receiver, as for successful calls.
pub fn diagnose_function_value_arity<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    value: Type<'db>,
) -> bool {
    if ctx.in_progress.reported_calls.contains(&call.expr_id) {
        return false;
    }
    let invocations = function_invocations(ctx, call.expr_id, value);
    if invocations.is_empty()
        || invocations
            .iter()
            .any(|candidate| candidate.takes_arity(call.args.len()))
    {
        return false;
    }
    let selection = KotlinSelection::of_candidates::<Walk>(
        ctx,
        invocations,
        call.expr_id,
        call.arg_tys,
        call.args,
        &[],
    );
    vlie_inference_call_selection::kotlin_call_diagnostics::diagnose_kt_call_application::<Walk>(
        ctx,
        call.expr_id,
        call.method_name,
        &selection,
        call.args,
        call.arg_tys,
    )
}

/// Whether a lexical function value is applicable at this extension level.
pub(crate) fn extension_value_applies<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    callee: &InferTy<'db>,
    receiver: Type<'db>,
) -> bool {
    let InferTy::Resolved(callee) = *callee else {
        return false;
    };
    let callee = extension_function_of(ctx, callee);
    callee.nullability(ctx.db) != Nullability::Nullable
        && !vlie_inference_receiver_lookup::call_site::is_infix_call_expr(ctx, call.expr_id)
        && extension_value_selection::<Walk>(ctx, call, callee, receiver)
            .is_some_and(|selection| selection.applicable_candidate().is_some())
}

/// Select or recover through a lexical receiver-function value, whether
/// introduced by a named binding or an implicit lambda parameter. An infix
/// call takes no value, because an `invoke` of a function type isn't `infix`,
/// so it reaches one only in recovery.
pub fn extension_value_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    callee: Option<&InferTy<'db>>,
    actual: Type<'db>,
    fallback: ArityFallback,
) -> Option<InferTy<'db>> {
    let recover = fallback == ArityFallback::Allowed;
    let infix = vlie_inference_receiver_lookup::call_site::is_infix_call_expr(ctx, call.expr_id);
    if infix && !recover {
        return None;
    }
    let callee = match callee {
        Some(InferTy::Resolved(callee)) => extension_function_of(ctx, *callee),
        None | Some(InferTy::Var(_)) => return recover.then(|| ctx.error_ty()),
        _ => return None,
    };
    if matches!(
        callee.kind(ctx.db),
        TypeKind::Error | TypeKind::InferVar { .. }
    ) {
        return recover.then(|| ctx.error_ty());
    }
    let TypeKind::Function {
        receiver: Some(formal),
        params,
        ret,
        ..
    } = callee.kind(ctx.db)
    else {
        return None;
    };
    if callee.nullability(ctx.db) == Nullability::Nullable && !recover {
        return None;
    }
    let Some(selection) = extension_value_selection::<Walk>(ctx, call, callee, actual) else {
        if !recover {
            return None;
        }
        // A selected receiver-function value proves the receiver mismatch
        // even when the ordinary callable tower has no candidate.
        if (actual.nullability(ctx.db) == Nullability::Nullable
            || vlie_type_hierarchy::kotlin_nullability::holds_null(ctx.db, ctx.view, actual))
            && receiver_function_params(
                ctx,
                callee,
                vlie_type_hierarchy::kotlin_nullability::non_null(ctx.db, ctx.view, actual),
            )
            .is_some()
        {
            if let Expr::Call {
                receiver: Some(receiver),
                ..
            } = ctx.bwsm.body.exprs[call.expr_id]
            {
                let ty = InferTy::Resolved(actual);
                if actual.nullability(ctx.db) == Nullability::Nullable {
                    if infix {
                        vlie_inference_invocation_checks::assignment_and_nullability_checks::report_unsafe_infix_call(ctx, receiver, &ty);
                    } else {
                        vlie_inference_invocation_checks::assignment_and_nullability_checks::report_unsafe_call(
                            ctx,
                            call.expr_id,
                            receiver,
                            &ty,
                        );
                    }
                } else if !vlie_inference_context::utils::is_java(ctx)
                    && !ctx.safe_call_inner.contains_key(&call.expr_id)
                    && !ctx.expr_range(call.expr_id).is_empty()
                    && !matches!(actual.kind(ctx.db), TypeKind::Never | TypeKind::Error)
                {
                    let display = ctx.type_printer().display_type(actual);
                    let range = ctx.expr_diagnostic_range(receiver);
                    let kind = if infix {
                        vlie_diagnostics::DiagnosticKind::KUnsafeInfixCall
                    } else {
                        vlie_diagnostics::DiagnosticKind::KUnsafeCall
                    };
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_diagnostics::Diagnostic::with_args(
                            kind,
                            range,
                            [smol_str::SmolStr::new(&display)],
                        ));
                }
            }
            return Some(InferTy::Resolved(*ret));
        }
        let miss = crate::call_result_completion::receiver_miss::<Walk>(
            ctx,
            call.expr_id,
            call.method_name,
            actual,
            vlie_inference_receiver_lookup::call_site::ReceiverAccess::Call,
        );
        let kind = match &miss {
            vlie_inference_candidate_mapping::receiver_call_candidates::ReceiverMiss::Unresolved => {
                vlie_diagnostics::DiagnosticKind::KUnresolvedReferenceWrongReceiver
            }
            other => other.diagnostic(),
        };
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                kind,
                ctx.expr_diagnostic_range(call.expr_id),
                [smol_str::SmolStr::new(call.method_name)],
            ));
        return Some(miss.recovered_result(ctx, call).unwrap_or_else(|| {
            if matches!(miss, vlie_inference_candidate_mapping::receiver_call_candidates::ReceiverMiss::Unresolved) {
                InferTy::Resolved(*ret)
            } else {
                ctx.error_ty()
            }
        }));
    };
    let applicable = selection.applicable_candidate();
    if applicable.is_none() {
        if !recover {
            return None;
        }
        vlie_inference_call_selection::kotlin_call_diagnostics::diagnose_kt_call_application::<Walk>(
            ctx,
            call.expr_id,
            call.method_name,
            &selection,
            call.args,
            call.arg_tys,
        );
    } else if infix && callee.nullability(ctx.db) != Nullability::Nullable {
        // The value takes the call in every way but its infix form.
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::KUnresolvedReference,
                ctx.expr_diagnostic_range(call.expr_id),
                [smol_str::SmolStr::new(call.method_name)],
            ));
    }
    report_nullable_function(ctx, call, callee);
    if formal.nullability(ctx.db) != Nullability::Nullable {
        vlie_inference_type_attribution::application_diagnostics::maybe_emit_platform_coercion(
            ctx,
            call.expr_id,
            &InferTy::Resolved(actual),
        );
    }
    Some(match applicable {
        Some(function) => {
            crate::call_result_completion::type_value_call::<Walk>(ctx, call, function)
        }
        None => {
            settle_function_value_args::<Walk>(ctx, call.expr_id, call.args, None, params);
            InferTy::Resolved(*ret)
        }
    })
}

/// The argument selection for a receiver-function value. Its written
/// receiver fits the receiver slot before arguments are mapped.
fn extension_value_selection<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    callee: Type<'db>,
    receiver: Type<'db>,
) -> Option<KotlinSelection<'db>> {
    let callee = unwrap_callable_type(ctx.db, callee);
    let (params, ret) = receiver_function_params(ctx, callee, receiver)?;
    let mut candidate = vlie_inference_receiver_lookup::call_site::function_invoke_candidate(
        ctx,
        callee,
        params.to_vec(),
        ret,
    );
    if let TypeKind::Function {
        receiver: formal, ..
    } = callee.kind(ctx.db)
    {
        candidate.extended = *formal;
        candidate.called_on = Some(receiver);
    }
    let witnesses = vlie_inference_invocation_checks::invocation_checks::explicit_type_arg_types(
        ctx,
        call.type_args,
        ctx.expr_position(call.expr_id),
    );
    Some(KotlinSelection::of_candidates::<Walk>(
        ctx,
        vec![candidate],
        call.expr_id,
        call.arg_tys,
        call.args,
        &witnesses,
    ))
}

/// Invoke the implicit lambda parameter at its lexical level. For a dotted
/// call, the Kotlin specification's "Call with an explicit receiver" rule
/// supplies the written receiver to the function value's receiver slot
/// before mapping the remaining arguments.
/// When no applicable declaration is found, diagnose a refused invocation
/// in the same way as other function values.
pub fn implicit_it_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    it: ImplicitIt<'db>,
    receiver: Option<Type<'db>>,
    fallback: ArityFallback,
) -> Option<InferTy<'db>> {
    let Some(actual) = receiver else {
        if fallback == ArityFallback::Allowed {
            return Some(refused_implicit_it_call::<Walk>(ctx, call, it));
        }
        let callee = vlie_inference_receiver_lookup::implicit_parameter_types::callee_type(
            ctx,
            call.expr_id,
            it,
        )?;
        let result = value_call::<Walk>(ctx, call, callee)?;
        vlie_inference_type_attribution::implicit_parameter_inference::note_smart_cast(
            ctx,
            call.expr_id,
            it,
            callee,
        );
        report_nullable_function(ctx, call, callee);
        return Some(result);
    };
    let callee = vlie_inference_receiver_lookup::implicit_parameter_types::callee_type(
        ctx,
        call.expr_id,
        it,
    );
    let result = extension_value_call::<Walk>(
        ctx,
        call,
        callee.map(InferTy::Resolved).as_ref(),
        actual,
        fallback,
    )?;
    if let Some(callee) = callee {
        vlie_inference_type_attribution::implicit_parameter_inference::note_smart_cast(
            ctx,
            call.expr_id,
            it,
            callee,
        );
    }
    Some(result)
}

/// The `invoke` of the class of `value` that takes the arguments of `call` and
/// that the body can't access.
pub(crate) fn inaccessible_invoke<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    value: Type<'db>,
) -> Option<(vlie_salsa::TypeId<'db>, u32)> {
    let value = unwrap_callable_type(ctx.db, value);
    if matches!(value.kind(ctx.db), TypeKind::Function { .. }) {
        return None;
    }
    let invokes = member_invokes(ctx, call, value);
    if invokes.is_empty() {
        return None;
    }
    let witnesses = if call.type_args.is_empty() {
        Vec::new()
    } else {
        vlie_inference_invocation_checks::invocation_checks::explicit_type_arg_types(
            ctx,
            call.type_args,
            ctx.expr_position(call.expr_id),
        )
    };
    invokes.into_iter().find_map(|(invoke, accessible)| {
        let ResolvedName::Member {
            owner,
            member_index,
        } = invoke.name
        else {
            return None;
        };
        (!accessible
            && takes_callback_shapes(ctx, call, invoke.clone())
            && crate::bare_call_applicability::takes_arguments_with_witnesses::<Walk>(
                ctx, call, invoke, &witnesses,
            ))
        .then_some((owner, member_index))
    })
}

/// Whether an `invoke` of a value of type `value`, its own or an extension,
/// takes the arguments of `call`.
pub fn invoke_applicable<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    value: Type<'db>,
) -> bool {
    let invoke = ReceiverCall {
        method_name: ConventionName::Invoke.as_str(),
        ..*call
    };
    invokes_itself::<Walk>(ctx, &invoke, value)
        || crate::extension_applicability::call_names::<Walk>(
            ctx,
            &invoke,
            value,
            ArityFallback::Refused,
        )
        .iter()
        .any(|name| {
            vlie_inference_candidate_preparation::extension_candidate::candidate(
                ctx,
                call.expr_id,
                name,
            )
            .is_none_or(|candidate| takes_callback_shapes(ctx, call, candidate))
        })
}

/// Whether an extension `invoke` in scope takes a value of type `value` and
/// the arguments of `call`.
pub fn invoked_by_extension<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    value: Type<'db>,
) -> bool {
    let invoke = ReceiverCall {
        method_name: ConventionName::Invoke.as_str(),
        ..*call
    };
    !crate::extension_applicability::call_names::<Walk>(ctx, &invoke, value, ArityFallback::Refused)
        .is_empty()
}

/// Whether an extension `invoke` that an implicit receiver or a local scope
/// declares takes a value of type `value` and the arguments of `call`. It is
/// asked with the value, before a function declared further out.
pub fn invoked_by_scoped_extension<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    value: Type<'db>,
) -> bool {
    let invoke = ReceiverCall {
        method_name: ConventionName::Invoke.as_str(),
        ..*call
    };
    let names = crate::extension_applicability::call_names::<Walk>(
        ctx,
        &invoke,
        value,
        ArityFallback::Refused,
    );
    let given =
        vlie_inference_expression_disambiguation::member_extension_candidates::member_extensions(
            ctx,
            call.expr_id,
            invoke.method_name,
            &|name| names.contains(name),
        );
    names.iter().any(|name| {
        let scoped = given.contains(name)
            || match name.name {
                ResolvedName::Local(_) => true,
                ResolvedName::Member { owner, .. } => {
                    vlie_inference_candidate_preparation::place_receivers::dispatch_receiver(
                        ctx, owner,
                    )
                    .is_some()
                }
                _ => false,
            };
        scoped
            && vlie_inference_candidate_preparation::extension_candidate::candidate(
                ctx,
                call.expr_id,
                name,
            )
            .is_none_or(|candidate| takes_callback_shapes(ctx, call, candidate))
    })
}

/// Whether a value of type `value` is a function or has an `invoke` of its
/// own that takes the arguments of `call`.
pub fn invokes_itself<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    value: Type<'db>,
) -> bool {
    let unwrapped = unwrap_callable_type(ctx.db, value);
    if matches!(unwrapped.kind(ctx.db), TypeKind::Function { .. }) {
        return function_value_params(ctx, call.expr_id, unwrapped, call.arg_tys.len())
            .is_some_and(|(params, ret)| {
                crate::bare_call_applicability::takes_arguments::<Walk>(
                    ctx,
                    call,
                    vlie_inference_receiver_lookup::call_site::function_invoke_candidate(
                        ctx, unwrapped, params, ret,
                    ),
                )
            });
    }
    let invokes = member_invokes(ctx, call, unwrapped);
    if invokes.is_empty() {
        return false;
    }
    let witnesses = if call.type_args.is_empty() {
        Vec::new()
    } else {
        vlie_inference_invocation_checks::invocation_checks::explicit_type_arg_types(
            ctx,
            call.type_args,
            ctx.expr_position(call.expr_id),
        )
    };
    invokes.into_iter().any(|(invoke, accessible)| {
        accessible
            && takes_callback_shapes(ctx, call, invoke.clone())
            && crate::bare_call_applicability::takes_arguments_with_witnesses::<Walk>(
                ctx, call, invoke, &witnesses,
            )
    })
}

/// The type of the Kotlin call `call` on a value of type `receiver`, which
/// it is resolved to: the member that takes the arguments, or else the
/// extension in scope that does. `None` when no function takes them.
fn operator_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
) -> Option<InferTy<'db>> {
    for class in vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, receiver) {
        if let Some(lookup) = SelectionLookup::at_site(ctx, call, class)
            && let Some(result) = type_receiver_call::<Walk>(ctx, &lookup, ArityFallback::Refused)
        {
            return Some(result);
        }
    }
    let (function, result) =
        crate::extension_applicability::type_extension_call::<Walk>(ctx, call, receiver, false)?;
    vlie_inference_type_attribution::invocation_types::record_call_resolution(
        ctx,
        call.expr_id,
        &function,
    );
    Some(result)
}

/// The type of `call`, `it(..)`, which neither the implicit lambda parameter
/// `it` nor a function of the name takes. A function still gives its result.
fn refused_implicit_it_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    it: ImplicitIt<'db>,
) -> InferTy<'db> {
    let Some(ty) = vlie_inference_receiver_lookup::implicit_parameter_types::callee_type(
        ctx,
        call.expr_id,
        it,
    ) else {
        return ctx.error_ty();
    };
    vlie_inference_type_attribution::implicit_parameter_inference::note_smart_cast(
        ctx,
        call.expr_id,
        it,
        ty,
    );
    let unwrapped = unwrap_callable_type(ctx.db, ty);
    if let TypeKind::Function {
        receiver,
        params,
        ret,
        ..
    } = unwrapped.kind(ctx.db)
    {
        report_nullable_function(ctx, call, ty);
        diagnose_function_value_arity::<Walk>(ctx, call, unwrapped);
        settle_function_value_args::<Walk>(ctx, call.expr_id, call.args, *receiver, params);
        return InferTy::Resolved(*ret);
    }
    let callee = InferTy::Resolved(ty);
    crate::call_result_completion::report_refused_value::<Walk>(ctx, call, &callee);
    ctx.error_ty()
}

/// [`invoked_by_scoped_extension`] for the call `expr_id` while it is
/// scheduled, with the argument types `known_arg_tys` that a scope-tower
/// search offers, and for the others the types they have so far.
pub(crate) fn scoped_extension_so_far<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    value: Type<'db>,
    known_arg_tys: &[Option<Type<'db>>],
) -> bool {
    holds_so_far(ctx, expr_id, known_arg_tys, |call| {
        invoked_by_scoped_extension::<Walk>(ctx, call, value)
    })
}

/// Settle pending unstable smart-cast arguments passed to a Kotlin function
/// value (`f(x)` where `f: (T) -> R` or `R.(T) -> U`) against each parameter's
/// resolved type. The value doesn't take the arguments as a whole, so no
/// selected function settles them.
pub fn settle_function_value_args<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call_expr: vlie_hir_queries::ExprId<'db>,
    args: &[vlie_hir_queries::ExprId<'db>],
    receiver: Option<Type<'db>>,
    params: &[Type<'db>],
) {
    if vlie_inference_context::utils::is_java(ctx) {
        return;
    }
    let receiver_written = receiver.is_some() && args.len() == params.len() + 1;
    if ctx.record_lowering_facts {
        let mut pairs = Vec::with_capacity(args.len());
        if receiver_written && let (Some(&arg), Some(recv_ty)) = (args.first(), receiver) {
            pairs.push((arg, recv_ty));
        }
        for (&arg, &param_ty) in args
            .iter()
            .skip(usize::from(receiver_written))
            .zip(params.iter())
        {
            pairs.push((arg, param_ty));
        }
        ctx.call_arg_targets.insert(call_expr, pairs);
    }
    if ctx.in_progress.unstable_smartcasts.is_empty()
        && ctx.in_progress.pending_local_smartcasts.is_empty()
    {
        return;
    }
    if receiver_written && let (Some(&arg), Some(recv_ty)) = (args.first(), receiver) {
        vlie_inference_call_selection::unstable_smartcast::settle_for_target(ctx, arg, recv_ty);
    }
    for (&arg, &param_ty) in args
        .iter()
        .skip(usize::from(receiver_written))
        .zip(params.iter())
    {
        vlie_inference_call_selection::unstable_smartcast::settle_for_target(ctx, arg, param_ty);
    }
}

/// The type of calling a value of type `value` with the arguments of `call`.
/// `None` when it takes no such arguments.
pub fn value_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    value: Type<'db>,
) -> Option<InferTy<'db>> {
    // With the receiver among its arguments, the call is one of the
    // reflection class.
    let extension = extension_function_of(ctx, value);
    let value = match extension.kind(ctx.db) {
        TypeKind::Function { params, .. } if params.len() == call.args.len() => extension,
        _ => unwrap_callable_type(ctx.db, value),
    };
    if let TypeKind::Function {
        receiver,
        params,
        ret,
        ..
    } = value.kind(ctx.db)
    {
        let invocations = function_invocations(ctx, call.expr_id, value);
        let witnesses = if call.type_args.is_empty() {
            Vec::new()
        } else {
            vlie_inference_invocation_checks::invocation_checks::explicit_type_arg_types(
                ctx,
                call.type_args,
                ctx.expr_position(call.expr_id),
            )
        };
        let taken = invocations.into_iter().find(|invoke| {
            crate::bare_call_applicability::takes_arguments_with_witnesses::<Walk>(
                ctx,
                call,
                invoke.clone(),
                &witnesses,
            )
        });
        if let Some(invoke) = taken {
            return Some(crate::call_result_completion::type_value_call::<Walk>(
                ctx, call, &invoke,
            ));
        }
        // The only function of the value still gives its result where the
        // number of arguments is right.
        let count = call.args.len();
        if call.pass == Pass::Final
            && (count == params.len() || (receiver.is_some() && count == params.len() + 1))
        {
            settle_function_value_args::<Walk>(ctx, call.expr_id, call.args, *receiver, params);
            return Some(InferTy::Resolved(*ret));
        }
        return None;
    }
    let invoke = ReceiverCall {
        method_name: ConventionName::Invoke.as_str(),
        ..*call
    };
    let named = ctx.in_progress.call_resolutions.get(call.expr_id).copied();
    let result = operator_call::<Walk>(ctx, &invoke, value);
    if result.is_some() {
        if !vlie_inference_context::utils::is_java(ctx) {
            let args: Vec<Type<'db>> = call
                .arg_tys
                .iter()
                .map(|arg| vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, arg))
                .collect();
            vlie_inference_call_selection::invoke_modifier_checks::check_invoke_modifier::<Walk>(
                ctx,
                call.expr_id,
                value,
                &args,
            );
        }
        // The callee's name is the value's, whose declaration it keeps.
        let invoked = ctx.in_progress.call_resolutions.get(call.expr_id).copied();
        if let Some(named) = named {
            ctx.in_progress.call_resolutions.insert(call.expr_id, named);
        } else {
            ctx.in_progress.call_resolutions.remove(call.expr_id);
        }
        if let Some(operator) = invoked.flatten() {
            ctx.invoked_operators.insert(call.expr_id, operator);
        }
    }
    result
}
