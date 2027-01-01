// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bare candidate mapping.

use vlie_hir_queries::ExprId;
use vlie_inference_candidate_mapping_kotlin::function_value_candidate::CandidateFunctionValueOps as _;
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_candidate_mapping_kotlin::kotlin_call_priority::has_low_priority;
use vlie_inference_context::state::{Candidate, Site};
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_inference_receiver_lookup::lexical_receiver_tower::ScopedReceiver;

/// Declarations of one name in one layer.
use vlie_inference_candidate_mapping_kotlin::bare_call_receiver_selection::Names;
use vlie_inference_candidate_mapping_kotlin::bare_call_receiver_selection::candidate;
use vlie_inference_candidate_mapping_kotlin::bare_call_receiver_selection::fits_receiver;
use vlie_inference_candidate_mapping_kotlin::bare_call_receiver_selection::in_scope;
use vlie_inference_candidate_mapping_kotlin::bare_call_receiver_selection::is_receiver_supplied;

/// The shapes a bare call can invoke at a single declaration's level. An
/// extension-function value takes its receiver either from the implicit tower
/// or as its first written argument. A declared extension function only takes
/// the first form.
pub fn candidates_for_bare<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &Reached<'db>,
) -> Vec<Candidate<'db>> {
    let Some(InferTy::Resolved(ty)) =
        vlie_inference_candidate_mapping_kotlin::candidate_preparation::value_callee_type(
            ctx, expr, name,
        )
    else {
        return candidate(ctx, expr, name).into_iter().collect();
    };
    let ty = vlie_inference_receiver_lookup::callable_type::unwrap_callable_type(ctx.db, ty);
    let extends = matches!(
        ty.kind(ctx.db),
        TypeKind::Function {
            receiver: Some(_),
            ..
        }
    );
    if !extends {
        return candidate(ctx, expr, name).into_iter().collect();
    }
    let mut forms = function_value_forms(ctx, expr, name, ty);
    if vlie_inference_receiver_lookup::call_site::is_local_function_declaration(ctx, name) {
        forms.pop();
    }
    forms
}

/// Collect the remaining visible overloads after Kotlin call selection fails.
pub fn extend_navigation_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    name: &str,
    candidates: &mut Vec<ResolvedName<'db>>,
) {
    let mut seen: rustc_hash::FxHashSet<ResolvedName<'db>> = candidates.iter().cloned().collect();
    let receiver_type = receiver
        .map(|r| vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &ctx.expr_ty(r)));
    loop {
        ctx.db.unwind_if_revision_cancelled();
        let layer = in_scope(ctx, expr, name, &|candidate| {
            !seen.contains(&candidate.name)
                && Candidate::of(ctx, candidate, Site::ImplicitSelf).is_some()
                && match receiver_type {
                    Some(receiver) => {
                        vlie_inference_type_attribution::invocation_types::is_extension_function(
                            ctx, candidate,
                        ) && fits_receiver(ctx, candidate, receiver)
                    }
                    None => is_receiver_supplied(ctx, expr, candidate),
                }
        });
        if layer.is_empty() {
            break;
        }
        for reached in layer {
            if seen.insert(reached.name.clone()) {
                candidates.push(reached.name);
            }
        }
    }
}

/// The shapes in which a bare call can invoke the value `name` of the function
/// type `ty`. An extension function type takes its receiver from the implicit
/// tower, where one fits, or as the first written argument.
pub fn function_value_forms<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &ResolvedName<'db>,
    ty: Type<'db>,
) -> Vec<Candidate<'db>> {
    let ty = vlie_inference_receiver_lookup::callable_type::unwrap_callable_type(ctx.db, ty);
    let Some(written) = Candidate::function_value(ctx, name, ty) else {
        return Vec::new();
    };
    let mut forms = Vec::new();
    if let TypeKind::Function {
        receiver: Some(formal),
        ..
    } = ty.kind(ctx.db)
        && let Some(actual) =
            vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, expr)
                .into_iter()
                .find(|&actual| {
                    vlie_inference_functional::extension_receiver_match::receiver_accepts(
                        ctx, *formal, actual,
                    )
                })
    {
        let mut implicit = written.clone();
        implicit.params.remove(0);
        implicit.extended = Some(*formal);
        implicit.called_on = Some(actual);
        forms.push(implicit);
    }
    forms.push(written);
    forms
}

/// Keeps the functions among the declarations of one layer where it has any: a
/// function comes before the call of a value beside it.
pub fn functions_first<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    mut names: Names<'db>,
) -> Names<'db> {
    let is_function = |name: &Reached<'db>| {
        vlie_inference_receiver_lookup::call_site::is_local_function_declaration(ctx, name)
            || vlie_inference_candidate_mapping_kotlin::candidate_preparation::value_callee_type(
                ctx, expr, name,
            )
            .is_none()
    };
    if names.len() > 1 && names.iter().any(is_function) {
        names.retain(|name| is_function(name));
    }
    names
}

/// Whether a member that one of `receivers` has, or a declaration in scope
/// around `expr`, is called `name` and has low priority.
pub fn has_low_priority_callee<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receivers: &[ScopedReceiver<'db>],
) -> bool {
    let member = |class: Type<'db>| {
        let supers =
            vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, class);
        std::iter::once(class)
            .chain(supers.iter().copied())
            .filter_map(|class| match class.kind(ctx.db) {
                TypeKind::Applied { base, .. } => Some(*base),
                _ => None,
            })
            .any(|owner| {
                vlie_inference_candidate_mapping_kotlin::candidate_preparation::declared_methods_named(ctx, owner, name)
                    .into_iter()
                    .any(|member_index| {
                        let name = ResolvedName::Member {
                            owner,
                            member_index,
                        };
                        has_low_priority(ctx, &name)
                    })
            })
    };
    receivers
        .iter()
        .flat_map(|receiver| {
            vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, receiver.ty)
        })
        .any(member)
        || !receivers.is_empty()
            && !in_scope(ctx, expr, name, &|name| has_low_priority(ctx, name)).is_empty()
}

/// Projects `candidate`'s parameters into the order of `args` when the
/// call's parameter names, defaults, or `vararg` shape are known, returning
/// `None` when the call's arguments cannot bind to `candidate`.
pub fn map_candidate_for_shape<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    args: &[ExprId<'db>],
    mut candidate: Candidate<'db>,
) -> Option<Candidate<'db>> {
    if !vlie_inference_context::utils::is_java(ctx) {
        if !vlie_inference_candidate_mapping_kotlin::kotlin_call_mapping::apply_expected_argument_mapping(
            ctx,
            &mut candidate,
            call,
            args,
        ) {
            return None;
        }
        if candidate.kotlin_mapping.is_some() {
            return Some(candidate);
        }
    }
    candidate.takes_arity(args.len()).then_some(candidate)
}

/// A name with no structural candidate can still denote a nominal value
/// whose invoke operator is resolved by the value-call path. An `invoke` of
/// its own that doesn't take the call is no such operator: only one that isn't
/// known is.
///
/// An incomplete member closure cannot establish applicability in the
/// Kotlin scope tower. The value remains available in the recovery search.
pub fn unmapped_value_can_invoke<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &ResolvedName<'db>,
) -> bool {
    crate::receiver_call_candidates::called_value_type::<Walk>(ctx, expr, name).is_none_or(|ty| match ty {
        InferTy::Resolved(value) => {
            vlie_inference_functional::function_value_checks::may_have_unknown_invoke(ctx, value)
        }
        literal => !vlie_inference_candidate_mapping_kotlin::candidate_preparation::value_not_invokable(ctx, expr, &literal),
    })
}
