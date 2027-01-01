// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bare call priority.

use vlie_hir_queries::ExprId;
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_type_model::{InferTy, Type};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_candidate_mapping_kotlin::kotlin_call_priority::has_low_priority;
use vlie_inference_context::state::Candidate;
use vlie_inference_overload_applicability::receiver_reachability::Reached;

use vlie_inference_candidate_mapping_kotlin::bare_call_receiver_selection::Callees;
use vlie_inference_candidate_mapping_kotlin::bare_call_receiver_selection::Names;
use vlie_inference_candidate_mapping_kotlin::bare_call_receiver_selection::choose_receiver;
use vlie_inference_candidate_mapping_kotlin::bare_call_receiver_selection::declarations;
use vlie_inference_candidate_mapping_kotlin::bare_call_receiver_selection::fits_receiver;
use vlie_inference_candidate_mapping_kotlin::bare_call_receiver_selection::in_scope;
use vlie_inference_candidate_mapping_kotlin::bare_candidate_mapping::candidates_for_bare;
use vlie_inference_candidate_mapping_kotlin::bare_candidate_mapping::map_candidate_for_shape;
use vlie_inference_flow_attribution_kotlin::smart_cast_application::unmapped_value_can_invoke;
/// Declarations of one name in one layer.
use vlie_inference_invocation_java::bare_call_receiver_scope::receivers_before;

/// Of `found`, one layer's declarations, what the call `expr` of `name`
/// reads, or the extensions of a nearer implicit receiver. A declaration
/// `applies` takes with low priority is chosen only without an ordinary one.
pub fn choose_by_priority<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    found: Callees<'db>,
    applies: &dyn Fn(&Reached<'db>) -> bool,
) -> Callees<'db> {
    let ordinary = |name: &Reached<'db>| applies(name) && !has_low_priority(ctx, name);
    let has_ordinary = found.names.iter().any(ordinary);
    let applicable = found.applicable;
    let taken: &dyn Fn(&Reached<'db>) -> bool = if has_ordinary { &ordinary } else { applies };
    let chosen = Callees {
        applicable,
        ..choose_receiver(ctx, expr, found.names, taken)
    };
    nearer_extensions(ctx, expr, name, &chosen, &ordinary)
        .or_else(|| {
            (!has_ordinary)
                .then(|| nearer_extensions(ctx, expr, name, &chosen, applies))
                .flatten()
        })
        .unwrap_or(chosen)
}

/// The `invoke` operators the class of `value` has that the body can access and
/// that take the shape of `args`, the arguments of the call `expr` of the value.
pub fn invoke_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    value: Type<'db>,
    args: &[ExprId<'db>],
) -> Vec<Candidate<'db>> {
    vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, value)
        .into_iter()
        .map(|class| {
            let mut invokes = crate::callback_candidate_filtering::reachable_members(
                ctx,
                expr,
                class,
                ConventionName::Invoke.as_str(),
                args,
            );
            invokes.retain(|invoke| {
                vlie_inference_candidate_mapping_kotlin::method_reference_attribution::potentially_applicable(ctx, invoke, args)
            });
            invokes
        })
        .find(|candidates| !candidates.is_empty())
        .unwrap_or_default()
}

/// The ways the bare call `expr` with `args` can call the declaration
/// `declared` by the mapped shape of its arguments: the function or function
/// value it is, or the `invoke` of the class of the value it is.
pub fn mapped_candidates_by_shape<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    args: &[ExprId<'db>],
    declared: &Reached<'db>,
) -> Vec<Candidate<'db>> {
    let candidates: Vec<_> = candidates_for_bare(ctx, expr, declared)
        .into_iter()
        .filter_map(|c| map_candidate_for_shape(ctx, expr, args, c))
        .collect();
    if candidates.is_empty()
        && !vlie_inference_context::utils::is_java(ctx)
        && let Some(InferTy::Resolved(value)) =
            vlie_inference_flow_attribution_kotlin::smart_cast_application::called_value_type::<Walk>(
                ctx, expr, declared,
            )
    {
        return invoke_candidates(ctx, expr, value, args);
    }
    candidates
}

/// The extensions of `name` that one of the implicit receivers asked before
/// `chosen`, or any of them when the call can't invoke `chosen`, takes and
/// `applies` accepts, those of the innermost such receiver. A function
/// literal's receiver gives its member extensions, which `chosen`, a lookup
/// by name alone, never has: in
/// `fun List<String>.f(s: Scope) = with(s) { pick() }`, `pick` is a member of
/// `Scope` that extends the list.
pub fn nearer_extensions<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    chosen: &Callees<'db>,
    applies: &dyn Fn(&Reached<'db>) -> bool,
) -> Option<Callees<'db>> {
    let receivers = match chosen.extended {
        _ if !chosen.applicable => {
            vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, expr)
        }
        Some(extended) => {
            vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, expr)
                .into_iter()
                .take_while(|receiver| *receiver != extended)
                .collect()
        }
        None => receivers_before(ctx, expr, &declarations(&chosen.names)),
    };
    if receivers.is_empty() {
        return None;
    }
    let is_extension = |name: &Reached<'db>| {
        vlie_inference_type_attribution::invocation_types::is_extension_function(ctx, name)
    };
    let in_file = !in_scope(ctx, expr, name, &is_extension).is_empty();
    let given = !crate::member_extension_candidates::member_extensions(ctx, expr, name, &|_| true)
        .is_empty();
    if !in_file && !given {
        return None;
    }
    receivers.into_iter().find_map(|receiver| {
        let takes = |name: &Reached<'db>| {
            is_extension(name) && fits_receiver(ctx, name, receiver) && applies(name)
        };
        let mut names = Names::new();
        if given {
            names = crate::member_extension_candidates::member_extensions(ctx, expr, name, &takes);
        }
        if names.is_empty() && in_file {
            names = in_scope(ctx, expr, name, &takes);
        }
        (!names.is_empty()).then_some(Callees {
            names,
            extended: Some(receiver),
            applicable: true,
        })
    })
}

/// Nominal value can invoke.
pub fn nominal_value_can_invoke<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &ResolvedName<'db>,
) -> bool {
    (matches!(name, ResolvedName::Local(_) | ResolvedName::Captured { .. })
        || vlie_inference_candidate_mapping_kotlin::candidate_preparation::value_callee_type(
            ctx, expr, name,
        )
        .is_some())
        && !vlie_inference_receiver_lookup::call_site::is_local_function_declaration(ctx, name)
        && unmapped_value_can_invoke::<Walk>(ctx, expr, name)
}
