// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Completes invocation results, nested Kotlin constraints and generic member return types.

use rustc_hash::FxHashSet;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, InferVarFlavour, InferVarId, Nullability, Type, TypeKind};

use vlie_inference_constraints::{Bound, BoundKind};
use vlie_inference_context::context::{Expected, InferenceContext};

use vlie_inference_candidate_preparation::candidate_diagnostics::resolve_call_return_type;
use vlie_inference_contract_attribution_kotlin::narrow_places::CalledOn;
use vlie_inference_overload_applicability::receiver_reachability::Reached;

use vlie_inference_candidate_mapping::receiver_call_candidates::ReceiverMiss;
use vlie_inference_candidate_mapping::receiver_call_candidates::has_static_property;
use vlie_inference_candidate_mapping::receiver_call_candidates::receiver_function_value_type;
use vlie_inference_candidate_preparation::candidate_preparation::CalledValue;
use vlie_inference_candidate_preparation::candidate_preparation::ReceiverRecovery;
use vlie_inference_candidate_preparation::candidate_preparation::builder_lambda_args_for;
use vlie_inference_candidate_preparation::candidate_preparation::declared_value_callee_type;
use vlie_inference_candidate_preparation::candidate_preparation::erased_by_raw_site;
use vlie_inference_candidate_preparation::candidate_preparation::extends_its_type_parameter;
use vlie_inference_candidate_preparation::candidate_preparation::extension_constraint;
use vlie_inference_candidate_preparation::candidate_preparation::finish_unsettled_generic_call;
use vlie_inference_candidate_preparation::candidate_preparation::maybe_emit_selected_receiver_coercion;
use vlie_inference_candidate_preparation::candidate_preparation::property_of_receiver;
use vlie_inference_candidate_preparation::candidate_preparation::substitute_kotlin_result_type;
use vlie_inference_candidate_preparation::candidate_preparation::value_callee_type;
use vlie_inference_candidate_preparation::candidate_preparation::value_not_invokable;
use vlie_inference_context::utils::owner_is_java;
use vlie_inference_context::utils::record_postponed_bindings;
use vlie_inference_context::utils::substitute_type_params;
use vlie_inference_context::utils::type_contains_any_postponed;
use vlie_inference_expression_disambiguation::qualified_call_candidates::implicit_value_by_shape;
use vlie_inference_expression_disambiguation::qualified_call_candidates::member_function_takes;
use vlie_inference_expression_disambiguation::qualified_call_candidates::package_qualified_class;
use vlie_inference_expression_disambiguation::qualified_call_candidates::package_qualified_functions;
use vlie_inference_expression_disambiguation::qualified_call_candidates::record_builder_bounds;
use vlie_inference_expression_disambiguation::qualified_call_candidates::record_kotlin_invocation_facts;
use vlie_inference_expression_disambiguation::qualified_call_candidates::return_position_lambda_args_for;
use vlie_inference_expression_disambiguation::qualified_call_candidates::type_literals_by_references;
use vlie_inference_flow_attribution::smart_cast_application::called_value_type;
use vlie_inference_invocation_checks::receiver_and_constructor_selection::sam_constructor_applicable;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_constraints::receiver_call_constraints::extract_postponed_bindings;
use vlie_inference_receiver_constraints::receiver_call_constraints::has_inferred_argument;
use vlie_inference_receiver_constraints::receiver_call_constraints::postponed_uses;
use vlie_inference_receiver_constraints::receiver_call_constraints::record_postponed_from_expected;
use vlie_inference_receiver_constraints::receiver_call_constraints::report_inference_failure;
use vlie_inference_receiver_lookup::call_site::MemberScope;
use vlie_inference_receiver_lookup::call_site::ReceiverAccess;
use vlie_inference_receiver_lookup::call_site::candidate_vararg_element;
use vlie_inference_receiver_lookup::call_site::declaration;
use vlie_inference_receiver_lookup::call_site::detect_no_information_for_type_param;
use vlie_inference_receiver_lookup::call_site::function_invoke_candidate;
use vlie_inference_receiver_lookup::call_site::is_callback_argument;
use vlie_inference_receiver_lookup::call_site::is_infix_call_expr;
use vlie_inference_receiver_lookup::call_site::is_local_function_declaration;
use vlie_inference_receiver_lookup::call_site::nested_call_has_error_arg;
use vlie_inference_receiver_lookup::call_site::record_kotlin_argument_facts;
use vlie_inference_receiver_lookup::call_site::replay_postponed_assignability;
use vlie_inference_receiver_lookup::call_site::source_modifiers;
use vlie_inference_type_attribution::invocation_types::classifier_invoke_receiver;
use vlie_inference_type_attribution::invocation_types::is_extension_function;
use vlie_inference_type_attribution::invocation_types::is_lexical_function_value;
use vlie_inference_type_attribution::invocation_types::local_function_parameters;
use vlie_inference_type_attribution::invocation_types::members_are_known;
use vlie_inference_type_attribution::invocation_types::record_call_resolution;
use vlie_inference_type_attribution::invocation_types::report_function_expected;
use vlie_inference_type_attribution::invocation_types::type_contains_outer_postponed;
use vlie_inference_type_attribution::invocation_types::uses_receiver_out_of_sight;
use vlie_inference_type_attribution::invocation_types::value_name_in_scope;

