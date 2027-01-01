// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks extension invocation applicability and attributes the selected call.

use std::cell::Cell;
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;

use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::Applicability;
use vlie_inference_context::state::Candidate;
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback;
use vlie_type_relations::SubtypeChecker;

use vlie_inference_candidate_mapping::extension_overload_mapping::takes_value;
/// The function a source file declares as `name`, with that file.
use vlie_inference_candidate_preparation::extension_candidate::candidate;

/// The first extension level with a function that accepts the supplied arguments,
/// or, if recovery is allowed, the nearest level with a compatible receiver.
/// A search that encountered no receiver-compatible declaration needs no
/// recovery lookup.
pub fn call_names<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
    fallback: ArityFallback,
) -> smallvec::SmallVec<[Reached<'db>; 1]> {
    call_names_with_applicability::<Walk>(ctx, call, receiver, fallback).0
}

/// The selected extension level and whether it is applicable rather than a
/// recovery level.
///
/// Every function value has a built-in `invoke`, so an extension `invoke`
/// takes part in its call only when it takes the value: kotlinc ranks a wrong
/// receiver below wrong arguments of the built-in one.
pub fn call_names_with_applicability<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
    fallback: ArityFallback,
) -> (smallvec::SmallVec<[Reached<'db>; 1]>, bool) {
    let calls_function = call.method_name == vlie_name_resolution::ConventionName::Invoke.as_str()
        && matches!(receiver.kind(ctx.db), TypeKind::Function { .. });
    // The call itself reports a receiver that can be null.
    let function_value = calls_function
        .then(|| Type::new(ctx.db, receiver.kind(ctx.db).clone(), Nullability::NotNull));
    let competes = |name: &Reached<'db>| {
        function_value.is_none_or(|value| {
            matches!(
                name.name,
                ResolvedName::Local(_) | ResolvedName::Captured { .. }
            ) || takes_value(ctx, name, value)
        })
    };
    let receiver_matched = Cell::new(false);
    let applies = |name: &Reached<'db>| {
        competes(name) && {
            receiver_matched.set(true);
            name_applies::<Walk>(ctx, call, receiver, name)
        }
    };
    let in_scope = |takes: &dyn Fn(&Reached<'db>) -> bool| {
        vlie_inference_expression_disambiguation::qualified_call_candidates::extensions_in_scope_matching(
            ctx,
            call.expr_id,
            call.method_name,
            receiver,
            takes,
        )
    };
    let mut names = if fallback == ArityFallback::OrdinaryOnly {
        in_scope(&|name| {
            applies(name)
                && !vlie_inference_candidate_mapping::kotlin_call_priority::has_low_priority(
                    ctx, name,
                )
        })
    } else {
        vlie_inference_candidate_mapping::kotlin_call_priority::by_priority(
            ctx, &applies, &in_scope,
        )
    };
    if names.is_empty() && fallback == ArityFallback::Allowed && receiver_matched.get() {
        if calls_function {
            // A mapped extension that fails argument typing outranks an
            // invoke with an argument mapping failure, even in an outer
            // scope. If none maps, the built-in invoke supplies recovery.
            let witnesses =
                vlie_inference_invocation_checks::invocation_checks::explicit_type_arg_types(
                    ctx,
                    call.type_args,
                    ctx.expr_position(call.expr_id),
                );
            let maps_arguments = |name: &Reached<'db>| {
                competes(name)
                    && candidate(ctx, call.expr_id, name).is_some_and(|mut candidate| {
                        candidate.called_on = Some(receiver);
                        KotlinSelection::of_candidates::<Walk>(
                            ctx,
                            vec![candidate],
                            call.expr_id,
                            call.arg_tys,
                            call.args,
                            &witnesses,
                        )
                        .has_mapped_candidate()
                    })
            };
            return (in_scope(&maps_arguments), false);
        }
        return (in_scope(&competes), false);
    }
    let local_function = |name: &Reached<'db>| {
        vlie_inference_receiver_lookup::call_site::is_local_function_declaration(ctx, name)
    };
    if names.iter().any(local_function) {
        names.retain(|name| local_function(name));
    }
    let applicable = !names.is_empty();
    (names, applicable)
}

/// Whether an extension in scope with ordinary priority takes the arguments
/// of `call` on a value of type `receiver`.
pub fn has_ordinary_extension<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
) -> bool {
    !call_names::<Walk>(ctx, call, receiver, ArityFallback::OrdinaryOnly).is_empty()
}

/// Check the argument applicability of an extension candidate whose receiver
/// has already been checked by the lexical lookup.
pub fn name_applies<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
    name: &Reached<'db>,
) -> bool {
    if vlie_inference_type_attribution::invocation_types::is_lexical_function_value(ctx, name) {
        return vlie_inference_candidate_preparation::candidate_preparation::value_callee_type(
            ctx,
            call.expr_id,
            name,
        )
        .is_some_and(|value| {
            crate::function_value_dispatch::extension_value_applies::<Walk>(
                ctx, call, &value, receiver,
            )
        });
    }
    if receiver.nullability(ctx.db) == Nullability::Nullable
        && !vlie_inference_flow_attribution::smart_cast_invalidation::extension_accepts_nullable_receiver(
            ctx,
            call.expr_id,
            name,
            receiver,
        )
    {
        return false;
    }
    if let ResolvedName::Local(binding) = name.name {
        return crate::call_result_completion::local_extension::<Walk>(
            ctx,
            binding,
            call,
            Some(receiver),
        )
        .is_some();
    }
    if let Some(mut candidate) = candidate(ctx, call.expr_id, name) {
        candidate.called_on = Some(receiver);
        return crate::bare_call_applicability::takes_arguments::<Walk>(ctx, call, candidate);
    }
    vlie_inference_candidate_preparation::candidate_preparation::value_callee_type(
        ctx,
        call.expr_id,
        name,
    )
    .is_some()
}