/// The failed receiver-function values named `name`, reduced by the
/// canonical `invoke` declaration. K2 keeps the last occurrence of a
/// declaration even if its function type arguments differ. Different arities
/// or suspension kinds name different declarations.
fn additional_function_values<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    site: &vlie_name_resolution::UseSite<'_, 'db>,
    expr: ExprId<'db>,
    name: &str,
) -> (usize, Option<Type<'db>>) {
    let properties =
        vlie_inference_candidate_mapping::property_invoke_candidates::refused_receiver_function_properties(ctx, expr, name);
    let mut lexical_values = Vec::new();
    let mut outer_values = Vec::new();
    let mut visited: FxHashSet<_> = properties
        .iter()
        .map(|(name, _)| declaration(name))
        .collect();
    let infix = is_infix_call_expr(ctx, expr);
    // The resolver returns the first level whose declarations pass its
    // predicate. Exclude declarations already visited to read later levels.
    loop {
        let names = vlie_name_resolution::resolve_extension_in_written_scopes(
            ctx.db,
            site,
            name,
            &ctx.resolution_facts(),
            &|candidate| {
                if visited.contains(&declaration(candidate))
                    || is_local_function_declaration(ctx, candidate)
                    || (infix && is_lexical_function_value(ctx, candidate))
                {
                    return false;
                }
                let mut found = false;
                ctx.reads_if(|| {
                    found = receiver_function_value_type(ctx, expr, candidate).is_some();
                    false
                });
                found
            },
        );
        if names.is_empty() {
            break;
        }
        for candidate in names {
            visited.insert(declaration(&candidate));
            let mut value = None;
            ctx.reads_if(|| {
                value = receiver_function_value_type(ctx, expr, &candidate);
                false
            });
            if let Some(value) = value {
                if is_lexical_function_value(ctx, &candidate) {
                    lexical_values.push(value);
                } else {
                    outer_values.push(value);
                }
            }
        }
    }
    if !infix {
        lexical_values.extend(
            crate::implicit_parameter_candidates::call_candidates(ctx, expr)
                .iter()
                .filter(|candidate| {
                    !matches!(candidate, crate::implicit_parameter_candidates::CallCandidate::Declared(_))
                })
                .filter_map(|candidate| match candidate.value::<Walk>(ctx, expr) {
                    Some(InferTy::Resolved(ty))
                        if vlie_inference_type_attribution::function_value_shapes::is_receiver_function(ctx, ty) =>
                    {
                        Some(ty)
                    }
                    _ => None,
                }),
        );
    }
    let mut invocations: Vec<((usize, bool), Type<'db>)> = Vec::new();
    for value in lexical_values
        .into_iter()
        .chain(properties.into_iter().map(|(_, ty)| ty))
        .chain(outer_values)
    {
        let TypeKind::Function {
            params, suspend, ..
        } = value.kind(ctx.db)
        else {
            continue;
        };
        let signature = (params.len(), *suspend);
        if let Some((_, previous)) = invocations.iter_mut().find(|(key, _)| *key == signature) {
            *previous = value;
        } else {
            invocations.push((signature, value));
        }
    }
    let recovery = match invocations.as_slice() {
        [(_, value)] => Some(*value),
        _ => None,
    };
    (invocations.len(), recovery)
}

/// The value that the call `expr_id` of `name` on `receiver`, of the type
/// `site`, calls with `args`: the receiver itself for `f.invoke { .. }` on a
/// function type, a property of the receiver, or a value in scope of a
/// function type with a receiver. `None` when `site` has a function `name`
/// that takes the shape of `args`.
pub(crate) fn called_through_receiver<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    site: Type<'db>,
    name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> Option<CalledValue<'db>> {
    let of_receiver = |ty: Type<'db>| CalledValue {
        ty: InferTy::Resolved(ty),
        takes_receiver: false,
    };
    // A package names declarations and cannot supply an extension receiver.
    if let Some(written) = receiver
        && (!package_qualified_functions::<Walk>(ctx, expr_id, written, name).is_empty()
            || package_qualified_class::<Walk>(ctx, expr_id, written, name).is_some())
    {
        return None;
    }
    if matches!(site.kind(ctx.db), TypeKind::Function { .. }) {
        return (name == ConventionName::Invoke.as_str()).then(|| of_receiver(site));
    }
    // A class's name: its static scope, and then its companion object.
    if let Some(written) = receiver
        && let TypeKind::Applied { base, .. } = site.kind(ctx.db)
        && vlie_inference_receiver_lookup::receiver_scope::class_qualifier(ctx, written)
            == Some(*base)
    {
        if member_function_takes(ctx, expr_id, site, name, args, MemberScope::Static) {
            return None;
        }
        if has_static_property(ctx, site, name) {
            return vlie_inference_candidate_mapping::extension_member_lookup::member_property(
                ctx,
                site,
                name,
                vlie_declaration_types::FieldScope::StaticOnly,
            )
            .map(|(_, ty)| of_receiver(ty));
        }
        let companion =
            vlie_inference_receiver_lookup::receiver_scope::companion_value(ctx, *base)?;
        return called_through_receiver::<Walk>(
            ctx,
            expr_id,
            receiver,
            companion,
            name,
            args,
            known_arg_tys,
        );
    }
    if member_function_takes(ctx, expr_id, site, name, args, MemberScope::All) {
        return None;
    }
    let site_ty = Some(InferTy::Resolved(site));
    // Lambdas are typed against the property's value; reading it makes the
    // body depend on it only when the call can invoke that value. A property
    // whose type depends on itself is one the call can't mean.
    let mut value = None;
    ctx.reads_if(|| {
        let scope = vlie_declaration_types::FieldScope::InstanceOnly;
        if vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_property_hidden(ctx, site, name, scope) {
            return false;
        }
        let property = property_of_receiver(ctx, receiver, &site_ty, name).filter(|property| {
            !vlie_inference_member_attribution::property_cycles::depends_on_itself(
                ctx,
                property.owner,
                property.member_index,
            )
        });
        let Some(property) = property else {
            return false;
        };
        let called = vlie_inference_flow_attribution::smart_cast_application::member_callee_type::<Walk>(
            ctx,
            expr_id,
            CalledOn::Written,
            property.ty,
        );
        value = Some(called);
        !matches!(called.kind(ctx.db), TypeKind::Error)
            && crate::function_value_dispatch::applicable_so_far::<Walk>(ctx, expr_id, called)
    });
    if let Some(value) = value {
        return Some(of_receiver(value));
    }
    let extended = |ty: InferTy<'db>| CalledValue {
        ty,
        takes_receiver: true,
    };
    let matches_shape = |signature: vlie_inference_context::state::Candidate<'db>| {
        vlie_inference_candidate_mapping::lambda_candidate_mapping::candidate_by_shape(ctx, expr_id, args, signature).is_some_and(
            |signature| {
                vlie_inference_expression_disambiguation::callback_candidate_filtering::candidate_fits_known_args(
                    ctx,
                    &signature,
                    args,
                    known_arg_tys,
                )
            },
        )
    };
    let fits = |value: Type<'db>| {
        value.nullability(ctx.db) != Nullability::Nullable
            && !is_infix_call_expr(ctx, expr_id)
            && vlie_inference_member_attribution::function_receiver_calls::receiver_function_params(
                ctx, value, site,
            )
            .is_some_and(|(params, ret)| {
                params.len() == args.len()
                    && matches_shape(function_invoke_candidate(ctx, value, params.to_vec(), ret))
            })
    };
    for candidate in crate::implicit_parameter_candidates::call_candidates(ctx, expr_id) {
        if let crate::implicit_parameter_candidates::CallCandidate::Declared(name) = &candidate
            && is_local_function_declaration(ctx, name)
        {
            if candidate.takes_receiver::<Walk>(ctx, expr_id, site)
                && vlie_inference_expression_disambiguation::callback_candidate_filtering::extension_by_shape(
                    ctx,
                    expr_id,
                    site,
                    args,
                    &Reached::declared(name.clone()),
                )
                .is_some_and(|signature| {
                    vlie_inference_expression_disambiguation::callback_candidate_filtering::candidate_fits_known_args(
                        ctx,
                        &signature,
                        args,
                        known_arg_tys,
                    )
                })
            {
                return None;
            }
            continue;
        }
        let chosen = ctx.chosen(|| {
            candidate
                .value::<Walk>(ctx, expr_id)
                .filter(|value| matches!(value, InferTy::Resolved(ty) if fits(*ty)))
        });
        if let Some(value) = chosen {
            return Some(extended(value));
        }
    }
    if let Some(value) = implicit_value_by_shape::<Walk>(ctx, expr_id, site, name, known_arg_tys) {
        return Some(value);
    }
    ctx.chosen(|| {
        value_in_scope::<Walk>(ctx, expr_id, name)
            .filter(|value| matches!(value, InferTy::Resolved(ty) if fits(*ty)))
    })
    .map(extended)
}

/// Whether the classifier can answer through a SAM constructor or the
/// invoke operator of its object or companion.
pub fn classifier_fallback_applicable<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    class: TypeId<'db>,
) -> bool {
    sam_constructor_applicable(ctx, call, class)
        || classifier_invoke_receiver(ctx, class).is_some_and(|value| {
            crate::function_value_dispatch::invoke_applicable::<Walk>(ctx, call, value)
        })
}

/// Finalize any partially completed nested Kotlin arguments passed to a
/// non-generic enclosing Kotlin call against its concrete parameter types,
/// recording their solved type arguments and expression types at every depth.
/// Returns whether any argument's own expression type was updated.
pub fn finalize_nested_kotlin_args_against_params<
    'db,
    Walk: vlie_inference_context::ExprWalk<'db>,
>(
    ctx: &mut InferenceContext<'db>,
    params: &[Type<'db>],
    is_vararg: bool,
    args: &[ExprId<'db>],
) -> bool {
    if ctx.nested_calls.is_empty() {
        return false;
    }
    let fixed = if is_vararg {
        params.len().saturating_sub(1)
    } else {
        params.len()
    };
    let vararg_elem =
        is_vararg
            .then(|| params.last())
            .flatten()
            .and_then(|p| match p.kind(ctx.db) {
                TypeKind::Array(elem) => Some(*elem),
                _ => None,
            });
    let mut completed = false;
    for (k, &arg_expr) in args.iter().enumerate() {
        let param = if k < fixed {
            params.get(k).copied()
        } else {
            vararg_elem
        };
        let Some(param) = param else {
            continue;
        };
        let targets: Vec<(ExprId<'db>, Type<'db>)> = if ctx.nested_calls.contains_key(&arg_expr) {
            vec![(arg_expr, param)]
        } else if let Some(leaves) =
            vlie_inference_call_selection::postponed_argument_facts::branch_results::<Walk>(
                ctx, arg_expr,
            )
        {
            leaves
                .into_iter()
                .filter(|(leaf, _)| ctx.nested_calls.contains_key(leaf))
                .map(|(leaf, nullable_target)| {
                    let target = if nullable_target {
                        param.or_null(ctx.db)
                    } else {
                        param
                    };
                    (leaf, target)
                })
                .collect()
        } else {
            continue;
        };
        let mut solved_branch = false;
        for (leaf_expr, target_ty) in targets {
            let Some(nested) = ctx.nested_calls.get(&leaf_expr).cloned() else {
                continue;
            };
            let sol = vlie_inference_overload_applicability::call_constraints::solve_joint(
                ctx,
                &vlie_inference_overload_applicability::call_constraints::Problem {
                    call: Some(nested.call),
                    owner: nested.owner,
                    declared_bounds: nested.declared_bounds.clone(),
                    pairs: nested.pairs.clone(),
                    return_target: Some((nested.ret, target_ty)),
                    recorded: nested.recorded.clone(),
                    exact: nested.exact.clone(),
                    mode: vlie_inference_constraints::CompletionMode::Kotlin(
                        vlie_inference_constraints::KotlinCompletionMode::Full,
                    ),
                    exceptions: Default::default(),
                },
                &nested.joined,
                vlie_inference_overload_applicability::call_constraints::Retry::Never,
            );
            if sol.inconsistent || sol.unsettled {
                continue;
            }
            if sol.types.iter().all(Option::is_some) {
                let resolved: Vec<Type<'db>> = sol.types.iter().filter_map(|t| *t).collect();
                let final_ret = substitute_type_params(ctx, nested.owner, nested.ret, &resolved);
                let final_ret = vlie_inference_constraints_kotlin::approximate_exit_captures(
                    ctx.db, ctx.view, final_ret,
                );
                let stored_types = resolved
                    .into_iter()
                    .map(|ty| {
                        vlie_inference_constraints_kotlin::approximate_exit_captures(
                            ctx.db, ctx.view, ty,
                        )
                    })
                    .collect();
                ctx.in_progress
                    .method_type_args
                    .insert(leaf_expr, (nested.owner, stored_types));
                ctx.in_progress
                    .expr_tys
                    .insert(leaf_expr, InferTy::Resolved(final_ret));
                solved_branch = true;
                completed |= leaf_expr == arg_expr;
            }
            crate::kotlin_call_postponed::record_nested::<Walk>(ctx, leaf_expr, &sol);
            ctx.nested_calls.remove(&leaf_expr);
        }
        if solved_branch && !ctx.nested_calls.contains_key(&arg_expr) {
            completed |= crate::kotlin_call_postponed::refresh_branch_expr(ctx, arg_expr);
        }
    }
    completed
}

/// Receiver information retained through call result attribution.
pub struct ResultReceiver<'a, 'db> {
    /// Explicit receiver expression, if the call has one.
    pub expr: Option<ExprId<'db>>,
    /// Receiver type as read by the body walk.
    pub inferred: &'a Option<InferTy<'db>>,
    /// Concrete receiver used for member substitution and erasure.
    pub resolved: Option<Type<'db>>,
}

/// Infer the result of the selected call, retaining its receiver and argument facts.
pub fn infer_call_result<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: &ResultReceiver<'_, 'db>,
    best: &ResolvedName<'db>,
    selected_candidate: Option<vlie_inference_context::state::Candidate<'db>>,
    applicability: vlie_inference_context::state::Applicability,
) -> InferTy<'db> {
    let ReceiverCall {
        expr_id,
        args,
        arg_tys,
        type_args,
        ..
    } = *call;
    let ResultReceiver {
        expr: receiver,
        inferred: receiver_ty,
        resolved: receiver_type,
    } = *receiver;
    let receiver_ty = receiver_ty.clone();
    let best = best.clone();
    let arg_tys = arg_tys.to_vec();
    // A member reached through a raw type returns the erasure of its declared
    // return type, a generic method erased whole so it infers nothing (JLS
    // 4.8). Otherwise a generic method tries type-parameter substitution and
    // solving before the plain (non-generic) return-type lookup.
    if let ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    } = &best
        && vlie_inference_invocation_checks::invocation_checks::is_erased_by_raw_type(
            ctx,
            &best,
            receiver.is_none(),
            receiver_type,
        )
        && let Some(ret) =
            vlie_inference_candidate_preparation::candidate_diagnostics::erased_member_return(
                ctx,
                *owner,
                *member_index,
            )
    {
        if let Some(recv_ty) = receiver_ty.clone() {
            maybe_emit_selected_receiver_coercion(ctx, expr_id, &recv_ty, &best, None);
        }
        return InferTy::Resolved(ret);
    }
    // A generic method or top-level function, whatever declares it, is
    // inferred from its candidate: an unqualified call reaches the declaring
    // class's type variables through the enclosing class's own
    // parameterization (JLS 15.12.1), a qualified one through its receiver.
    let site = match receiver_ty.as_ref() {
        Some(InferTy::Resolved(t)) if is_extension_function(ctx, &best) => {
            Reached::on_value(ctx, expr_id, &best, *t).site(ctx)
        }
        Some(InferTy::Resolved(t)) => vlie_inference_context::state::Site::Receiver(
            vlie_inference_context::state::Receiver::written(*t),
        ),
        None if receiver.is_none() => vlie_inference_context::state::Site::ImplicitSelf,
        _ => vlie_inference_context::state::Site::Declared,
    };
    let candidate = selected_candidate
        .or_else(|| vlie_inference_context::state::Candidate::of(ctx, &best, site))
        .map(|mut candidate| {
            candidate.called_on = receiver_type;
            candidate
        });
    let arg_tys = match &candidate {
        Some(candidate) => vlie_inference_call_selection::unstable_smartcast::settle_arguments::<
            Walk,
        >(ctx, expr_id, candidate, args, &arg_tys),
        None => arg_tys,
    };
    match candidate.as_ref().and_then(|candidate| candidate.dispatch) {
        Some(dispatch) => ctx.in_progress.dispatch_receivers.insert(expr_id, dispatch),
        None => ctx.in_progress.dispatch_receivers.remove(&expr_id),
    };
    if let Some(candidate) = &candidate
        && let Some(generic_result) = resolve_generic_method::<Walk>(
            ctx,
            expr_id,
            candidate,
            &arg_tys,
            args,
            type_args,
            applicability,
        )
    {
        record_builder_bounds(ctx, expr_id, candidate, &arg_tys, args);
        if let Some(recv_ty) = receiver_ty {
            maybe_emit_selected_receiver_coercion(ctx, expr_id, &recv_ty, &best, Some(candidate));
        }
        return generic_result;
    }
    if let Some(candidate) = &candidate {
        if !vlie_inference_context::utils::is_java(ctx) {
            record_kotlin_invocation_facts(ctx, expr_id, candidate, args, None, None);
            finalize_nested_kotlin_args_against_params::<Walk>(
                ctx,
                &candidate.params,
                candidate.varargs,
                args,
            );
            vlie_inference_expression_disambiguation::callable_ref_mod::finalize_callable_ref_args::<
                Walk,
            >(ctx, &candidate.params, candidate.varargs, args);
        }
        record_builder_bounds(ctx, expr_id, candidate, &arg_tys, args);
        vlie_inference_nullability_kotlin::check_call_arguments_for_warning_mismatch(
            ctx,
            &candidate.params,
            candidate.varargs,
            args,
            &arg_tys,
        );
    }

    // The receiver type to substitute an inherited member's owner-class type
    // params against: the explicit receiver's own resolved type when there is
    // one, or `this`'s type for a bare call — see
    // `member_type_from_index_via_receiver`.
    let effective_receiver_ty = match &receiver_ty {
        Some(InferTy::Resolved(t)) => Some(*t),
        _ if receiver.is_none() => Some(match &best {
            ResolvedName::Member { owner, .. } => {
                vlie_inference_member_attribution::member_access_and_type_resolution::implicit_receiver_for_owner(ctx, *owner)
            }
            _ => vlie_inference_type_lookup::body_scope_type_lookup::enclosing_class_type_with_identity_args(ctx),
        }),
        _ => None,
    };
    let return_ty = match &best {
        // The receiver a member extension extends says nothing about the
        // class that declares it; the candidate's dispatch receiver does.
        _ if let Some(extension) = candidate
            .as_ref()
            .filter(|candidate| candidate.extended.is_some() && candidate.cls_subst.is_some()) =>
        {
            InferTy::Resolved(extension.result.read(ctx))
        }
        ResolvedName::Extension {
            receiver: owner,
            member_index,
        } if receiver_ty.is_none() && receiver.is_none() => {
            let extended = vlie_inference_member_attribution::member_access_and_type_resolution::implicit_receiver_for_owner(ctx, *owner);
            vlie_inference_candidate_preparation::value_member_lookup::member_type_on_extension_receiver(
                ctx,
                *owner,
                *member_index,
                extended,
            )
        }
        _ => resolve_call_return_type(ctx, &best, effective_receiver_ty),
    };

    if let Some(recv_ty) = receiver_ty {
        maybe_emit_selected_receiver_coercion(ctx, expr_id, &recv_ty, &best, candidate.as_ref());
    }

    return_ty
}

/// The local `binding` of a function type taking `params` and giving `ret`,
/// as the candidate of `call`. `None` when it doesn't accept the call's
/// arguments through Kotlin argument mapping and applicability.
fn local_candidate<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
    params: &[Type<'db>],
    ret: Type<'db>,
    call: &ReceiverCall<'_, 'db>,
) -> Option<vlie_inference_context::state::Candidate<'db>> {
    let declared = local_function_parameters(&ctx.bwsm, binding, params.len());
    let candidate = vlie_inference_context::state::Candidate {
        name: ResolvedName::Local(binding),
        method_name: ctx.bwsm.body.bindings[binding].name.clone(),
        type_params: None,
        params: params.to_vec(),
        kotlin_mapping: None,
        result: vlie_inference_context::state::CandidateResult::declared(ret),
        varargs: declared.iter().any(|p| p.is_vararg),
        polymorphic_signature: false,
        throws: Vec::new(),
        thrown: Vec::new(),
        accessible: true,
        is_abstract: false,
        cls_subst: None,
        type_arg_fit: vlie_inference_context::state::TypeArgFit::Fits,
        called_on: None,
        dispatch: None,
        extended: None,
    };
    let witnesses = vlie_inference_invocation_checks::invocation_checks::explicit_type_arg_types(
        ctx,
        call.type_args,
        ctx.expr_position(call.expr_id),
    );
    vlie_inference_call_selection::kotlin_call_selection::KotlinSelection::of_candidates::<Walk>(
        ctx,
        vec![candidate],
        call.expr_id,
        call.arg_tys,
        call.args,
        &witnesses,
    )
    .applicable_candidate()
    .cloned()
}

/// The local extension function or value of an extension-function type
/// `binding` as the candidate of `call`. `None` when it is neither or doesn't
/// accept the call's arguments.
pub fn local_extension<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
    call: &ReceiverCall<'_, 'db>,
    actual: Option<Type<'db>>,
) -> Option<vlie_inference_context::state::Candidate<'db>> {
    let Some(InferTy::Resolved(ty)) = ctx.binding_types.get(&binding) else {
        return None;
    };
    match ty.kind(ctx.db) {
        TypeKind::Function {
            receiver: Some(formal),
            params,
            ret,
            ..
        } => {
            let mut selected = local_candidate::<Walk>(ctx, binding, params, *ret, call)?;
            selected.extended = Some(*formal);
            selected.called_on = actual;
            Some(selected)
        }
        _ => None,
    }
}