/// Whether a function takes `call` on a value of type `receiver` as it is: a
/// member of its type, or an extension in scope. Neither takes a value that
/// may be null unless it says so.
pub fn takes_receiver<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
) -> bool {
    let member = || {
        receiver.nullability(ctx.db) == Nullability::NotNull
            && vlie_inference_candidate_mapping::lambda_candidate_mapping::receiver_member_candidates(
                ctx,
                call.expr_id,
                receiver,
                call.method_name,
                call.args,
            )
            .into_iter()
            .any(|member| crate::bare_call_applicability::takes_arguments::<Walk>(ctx, call, member))
    };
    let function_takes = |ty: Type<'db>| match ty.kind(ctx.db) {
        TypeKind::Function {
            receiver: Some(formal),
            ..
        } => SubtypeChecker::with_rigid(
            ctx.db,
            ctx.view,
            vlie_inference_type_lookup::body_scope_type_lookup::rigid_type_param_owners(ctx)
                .clone(),
        )
        .is_subtype(receiver, *formal),
        _ => false,
    };
    let extension = |name: &Reached<'db>| match &name.name {
        ResolvedName::Local(binding) => match ctx.binding_types.get(binding) {
            Some(InferTy::Resolved(function)) => function_takes(*function),
            _ => false,
        },
        ResolvedName::Captured { owner, binding } => {
            match vlie_inference_type_attribution::class_facts::captured_local_type(
                ctx, *owner, *binding,
            ) {
                Some(InferTy::Resolved(function)) => function_takes(function),
                _ => false,
            }
        }
        _ => Candidate::extension_function(ctx, name, name.site(ctx)).is_some_and(|function| {
            vlie_inference_candidate_preparation::delegate_extension_probe::extension_probe(
                ctx, &function, receiver,
            )
            .is_some()
        }),
    };
    member()
        || call_names::<Walk>(ctx, call, receiver, ArityFallback::Refused)
            .iter()
            .any(extension)
}

/// The function that the Kotlin call `call` on a value of type `receiver`
/// means, as an extension in scope, with the call's type. `None` when no
/// extension of the name takes the value and the arguments.
pub fn type_extension_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receiver: Type<'db>,
    diagnose: bool,
) -> Option<(ResolvedName<'db>, InferTy<'db>)> {
    let names = call_names::<Walk>(ctx, call, receiver, ArityFallback::Refused);
    if let [name] = names.as_slice()
        && vlie_inference_type_attribution::invocation_types::is_lexical_function_value(ctx, name)
        && let Some(value) =
            vlie_inference_candidate_preparation::candidate_preparation::value_callee_type(
                ctx,
                call.expr_id,
                name,
            )
    {
        let result = crate::function_value_dispatch::extension_value_call::<Walk>(
            ctx,
            call,
            Some(&value),
            receiver,
            ArityFallback::Refused,
        )?;
        return Some((name.name.clone(), result));
    }
    if let [name] = &names[..]
        && let ResolvedName::Local(binding) = name.name
    {
        let function = crate::call_result_completion::local_extension::<Walk>(
            ctx,
            binding,
            call,
            Some(receiver),
        )?;
        return Some((
            name.name.clone(),
            crate::call_result_completion::type_value_call::<Walk>(ctx, call, &function),
        ));
    }
    let type_args = vlie_inference_invocation_checks::invocation_checks::explicit_type_arg_types(
        ctx,
        call.type_args,
        ctx.expr_position(call.expr_id),
    );
    let candidates = names
        .iter()
        .filter_map(|name| {
            let mut c = candidate(ctx, call.expr_id, name)?;
            c.called_on = Some(receiver);
            Some(c)
        })
        .collect();
    let selection = KotlinSelection::of_candidates::<Walk>(
        ctx,
        candidates,
        call.expr_id,
        call.arg_tys,
        call.args,
        &type_args,
    );
    let selected = selection.applicable_candidate()?;
    let function = selected.name.clone();
    if diagnose {
        vlie_inference_call_selection::kotlin_call_diagnostics::kotlin_overload_ambiguity(
            ctx,
            call.expr_id,
            call.method_name,
            &selection,
            call.arg_tys,
            Some(receiver),
        );
        vlie_inference_type_attribution::invocation_types::check_ambiguous_context_argument(
            ctx,
            call.expr_id,
            selection.context_parameters(&function),
        );
        vlie_inference_receiver_constraints::receiver_call_constraints::check_self_recursion(
            ctx,
            call.expr_id,
            &function,
        );
    }
    if let ResolvedName::Local(binding) = function {
        let selected = crate::call_result_completion::local_extension::<Walk>(
            ctx,
            binding,
            call,
            Some(receiver),
        )?;
        return Some((
            function,
            crate::call_result_completion::type_value_call::<Walk>(ctx, call, &selected),
        ));
    }

    if matches!(function, ResolvedName::Captured { .. }) {
        let result = crate::call_result_completion::type_value_call::<Walk>(ctx, call, selected);
        return Some((function, result));
    }

    let result = crate::call_result_completion::infer_call_result::<Walk>(
        ctx,
        call,
        &crate::call_result_completion::ResultReceiver {
            expr: None,
            inferred: &Some(InferTy::Resolved(receiver)),
            resolved: Some(receiver),
        },
        &function,
        Some(selected.clone()),
        Applicability::Applies,
    );
    Some((function, result))
}