/// The local function `binding` as the candidate of `call`, without the
/// receiver of an extension. `None` when it is no function or doesn't accept
/// the call's arguments.
pub(crate) fn local_function_candidate<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
    call: &ReceiverCall<'_, 'db>,
) -> Option<vlie_inference_context::state::Candidate<'db>> {
    let Some(InferTy::Resolved(ty)) = ctx.binding_types.get(&binding) else {
        return None;
    };
    match ty.kind(ctx.db) {
        TypeKind::Function { params, ret, .. } => {
            local_candidate::<Walk>(ctx, binding, params, *ret, call)
        }
        _ => None,
    }
}

/// How kotlinc reports the Kotlin access `expr` through `receiver` to `name`,
/// which declares no member of the name and which no extension in scope
/// takes. A receiver whose class or a supertype no source or library
/// declares has members that can't all be known, so its miss is reported
/// by name.
pub fn receiver_miss<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
    access: ReceiverAccess,
) -> ReceiverMiss<'db> {
    if !members_are_known(ctx, receiver) {
        return ReceiverMiss::Unresolved;
    }
    let scopes = &ctx.bwsm.scopes;
    let site = vlie_name_resolution::UseSite {
        imports: ctx.fim(),
        func: ctx.func,
        body: &ctx.bwsm,
        scope: scopes
            .expr_scopes
            .get(&expr)
            .copied()
            .unwrap_or(scopes.root),
    };
    let given = vlie_inference_candidate_mapping::extension_member_lookup::all_member_extensions(
        ctx, expr, name, access,
    );
    // Only a call can invoke a value; a property access reads no such one.
    let takes_values = matches!(access, ReceiverAccess::Call);
    let extensions = |accepts: &dyn Fn(&ResolvedName<'db>) -> bool| {
        let mut found = vlie_name_resolution::resolve_extension_in_written_scopes(
            ctx.db,
            &site,
            name,
            &ctx.resolution_facts(),
            &|candidate| {
                (is_extension_function(ctx, candidate)
                    || takes_values
                        && is_local_function_declaration(ctx, candidate)
                        && matches!(value_callee_type(ctx, expr, candidate), Some(InferTy::Resolved(ty))
                            if vlie_inference_type_attribution::function_value_shapes::is_receiver_function(ctx, ty)))
                    && accepts(candidate)
            },
        );
        if let ReceiverAccess::Property(use_site) = access {
            found.extend(
                vlie_name_resolution::resolve_extension_property_in_written_scopes(
                    ctx.db,
                    &site,
                    name,
                    use_site,
                    &ctx.resolution_facts(),
                    accepts,
                ),
            );
        }
        found.extend(given.iter().filter(|candidate| accepts(candidate)).cloned());
        found
    };
    // A platform source set sees the `expect` functions its `actual` ones
    // stand for, and kotlinc counts each pair as the `actual` alone.
    let platform = !extensions(&|candidate| {
        source_modifiers(ctx, candidate).contains(vlie_item_tree::Modifiers::ACTUAL)
    })
    .is_empty();
    let counts = |candidate: &ResolvedName<'db>| {
        !platform || !source_modifiers(ctx, candidate).contains(vlie_item_tree::Modifiers::EXPECT)
    };
    let mut nearest =
        vlie_inference_expression_disambiguation::member_extension_candidates::member_extensions(
            ctx,
            expr,
            name,
            &|candidate| counts(candidate),
        )
        .into_iter()
        .map(|candidate| candidate.name)
        .collect::<Vec<_>>();
    nearest.extend(extensions(&counts));
    // A receiver that is a type parameter is a class every value has until
    // its bounds are read, so kotlinc keeps such a default import.
    nearest.extend(vlie_name_resolution::resolve_extension_in_body(
        ctx.db,
        &site,
        name,
        &ctx.resolution_facts(),
        &|candidate| counts(candidate) && extends_its_type_parameter(ctx, candidate),
    ));
    let (additional, receiver_value) = if takes_values {
        additional_function_values::<Walk>(ctx, &site, expr, name)
    } else {
        (0, None)
    };
    let Some(one) = nearest.first().map(declaration) else {
        return match additional {
            0 => ReceiverMiss::Unresolved,
            1 => ReceiverMiss::WrongReceiver(receiver_value.map(ReceiverRecovery::FunctionValue)),
            _ => ReceiverMiss::NoneApplicable,
        };
    };
    // kotlinc gathers the candidates of every scope, so a scope past the
    // nearest one's single extension may hold another.
    if additional == 0
        && nearest.iter().all(|other| declaration(other) == one)
        && extensions(&|candidate| counts(candidate) && declaration(candidate) != one).is_empty()
    {
        let recovery = nearest
            .first()
            .filter(|_| takes_values)
            .map(|name| ReceiverRecovery::Extension(Reached::refused(ctx, expr, name)));
        ReceiverMiss::WrongReceiver(recovery)
    } else {
        ReceiverMiss::NoneApplicable
    }
}

/// Record a binding for every `Postponed` id found in `expected_ret` against
/// `actual_ret` — the *return-position* postponed-solving counterpart to
/// `type_selected_member`'s own receiver-position recording. Called
/// once a callback lambda argument's body finishes (`schedule_lambda`'s
/// Cases A/B, evaluated inline, and `infer_lambda_deferred`'s Case C), with
/// `expected_ret` the expected return type that was pushed for that lambda
/// (carrying the call's own still-unsolved type parameter as a `Postponed`
/// marker wherever it occurs) and `actual_ret` the lambda body's own
/// concretely-inferred return type. A plain wrapper around
/// `extract_postponed_bindings` (already structurally general enough —
/// nothing about it is receiver-specific) plus the fold into
/// PCLA constraint storage that call site already performs too. A Kotlin
/// `lambda` with an incomplete call among its results records nothing: each
/// result joins the enclosing call's constraint system, where the incomplete
/// call keeps its variables, and its type on its own is no bound.
pub fn record_lambda_return_postponed_bindings<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    expected_ret: Type<'db>,
    actual_ret: Type<'db>,
) {
    // A Java lambda or method reference typed only by its own shape, the
    // result of a lambda that returns a lambda, bounds no variable: javac
    // keeps it stuck on the variable until something else resolves the
    // variable (`DeferredAttr`, JLS 18.5.2.2), as
    // `reference_targets::refine_sam_return_type_arg` keeps it out of the slot.
    if vlie_inference_context::utils::is_java(ctx)
        && matches!(actual_ret.kind(ctx.db), TypeKind::Function { .. })
    {
        return;
    }
    if vlie_inference_call_selection::postponed_argument_facts::has_incomplete_result::<Walk>(
        ctx, lambda,
    ) {
        return;
    }
    let mut bindings = Vec::new();
    extract_postponed_bindings(ctx, expected_ret, actual_ret, &mut bindings);
    record_postponed_bindings(ctx, lambda, bindings);
}

/// Reports the call `call` of a value of the type `callee_ty` that no `invoke`
/// the body can access takes: K04002 where the class has one that takes the
/// arguments, or K06007 where nothing can invoke such a value.
pub fn report_refused_value<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    callee_ty: &InferTy<'db>,
) {
    if let InferTy::Resolved(value) = callee_ty
        && matches!(value.kind(ctx.db), TypeKind::Function { .. })
        && crate::function_value_dispatch::diagnose_function_value_arity::<Walk>(ctx, call, *value)
    {
        return;
    }
    if let InferTy::Resolved(value) = callee_ty
        && let Some((owner, member_index)) =
            crate::function_value_dispatch::inaccessible_invoke::<Walk>(ctx, call, *value)
    {
        vlie_inference_member_attribution::member_access_and_type_resolution::check_member_visible(
            ctx,
            owner,
            member_index,
            call.expr_id,
        );
    } else if value_not_invokable(ctx, call.expr_id, callee_ty) {
        report_function_expected(ctx, call.expr_id, call.method_name, callee_ty);
    }
}

/// The invocation type of a call to the generic method `candidate` (JLS
/// 18.5.2): its own type parameters inferred from the arguments, the
/// call's target and what a builder lambda's body recorded, or taken from
/// the call's explicit type arguments, which only have to meet their
/// declared bounds (JLS 15.12.2.1), and substituted into its result type.
/// Every origin of the method is inferred here alike, from the candidate
/// alone (ADR-0704). `None` when `candidate` isn't generic.
pub fn resolve_generic_method<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &vlie_inference_context::state::Candidate<'db>,
    arg_tys: &[InferTy<'db>],
    args: &[ExprId<'db>],
    // Explicit type-witness arguments from the call site itself
    // (`Either.<String, Integer> right(1)`), resolved against the *caller's*
    // imports — empty for an ordinary (inferred) generic call.
    call_type_args: &[vlie_item_tree::TypeRef],
    // What the call's diagnosis, when it ran first, found of its selection.
    applicability: vlie_inference_context::state::Applicability,
) -> Option<InferTy<'db>> {
    ctx.postponed_branch_results.remove(&expr_id);
    let own = candidate.type_params.as_ref()?;
    let tp_owner = own.owner;
    let param_types: Vec<Type<'db>> = candidate.params.clone();
    let ret_ty = candidate.result.read(ctx);
    // §18.1.3: each type parameter's declared bounds, with the callee's own
    // placeholders intact so an F-bounded parameter bounds itself.
    let declared_bounds: Vec<Vec<Type<'db>>> = own.bounds.clone();

    // JLS §15.12.2.1: explicit type arguments (`Foo.<String, Integer>bar(1)`)
    // are not inferred; they only have to satisfy their declared bounds.
    // Written at the call, so resolved against the caller's imports. A count
    // that does not match the method's type parameters is an arity mismatch,
    // diagnosed elsewhere, and falls through to ordinary inference.
    if call_type_args.len() == own.names.len()
        && (vlie_inference_context::utils::is_java(ctx)
            || !call_type_args
                .iter()
                .any(vlie_inference_receiver_lookup::overload_inputs::inferred_type_witness))
    {
        // Resolved through the scope the witness was written in, not the import
        // map alone (JLS §6.5.5.1): a member type of the enclosing class is
        // invisible to imports, and one of the enclosing *method's* own type
        // parameters (`TreeMap.<K, V> empty()` inside a `static <K, V>` method)
        // is not a type at all — either way an `Error` witness substitutes
        // straight into the return type.
        let at = ctx.expr_position(expr_id);
        let raw_witnesses: Vec<Type<'db>> = call_type_args
            .iter()
            .map(|tr| vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, tr, at))
            .collect();
        let callee_is_java = match &candidate.name {
            ResolvedName::Member { owner, .. }
            | ResolvedName::Extension {
                receiver: owner, ..
            } => owner_is_java(ctx, *owner),
            _ => false,
        };
        let witnesses = vlie_type_nullability_java::adapt_explicit_java_type_args(
            ctx.nullability_scope(),
            callee_is_java,
            &raw_witnesses,
        );
        let sol = vlie_inference_overload_applicability::call_constraints::solve(
            ctx,
            &vlie_inference_overload_applicability::call_constraints::Problem {
                call: None,
                owner: tp_owner,
                declared_bounds,
                pairs: Vec::new(),
                return_target: None,
                recorded: Vec::new(),
                exact: witnesses
                    .iter()
                    .enumerate()
                    .filter_map(|(i, t)| u16::try_from(i).ok().map(|idx| (idx, *t)))
                    .collect(),
                mode: if vlie_inference_context::utils::is_java(ctx) {
                    vlie_inference_constraints::CompletionMode::Full
                } else {
                    vlie_inference_constraints::CompletionMode::Kotlin(
                        vlie_inference_constraints::KotlinCompletionMode::Full,
                    )
                },
                exceptions: Default::default(),
            },
        );
        if let Some(ty) = finish_unsettled_generic_call(ctx, expr_id, tp_owner, ret_ty, &sol) {
            return Some(ty);
        }
        // With every type argument written, only the declared bounds can
        // contradict them, whichever variable a conflict surfaces on. A
        // Java call's selection already found so and made the method
        // inapplicable (`with_explicit_type_args`): the call is typed
        // through it only to recover, and its diagnosis reports it, J11011
        // for a lone candidate and J11002 among others.
        if sol.inconsistent {
            if !vlie_inference_context::utils::is_java(ctx) {
                report_inference_failure(ctx, expr_id, true);
            }
        } else {
            ctx.in_progress
                .method_type_args
                .insert(expr_id, (tp_owner, witnesses.clone()));
            let substituted_params: Vec<Type<'db>> = param_types
                .iter()
                .map(|p| substitute_type_params(ctx, tp_owner, *p, &witnesses))
                .collect();
            if !vlie_inference_context::utils::is_java(ctx) {
                let substituted_vararg = candidate_vararg_element(ctx, candidate)
                    .map(|elem| substitute_type_params(ctx, tp_owner, elem, &witnesses));
                record_kotlin_invocation_facts(
                    ctx,
                    expr_id,
                    candidate,
                    args,
                    Some(&substituted_params),
                    substituted_vararg,
                );
                finalize_nested_kotlin_args_against_params::<Walk>(
                    ctx,
                    &substituted_params,
                    candidate.varargs,
                    args,
                );
                vlie_inference_expression_disambiguation::callable_ref_mod::finalize_callable_ref_args::<
                    Walk,
                >(ctx, &substituted_params, candidate.varargs, args);
            }
            vlie_inference_nullability_kotlin::check_call_arguments_for_warning_mismatch(
                ctx,
                &substituted_params,
                candidate.varargs,
                args,
                arg_tys,
            );
        }
        return Some(InferTy::Resolved(substitute_type_params(
            ctx, tp_owner, ret_ty, &witnesses,
        )));
    }

    let is_vararg = candidate.varargs;
    let mut arg_concrete: Vec<Type<'db>> = arg_tys
        .iter()
        .map(|a| ctx.table.resolve_completely(a.clone(), None, ctx.db))
        .collect();
    // A Java invocation defers its poly arguments to its check phase
    // (ADR-0707).
    if vlie_inference_context::utils::is_java(ctx) {
        return crate::java_invocation_completion::infer_generic_invocation::<Walk>(
            ctx,
            expr_id,
            candidate,
            &arg_concrete,
            args,
            applicability,
        )
        .map(|inferred| inferred.ty);
    }
    // Each attribution owns its deferred diagnostics, including a retry of
    // a candidate whose attempted suspension could not retain its problem.
    ctx.kotlin_nested_no_information.remove(&expr_id);
    for (i, &arg) in args.iter().enumerate() {
        if let Some(formal) =
            vlie_inference_expression_disambiguation::callable_ref_mod::formal_for_arg(
                ctx,
                &param_types,
                is_vararg,
                i,
            )
            && let Some(actual) = arg_concrete.get_mut(i)
        {
            let fit =
                vlie_inference_expression_disambiguation::callable_ref_mod::check_against_target::<
                    Walk,
                >(ctx, arg, formal);
            *actual = fit.constraint_type(ctx, arg, formal, *actual);
            if let Some(adapted) = vlie_inference_expression_disambiguation::integer_literal::contextual_lambda_type(
                ctx, arg, formal, *actual,
            ) && vlie_inference_candidate_mapping::kotlin_call_priority::has_lambda_return_resolution(
                ctx,
                &candidate.name,
            ) {
                *actual = adapted;
            }
        }
    }
    type_literals_by_references(ctx, &param_types, args, arg_tys, &mut arg_concrete);
    let mut pairs = vlie_inference_overload_applicability::call_constraints::argument_pairs(
        ctx,
        &param_types,
        &arg_concrete,
        is_vararg,
    );
    let joined: Vec<_> = args
        .iter()
        .zip(&pairs)
        .enumerate()
        .filter_map(|(i, (&arg, &(formal, _)))| {
            vlie_inference_call_selection::postponed_argument_facts::joint_argument::<Walk>(
                ctx, arg, formal,
            )
            .map(|kind| vlie_inference_context::state::Joined { pair: i, kind })
        })
        .collect();
    let receiver = extension_constraint(ctx, candidate, expr_id);
    // A receiver of unknown type and an argument the candidate has no
    // parameter for have their own report, and kotlinc infers nothing from
    // the arguments of a call it can't map.
    let ill_formed = receiver.is_some_and(|(_, actual)| actual.has_error(ctx.db))
        || (!is_vararg && args.len() > param_types.len());
    pairs.extend(receiver);
    // The formals whose actual says something about them, be it that its own
    // type is in error. `null`, a function literal without a type of its own,
    // and a partially completed nested call joined into this solve say nothing
    // unreadable (joined calls participate directly in the constraint system).
    let is_clean_joined = |pair: usize| {
        joined.iter().any(|j| {
            j.pair == pair
                && !matches!(
                    &j.kind,
                    vlie_inference_context::state::JoinedKind::Call(nested)
                        if nested_call_has_error_arg(ctx, nested)
                )
        })
    };
    // A function literal's inputs can be unknown only because the call hasn't
    // given them yet. Any other value of a function type has them already.
    let is_literal = |pair: usize| {
        args.get(pair)
            .is_some_and(|&arg| matches!(ctx.bwsm.body.exprs[arg], Expr::Lambda { .. }))
    };
    let unread: Vec<Type<'db>> = pairs
        .iter()
        .enumerate()
        .filter(|(k, (_, actual))| {
            !is_clean_joined(*k)
                && match actual.kind(ctx.db) {
                    TypeKind::Never => false,
                    TypeKind::Function {
                        receiver, params, ..
                    } if is_literal(*k) => {
                        let input_has_error = receiver.is_some_and(|r| r.has_error(ctx.db))
                            || params.iter().any(|p| p.has_error(ctx.db));
                        let typed_lambda = args
                            .get(*k)
                            .is_some_and(|&arg| ctx.in_progress.expr_tys.get(arg).is_some());
                        (!actual.has_error(ctx.db) || (!input_has_error && typed_lambda))
                            && !type_contains_any_postponed(ctx, *actual)
                    }
                    // The variable of a builder lambda around the call, as
                    // for `fun <E> Sink<E>.sorted()` on the builder.
                    _ => true,
                }
        })
        .map(|(_, (formal, _))| *formal)
        .collect();
    // An argument of unknown type fits every overload, so it can't tell which
    // one the call means, and the chosen one's type parameters may not be the
    // ones the call has. A function literal's own type says nothing here.
    let has_unknown_argument = pairs.iter().enumerate().any(|(k, (_, actual))| {
        !is_clean_joined(k)
            && !(is_literal(k) && matches!(actual.kind(ctx.db), TypeKind::Function { .. }))
            && actual.has_error(ctx.db)
    });

    // A Kotlin function's declared return type can constrain the call through
    // this frame. The fallback return inference variable can leave the frame
    // unresolved. K10003 is checked only when there is no frame or when
    // nested completion supplies the necessary information.
    let delegate_target =
        vlie_inference_receiver_lookup::delegate_operator_contracts::return_constraint(
            ctx, expr_id, ret_ty,
        );
    let cast_target = ctx.kotlin_cast_targets.get(&expr_id).copied().filter(|_| {
        // FIR isFunctionForExpectTypeFromCastFeature: one own type parameter
        // returned directly, never used in a value or extension receiver
        // parameter. Explicit witnesses already instantiate the invocation.
        let is_result = matches!(ret_ty.kind(ctx.db), TypeKind::TypeParam { owner, index: 0 }
            if *owner == tp_owner);
        call_type_args.is_empty()
            && own.names.len() == 1
            && is_result
            && !param_types
                .iter()
                .any(|ty| ty.mentions_type_param(ctx.db, tp_owner, 0))
            && !candidate
                .extended
                .is_some_and(|ty| ty.mentions_type_param(ctx.db, tp_owner, 0))
            && !candidate.kotlin_mapping.as_ref().is_some_and(|mapping| {
                mapping.omitted_defaults != 0
                    || mapping
                        .vararg_element
                        .is_some_and(|ty| ty.mentions_type_param(ctx.db, tp_owner, 0))
            })
    });
    let has_expected_context = delegate_target.is_some()
        || cast_target.is_some()
        || matches!(ctx.expected(), Expected::Type(_));
    let return_target = delegate_target
        .or_else(|| cast_target.map(|expected| (ret_ty, expected)))
        .or_else(|| {
            ctx.current_expected()
                .cloned()
                .map(|expected| (ret_ty, ctx.table.resolve_completely(expected, None, ctx.db)))
        })
        .map(|(result, expected)| (result, ctx.pcla.substitute_fixed(ctx.db, expected)));
    let target = return_target.map(|(_, expected)| expected);

    // PCLA (`SPC-0580`, "Postponed atoms and nested poly expressions"): a type
    // parameter that a lambda argument declares in its receiver or return
    // position is also bounded from below by what that lambda's body recorded
    // — the calls made against a builder receiver, or the body's own return
    // type.
    let n = own.names.len();
    let mut recorded_bounds: Vec<(InferVarId, Bound<'db>)> = Vec::new();
    let mut builder_args: Vec<Vec<ExprId<'db>>> = Vec::with_capacity(n);
    for i in 0..n {
        let Ok(param_idx) = u16::try_from(i) else {
            builder_args.push(Vec::new());
            continue;
        };
        let builders = builder_lambda_args_for(ctx, param_idx, tp_owner, &param_types, args);
        let is_postponed = !builders.is_empty()
            || !return_position_lambda_args_for(ctx, param_idx, tp_owner, &param_types, args)
                .is_empty();
        if is_postponed {
            if ctx.kotlin_branch_results.contains(&expr_id)
                && ret_ty.mentions_type_param(ctx.db, tp_owner, param_idx)
            {
                ctx.postponed_branch_results.insert(expr_id);
            }
            if let Ok(pcla_idx) = u8::try_from(i) {
                let id = ctx.pcla.variable(expr_id, u16::from(pcla_idx));
                recorded_bounds.extend(ctx.pcla.bounds(id).map(|bound| (id, bound)));
            }
        }
        builder_args.push(builders);
    }

    recorded_bounds.extend(ctx.pcla.body_bounds(ctx, expr_id));
    let given: Vec<Type<'db>> = pairs
        .iter()
        .map(|(_, actual)| *actual)
        .chain(target)
        .collect();
    let args_interact_with_postponed = pairs.iter().any(|(formal, actual)| {
        type_contains_outer_postponed(ctx, *actual, expr_id)
            || type_contains_outer_postponed(ctx, *formal, expr_id)
    }) || recorded_bounds
        .iter()
        .any(|(_, bound)| type_contains_outer_postponed(ctx, bound.ty, expr_id));
    let target_interacts_with_postponed =
        target.is_some_and(|t| type_contains_outer_postponed(ctx, t, expr_id));
    let in_argument_position = (ctx.call_arguments.contains(&expr_id)
        || ctx.lambda_results.contains(&expr_id)
        || (ctx.kotlin_branch_results.contains(&expr_id)
            && matches!(ret_ty.kind(ctx.db), TypeKind::TypeParam { owner, .. } if *owner == tp_owner)))
        && !ctx.call_receivers.contains(&expr_id);
    let has_pending_callbacks = args
        .iter()
        .any(|&arg| is_callback_argument(ctx, arg) && ctx.in_progress.expr_tys.get(arg).is_none());
    let proper_target =
        target.is_some_and(|t| !t.has_error(ctx.db) && !type_contains_any_postponed(ctx, t));
    let kotlin_call_mode = if has_pending_callbacks && in_argument_position && !proper_target {
        vlie_inference_overload_applicability::call_constraints::KotlinCallMode::Partial
    } else if in_argument_position && !proper_target && !args_interact_with_postponed {
        // A target that is still open only through the enclosing call's own
        // variables leaves the argument to that call's constraint system.
        vlie_inference_overload_applicability::call_constraints::KotlinCallMode::AutoPartial
    } else if args_interact_with_postponed || target_interacts_with_postponed {
        vlie_inference_overload_applicability::call_constraints::KotlinCallMode::PclaPostponedCall
    } else {
        vlie_inference_overload_applicability::call_constraints::KotlinCallMode::Full
    };
    let exceptions = vlie_inference_overload_applicability::call_constraints::Exceptions {
        throws: candidate.throws.clone(),
        callbacks: vlie_inference_overload_applicability::call_constraints::callback_exceptions(
            ctx,
            &param_types,
            args,
        ),
    };
    let exact = if call_type_args.len() == own.names.len() {
        let at = ctx.expr_position(expr_id);
        let raw = vlie_inference_invocation_checks::invocation_checks::explicit_type_arg_types(
            ctx,
            call_type_args,
            at,
        );
        let callee_is_java =
            vlie_inference_candidate_preparation::kotlin_call_mapping::candidate_is_java(
                ctx,
                &candidate.name,
            );
        vlie_type_nullability_java::adapt_explicit_java_type_args(
            ctx.nullability_scope(),
            callee_is_java,
            &raw,
        )
        .into_iter()
        .enumerate()
        .filter(|(i, _)| {
            !vlie_inference_receiver_lookup::overload_inputs::inferred_type_witness(
                &call_type_args[*i],
            )
        })
        .filter_map(|(i, ty)| u16::try_from(i).ok().map(|idx| (idx, ty)))
        .collect()
    } else {
        Vec::new()
    };
    let mut problem = vlie_inference_overload_applicability::call_constraints::Problem {
        call: Some(expr_id),
        owner: tp_owner,
        declared_bounds,
        pairs,
        return_target,
        recorded: recorded_bounds,
        exact,
        mode: vlie_inference_constraints::CompletionMode::Kotlin(
            vlie_inference_constraints::KotlinCompletionMode::Full,
        ),
        exceptions,
    };
    let jointly_inferred = !joined.is_empty();
    let mut sol = vlie_inference_overload_applicability::call_constraints::solve_kotlin_call(
        ctx,
        &problem,
        &joined,
        ret_ty,
        kotlin_call_mode,
    );

    // K2 PCLA: when a postponed variable carries both forward lower/equal
    // bounds from builder calls (e.g., `add(1)` -> `Int <: E`) and reverse
    // upper bounds from inner expected-type statements (e.g.,
    // `val s: CharSequence = get(0)` -> `E <: CharSequence`) that contradict,
    // settle from the forward bounds (`E := Int`) and let the deferred
    // inner-statement assignability check report `K08001` at `get(0)`.
    if sol.inconsistent
        && !sol.completed_partially
        && problem
            .recorded
            .iter()
            .any(|(_, bound)| bound.kind == BoundKind::Upper)
        && problem
            .recorded
            .iter()
            .any(|(_, bound)| bound.kind != BoundKind::Upper)
    {
        let recorded = problem.recorded.clone();
        problem.recorded.retain(|(_, bound)| {
            bound.kind != BoundKind::Upper || bound.source.is_from_declared_bound()
        });
        let retry = vlie_inference_overload_applicability::call_constraints::solve_kotlin_call(
            ctx,
            &problem,
            &joined,
            ret_ty,
            kotlin_call_mode,
        );
        if retry.inconsistent {
            problem.recorded = recorded;
        } else {
            sol = retry;
        }
    }
    if let Some(ty) = finish_unsettled_generic_call(ctx, expr_id, tp_owner, ret_ty, &sol) {
        return Some(ty);
    }
    if sol.completed_partially {
        if !sol.inconsistent {
            // Preserve the selected declaration and its mapped parameter
            // types while the invocation waits on an enclosing candidate.
            // Its joint completion will publish the instantiation; lowering
            // substitutes that final solution into these declaration facts.
            if !ctx.in_progress.reported_calls.contains(&expr_id) {
                record_kotlin_invocation_facts(ctx, expr_id, candidate, args, None, None);
                if let Some(fact) = ctx.kotlin_invocations.get_mut(&expr_id) {
                    fact.awaits_completion = true;
                }
            }
            let exact: Vec<(u16, Type<'db>)> = sol
                .types
                .iter()
                .enumerate()
                .filter_map(|(i, ty)| Some((u16::try_from(i).ok()?, (*ty)?)))
                .collect();
            ctx.nested_calls.insert(
                expr_id,
                vlie_inference_context::state::NestedCall {
                    call: expr_id,
                    owner: tp_owner,
                    declared_bounds: problem.declared_bounds.clone(),
                    pairs: problem.pairs.clone(),
                    joined: joined.clone(),
                    ret: ret_ty,
                    throws: Vec::new(),
                    exact,
                    recorded: problem.recorded.clone(),
                    pending: args
                        .iter()
                        .enumerate()
                        .filter_map(|(i, &arg)| {
                            (is_callback_argument(ctx, arg)
                                && ctx.in_progress.expr_tys.get(arg).is_none())
                            .then_some((i, arg))
                        })
                        .collect(),
                },
            );
        } else {
            ctx.nested_calls.remove(&expr_id);
        }
    } else {
        if !sol.inconsistent {
            crate::kotlin_call_postponed::record_nested::<Walk>(ctx, expr_id, &sol);
        } else {
            for (nested_expr, solved_nested) in &sol.nested {
                if let Some(missing) = ctx.kotlin_nested_no_information.get_mut(nested_expr) {
                    missing.retain(|(i, _)| solved_nested.get(*i).is_none_or(Option::is_none));
                    if missing.is_empty() {
                        ctx.kotlin_nested_no_information.remove(nested_expr);
                    }
                }
            }
        }
        ctx.nested_calls.remove(&expr_id);
    }
    let mut solved = sol.types_or_error(ctx.db);
    vlie_inference_receiver_lookup::nullable_inference::widen_to_type_variables(
        ctx,
        own,
        ret_ty,
        &given,
        &mut solved,
    );

    // The metadata signature supplies declaration constraints. A JVM-only
    // signature or an incomplete library signature whose types failed to load
    // does not establish a complete Kotlin inference problem, and neither does
    // an ill-formed call. Keep the solution for recovery; only complete
    // problems reach the inference diagnostics below. Both source and complete
    // library builders (`buildList`, `buildMap`, `sequence`, etc.) use the
    // body-attribution path, except an annotated callback, which is typed as
    // an ordinary argument before the candidate's type parameters are known.
    let incomplete_library_signature = candidate.declared_in_class_file(ctx)
        && (param_types.iter().any(|p| p.has_error(ctx.db))
            || ret_ty.has_error(ctx.db)
            || problem
                .declared_bounds
                .iter()
                .flatten()
                .any(|b| b.has_error(ctx.db)));
    let annotated_callback = args.iter().any(|&arg| {
        ctx.bwsm
            .body
            .unannotated(arg)
            .is_some_and(|value| value != arg && is_callback_argument(ctx, value))
    });
    // A call that no candidate takes has its own report, and this candidate
    // only gives it a type.
    let reported = ctx.in_progress.reported_calls.contains(&expr_id);
    if !reported
        && !ill_formed
        && !sol.inconsistent
        && !sol.target_contradicted
        && !candidate.has_erased_generic_signature(ctx)
        && !incomplete_library_signature
        && !annotated_callback
    {
        if matches!(
            kotlin_call_mode,
            vlie_inference_overload_applicability::call_constraints::KotlinCallMode::PclaPostponedCall
        ) {
            ctx.pcla
                .commit_candidate(ctx.db, expr_id, args, solved.len(), &sol.pcla_bounds);
            for (index, ty) in solved.iter_mut().enumerate() {
                let Ok(index) = u8::try_from(index) else {
                    continue;
                };
                let id = ctx.pcla.variable(expr_id, u16::from(index));
                if !sol.informed[usize::from(index)]
                    || ty.has_error(ctx.db)
                    || ctx.pcla.related_to_other_call(ctx.db, id)
                {
                    *ty = Type::new(
                        ctx.db,
                        TypeKind::InferVar {
                            id,
                            flavour: InferVarFlavour::BuilderReceiver,
                        },
                        Nullability::NotNull,
                    );
                }
            }
        } else if !sol.completed_partially {
            ctx.pcla.complete(&sol.pcla_substitutions);
        }
    }

    if candidate.has_erased_generic_signature(ctx)
        || incomplete_library_signature
        || annotated_callback
        || ill_formed
        || reported
    {
        if !sol.inconsistent && !sol.completed_partially {
            let stored_solved: Vec<Type<'db>> = solved
                .iter()
                .map(|&t| {
                    vlie_inference_constraints_kotlin::approximate_exit_captures(
                        ctx.db, ctx.view, t,
                    )
                })
                .collect();
            ctx.in_progress
                .method_type_args
                .insert(expr_id, (tp_owner, stored_solved));
            let substituted_params: Vec<Type<'db>> = param_types
                .iter()
                .map(|p| {
                    let sub = substitute_type_params(ctx, tp_owner, *p, &solved);
                    vlie_inference_constraints_kotlin::approximate_exit_captures(
                        ctx.db, ctx.view, sub,
                    )
                })
                .collect();
            vlie_inference_expression_disambiguation::callable_ref_mod::finalize_callable_ref_args::<
                Walk,
            >(ctx, &substituted_params, candidate.varargs, args);
        }
        return Some(InferTy::Resolved(substitute_kotlin_result_type(
            ctx, expr_id, tp_owner, ret_ty, &solved, &sol,
        )));
    }

    if !has_expected_context
        || jointly_inferred
        || sol.completed_partially
        || ctx.pcla.committed(expr_id)
    {
        for (i, tp_name) in own.names.iter().enumerate() {
            if sol.informed[i] {
                continue;
            }
            // K10003: neither the arguments, the target nor a lambda body say
            // anything. K2 reports it and gives the variable the error type.
            // A receiver, an argument or a use of a builder's receiver that
            // names the variable and still gives no bound says something
            // inference doesn't read, a callable reference's type for one:
            // the variable is then unknown, not unconstrained.
            if ctx.pcla.committed(expr_id) {
                ctx.kotlin_nested_no_information
                    .entry(expr_id)
                    .or_default()
                    .push((i, tp_name.clone()));
            } else {
                let param_idx = u16::try_from(i).ok();
                let builders = builder_args.get(i).map_or(&[][..], Vec::as_slice);
                let is_constrained = has_unknown_argument
                    || param_idx.is_some_and(|idx| {
                        unread
                            .iter()
                            .any(|formal| formal.mentions_type_param(ctx.db, tp_owner, idx))
                            || (matches!(
                                kotlin_call_mode,
                                vlie_inference_overload_applicability::call_constraints::KotlinCallMode::PclaPostponedCall
                            ) && problem.pairs.iter().any(|(formal, actual)| {
                                type_contains_any_postponed(ctx, *actual)
                                    && formal.mentions_type_param(ctx.db, tp_owner, idx)
                            }))
                    })
                    || u8::try_from(i).ok().is_some_and(|idx| {
                        !postponed_uses(ctx, ctx.pcla.variable(expr_id, u16::from(idx)), builders)
                            .is_empty()
                    })
                    || uses_receiver_out_of_sight(ctx, builders);
                if !is_constrained {
                    if sol.completed_partially
                        || !has_expected_context && ctx.kotlin_branch_results.contains(&expr_id)
                    {
                        ctx.kotlin_nested_no_information
                            .entry(expr_id)
                            .or_default()
                            .push((i, tp_name.clone()));
                    } else if !has_expected_context
                        || (jointly_inferred
                            && param_idx.is_none_or(|idx| {
                                !ret_ty.mentions_type_param(ctx.db, tp_owner, idx)
                            }))
                    {
                        detect_no_information_for_type_param(ctx, expr_id, tp_name.as_str());
                    }
                }
                // A solution that is unknown in part keeps what it knows,
                // which another branch can complete.
                if !has_expected_context && !solved[i].has_error(ctx.db) {
                    solved[i] = Type::new_error(ctx.db);
                }
            }
        }
    }

    // K10004 and K10005. An argument that is itself still unresolved could be
    // what the contradiction is really about, so a call carrying one reports
    // nothing (invariant 1). A partially completed nested call joined through
    // `ctx.nested_calls` is NOT unresolved unless one of its own arguments is.
    if sol.inconsistent {
        let has_unresolved_arg = arg_concrete.iter().enumerate().any(|(k, a)| {
            if let Some(j) = joined.iter().find(|j| j.pair == k) {
                matches!(&j.kind, vlie_inference_context::state::JoinedKind::Call(nested)
                    if nested_call_has_error_arg(ctx, nested))
            } else {
                a.has_error(ctx.db) || type_contains_outer_postponed(ctx, *a, expr_id)
            }
        });
        if !has_unresolved_arg {
            if !sol.violates_declared_bound && has_inferred_argument(ctx, expr_id, &joined) {
                // Reported at the unjoined inferred argument.
            } else if sol.violates_declared_bound && !sol.declared_bound_violations.is_empty() {
                for _ in &sol.declared_bound_violations {
                    report_inference_failure(ctx, expr_id, true);
                }
            } else {
                report_inference_failure(ctx, expr_id, sol.violates_declared_bound);
            }
        }
    }
    // A call in an argument position whose target isn't known yet may still
    // have its type arguments widened by the enclosing call, so only a call
    // inferred whole records them.
    if !sol.inconsistent && !sol.completed_partially {
        let stored_solved: Vec<Type<'db>> = solved
            .iter()
            .map(|&t| {
                vlie_inference_constraints_kotlin::approximate_exit_captures(ctx.db, ctx.view, t)
            })
            .collect();
        ctx.in_progress
            .method_type_args
            .insert(expr_id, (tp_owner, stored_solved));
        let substituted_params: Vec<Type<'db>> = param_types
            .iter()
            .map(|p| {
                let sub = substitute_type_params(ctx, tp_owner, *p, &solved);
                vlie_inference_constraints_kotlin::approximate_exit_captures(ctx.db, ctx.view, sub)
            })
            .collect();
        let substituted_vararg = candidate_vararg_element(ctx, candidate)
            .map(|elem| substitute_type_params(ctx, tp_owner, elem, &solved));
        record_kotlin_invocation_facts(
            ctx,
            expr_id,
            candidate,
            args,
            Some(&substituted_params),
            substituted_vararg,
        );
        for ((&expected, &actual), &arg_expr) in substituted_params
            .iter()
            .zip(arg_concrete.iter())
            .zip(args.iter())
        {
            let check = (!is_callback_argument(ctx, arg_expr)).then_some(
                vlie_inference_context::context::DeferredAssignabilityKind::Argument(expr_id),
            );
            record_postponed_from_expected(ctx, arg_expr, actual, expected, check);
        }
        if !ctx.pcla.committed(expr_id) {
            replay_postponed_assignability(ctx, expr_id, &solved);
        }
        vlie_inference_expression_disambiguation::callable_ref_mod::finalize_callable_ref_args::<
            Walk,
        >(ctx, &substituted_params, candidate.varargs, args);
        vlie_inference_nullability_kotlin::check_call_arguments_for_warning_mismatch(
            ctx,
            &substituted_params,
            candidate.varargs,
            args,
            arg_tys,
        );
    }
    Some(InferTy::Resolved(substitute_kotlin_result_type(
        ctx, expr_id, tp_owner, ret_ty, &solved, &sol,
    )))
}

/// The type of the call `expr_id` that invokes `candidate`, a method of
/// the class `tid` it was looked up in through its receiver: the call's
/// resolution recorded, its access checked, and its result erased through
/// a raw `site`, inferred for a generic method, or as declared.
pub fn type_selected_member<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &vlie_inference_context::state::Candidate<'db>,
    arg_tys: &[InferTy<'db>],
    args: &[ExprId<'db>],
    call_type_args: &[vlie_item_tree::TypeRef],
    site: Option<Type<'db>>,
) -> Option<InferTy<'db>> {
    let ResolvedName::Member {
        owner: tid,
        member_index,
    } = candidate.name
    else {
        return None;
    };
    record_call_resolution(ctx, expr_id, &candidate.name);
    // Java receiver selection already checked the member's access before
    // its diagnosis folded any access error into an overload error.
    let applicability = match ctx.receiver_selections.get(&expr_id) {
        Some(made) => made.diagnosis.applicability,
        None => {
            vlie_inference_member_attribution::member_access_and_type_resolution::check_member_visible(
                ctx,
                tid,
                member_index,
                expr_id,
            );
            vlie_inference_context::state::Applicability::Applies
        }
    };
    let arg_tys = &vlie_inference_call_selection::unstable_smartcast::settle_arguments::<Walk>(
        ctx, expr_id, candidate, args, arg_tys,
    );
    if let Some(ret) = erased_by_raw_site(ctx, tid, member_index, site) {
        return Some(InferTy::Resolved(ret));
    }
    if let Some(result) = resolve_generic_method::<Walk>(
        ctx,
        expr_id,
        candidate,
        arg_tys,
        args,
        call_type_args,
        applicability,
    ) {
        if !vlie_inference_context::utils::is_java(ctx) {
            record_builder_bounds(ctx, expr_id, candidate, arg_tys, args);
        }
        return Some(result);
    }
    if !vlie_inference_context::utils::is_java(ctx) {
        record_kotlin_invocation_facts(ctx, expr_id, candidate, args, None, None);
        finalize_nested_kotlin_args_against_params::<Walk>(
            ctx,
            &candidate.params,
            candidate.varargs,
            args,
        );
        vlie_inference_expression_disambiguation::callable_ref_mod::finalize_callable_ref_args::<
            Walk,
        >(ctx, &candidate.params, candidate.varargs, args);
    }
    record_builder_bounds(ctx, expr_id, candidate, arg_tys, args);
    vlie_inference_nullability_kotlin::check_call_arguments_for_warning_mismatch(
        ctx,
        &candidate.params,
        candidate.varargs,
        args,
        arg_tys,
    );
    Some(InferTy::Resolved(candidate.result.read(ctx)))
}

/// The type of `call` as a call of `function`, a local function or a value
/// of a function type, which takes its arguments: the function's result.
pub fn type_value_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    function: &vlie_inference_context::state::Candidate<'db>,
) -> InferTy<'db> {
    let arg_tys = vlie_inference_call_selection::unstable_smartcast::settle_arguments::<Walk>(
        ctx,
        call.expr_id,
        function,
        call.args,
        call.arg_tys,
    );
    if !vlie_inference_context::utils::is_java(ctx) {
        record_builder_bounds(ctx, call.expr_id, function, &arg_tys, call.args);
    }
    let result = function.result.read(ctx);
    if ctx.record_lowering_facts {
        let vararg_elem = candidate_vararg_element(ctx, function);
        record_kotlin_argument_facts(
            ctx,
            call.expr_id,
            function,
            call.args,
            &function.params,
            vararg_elem,
        );
        // A function value has a selected invoke signature even though
        // there is no declared member in Vlie's call-resolution table.
        // Its extension receiver is a parameter of FunctionN.invoke;
        // a real local extension function keeps its receiver separate.
        let local = is_local_function_declaration(ctx, &function.name);
        let function_type = function
            .called_on
            .filter(|ty| matches!(ty.kind(ctx.db), TypeKind::Function { .. }))
            .or_else(|| match declared_value_callee_type(ctx, &function.name) {
                Some(InferTy::Resolved(ty)) => Some(ty),
                _ => None,
            });
        let suspend = function_type
            .is_some_and(|ty| matches!(ty.kind(ctx.db), TypeKind::Function { suspend: true, .. }));
        let (receiver, params) = if local {
            // Argument mapping can drop defaulted parameters or expand a
            // vararg. The local declaration still owns the full signature.
            match function_type.map(|ty| ty.kind(ctx.db)) {
                Some(TypeKind::Function {
                    receiver, params, ..
                }) => (*receiver, params.to_vec()),
                _ => (function.extended, function.params.clone()),
            }
        } else {
            (
                None,
                function
                    .extended
                    .iter()
                    .chain(&function.params)
                    .copied()
                    .collect(),
            )
        };
        let signature = Type::new(
            ctx.db,
            TypeKind::Function {
                receiver,
                params: params.into_boxed_slice(),
                ret: result,
                suspend,
            },
            Nullability::Unknown,
        );
        ctx.intrinsic_signatures.insert(call.expr_id, signature);
    }
    InferTy::Resolved(result)
}

/// The type of the value that the bare call `expr_id` of `name` calls, when
/// the name is that of a value in scope and not of a declared function.
pub(crate) fn value_in_scope<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    name: &str,
) -> Option<InferTy<'db>> {
    let meaning = value_name_in_scope(ctx, expr_id, name);
    if let Some(callee) = &meaning
        && !matches!(callee, ResolvedName::Extension { .. })
        && let Some(value) = called_value_type::<Walk>(ctx, expr_id, callee)
    {
        return Some(value);
    }
    // A generic extension property is instantiated through the implicit
    // receiver before its value's invoke can supply callback targets. Reading
    // the member directly would leave its own type parameters unbound.
    let receivers =
        vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, expr_id);
    vlie_inference_candidate_mapping::property_invoke_candidates::competing_extension_property::<Walk>(
        ctx,
        expr_id,
        name,
        receivers,
        &[],
        false,
        &|value, _| crate::function_value_dispatch::applicable_so_far::<Walk>(ctx, expr_id, value),
    )
    .map(|property| InferTy::Resolved(property.ty))
    .or_else(|| {
        meaning
            .as_ref()
            .and_then(|callee| called_value_type::<Walk>(ctx, expr_id, callee))
    })
}
