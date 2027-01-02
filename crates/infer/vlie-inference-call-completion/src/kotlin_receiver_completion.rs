// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Completes a Kotlin call selected through an explicit receiver.

use vlie_name_resolution::ResolvedName;
use vlie_type_model::InferTy;

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::Candidate;

/// One method of a Kotlin call through a receiver, as a member of the
/// receiver's type, with the enclosing type the supertype clause that
/// reaches its declaring class gives, which a result naming an enclosing
/// class's type parameter reads.
use vlie_inference_call_selection::kotlin_call_diagnostics::diagnose_kt_call_application;
use vlie_inference_call_selection::kotlin_call_diagnostics::diagnose_kt_nullability_arg_errors;
use vlie_inference_call_selection::kotlin_call_diagnostics::kotlin_overload_ambiguity;
use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_inference_candidate_mapping::kotlin_call_priority::has_low_priority;
use vlie_inference_candidate_preparation::kotlin_receiver_members::inherited_members;
use vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback;
use vlie_inference_receiver_lookup::kotlin_member_signatures::MemberRoot;
use vlie_inference_receiver_lookup::kotlin_member_signatures::is_super_call;

/// The type of the Kotlin call `lookup` through its receiver, selected once
/// among the members of the name the receiver's type has
/// ([`receiver_members`](vlie_inference_candidate_preparation::kotlin_receiver_members::receiver_members))
/// and typed as a member of the supertype that declares it. A call no member applies to takes, when `fallback` allows
/// it, the member recovery takes among those of the call's arity, else the
/// declared result of the first member of the name, a best-effort type for
/// a call nothing fits; `None` when it refuses.
pub fn type_receiver_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    lookup: &vlie_inference_invocation_checks::receiver_and_constructor_selection::SelectionLookup<
        '_,
        'db,
    >,
    fallback: ArityFallback,
) -> Option<InferTy<'db>> {
    type_receiver_call_among::<Walk>(ctx, std::slice::from_ref(lookup), fallback)
        .map(|(_, result)| result)
}

/// [`type_receiver_call`] through every class in `lookups`, one call's
/// lookups through a type parameter's bounds or an intersection's parts:
/// selected once among the members of all of them
/// ([`vlie_inference_candidate_mapping::kotlin_candidate_members::members_of_classes`]).
/// The result comes with the index of the lookup that reaches the selected
/// member.
pub fn type_receiver_call_among<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    lookups: &[vlie_inference_invocation_checks::receiver_and_constructor_selection::SelectionLookup<'_, 'db>],
    fallback: ArityFallback,
) -> Option<(usize, InferTy<'db>)> {
    let call = lookups.first()?.call;
    let roots: Vec<MemberRoot<'_, 'db>> = lookups
        .iter()
        .map(|lookup| MemberRoot {
            tid: lookup.tid,
            args: &lookup.receiver_args,
            written: lookup.written,
            supers: lookup.supers.iter().copied().collect(),
        })
        .collect();
    let mut members = inherited_members(
        ctx,
        &roots,
        call.method_name,
        is_super_call(ctx, call.expr_id),
    );
    members.retain(|(root, member)| {
        !lookups[*root].through_class_name
            || !matches!(
                member.candidate.name,
                ResolvedName::Member { owner, member_index }
                    if vlie_inference_type_attribution::member_type_projection::is_instance_member(ctx, owner, member_index)
                        || (owner != lookups[*root].tid
                            && ctx.type_decl(owner).kind(ctx.db).is_interface_like())
            )
    });
    if members.is_empty() {
        return None;
    }
    let witnesses = vlie_inference_invocation_checks::invocation_checks::explicit_type_arg_types(
        ctx,
        call.type_args,
        ctx.expr_position(call.expr_id),
    );
    let candidate_list: Vec<Candidate<'db>> = members
        .iter()
        .filter(|(root, member)| {
            fallback == ArityFallback::Allowed
                || (member.candidate.accessible
                    && !matches!(
                        &member.candidate.name,
                        ResolvedName::Member {
                            owner,
                            member_index
                        } if vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_member_hidden(
                            ctx,
                            lookups[*root].tid,
                            *owner,
                            *member_index
                        )
                    ))
        })
        .map(|(_, m)| m.candidate.clone())
        .collect();
    let selection = KotlinSelection::of_candidates::<Walk>(
        ctx,
        candidate_list,
        call.expr_id,
        call.arg_tys,
        call.args,
        &witnesses,
    );
    let chosen = match fallback {
        ArityFallback::Refused | ArityFallback::OrdinaryOnly => selection.applicable_candidate(),
        ArityFallback::Allowed => selection.typed_candidate(call.arg_tys.len()),
    };
    let any_incomplete_members = lookups.iter().any(|l| {
        vlie_inference_receiver_lookup::receiver_bounds::has_incomplete_members(ctx, l.site)
    });
    if fallback == ArityFallback::Allowed
        && selection.applicable_candidate().is_none()
        && vlie_inference_receiver_lookup::call_site::is_written_receiver_call(ctx, call.expr_id)
        && !any_incomplete_members
        && !lookups.iter().any(|l| {
            vlie_inference_candidate_preparation::mapped_member_projection::java_receiver(
                ctx,
                l.site,
                call.method_name,
            )
            .is_some()
        })
        && !diagnose_kt_nullability_arg_errors(ctx, &selection, call.args, call.arg_tys)
    {
        diagnose_kt_call_application::<Walk>(
            ctx,
            call.expr_id,
            call.method_name,
            &selection,
            call.args,
            call.arg_tys,
        );
    }
    // A low-priority member leaves the call to an ordinary extension.
    if fallback != ArityFallback::Allowed
        && chosen.is_some_and(|candidate| has_low_priority(ctx, &candidate.name))
        && (fallback == ArityFallback::OrdinaryOnly
            || lookups.iter().any(|l| {
                l.written.is_some_and(|receiver| {
                    !crate::extension_applicability::call_names::<Walk>(
                        ctx,
                        call,
                        receiver,
                        ArityFallback::OrdinaryOnly,
                    )
                    .is_empty()
                })
            }))
    {
        return None;
    }
    if is_super_call(ctx, call.expr_id) && !any_incomplete_members {
        // A successful unique overload is the actual callee. A failed
        // call can still name a declaration when only one could be selected.
        let selected = if selection.applicable_candidate().is_some() {
            selection
                .is_unique(ctx)
                .then(|| selection.applicable_candidate())
                .flatten()
        } else if fallback == ArityFallback::Allowed {
            let mut candidates = selection.candidates();
            let only = candidates.next();
            only.filter(|_| candidates.next().is_none())
        } else {
            None
        };
        if selected.is_some_and(|candidate| omits_argument_of_defaulted_super(ctx, call, candidate))
        {
            ctx.in_progress
                .super_calls_omitting_arguments
                .insert(call.expr_id);
        } else {
            ctx.in_progress
                .super_calls_omitting_arguments
                .remove(&call.expr_id);
        }
    }
    let Some(candidate) = chosen.cloned() else {
        return match fallback {
            ArityFallback::Refused | ArityFallback::OrdinaryOnly => {
                ctx.in_progress
                    .refused_call_candidates
                    .entry(call.expr_id)
                    .or_default()
                    .extend(
                        members
                            .iter()
                            .map(|(_, member)| member.candidate.name.clone()),
                    );
                None
            }
            ArityFallback::Allowed => {
                selection.record_navigation_candidates(
                    ctx,
                    call.expr_id,
                    members
                        .iter()
                        .map(|(_, member)| member.candidate.name.clone()),
                );
                let (root, member) = &members[0];
                if ctx.record_lowering_facts && members.len() == 1 {
                    let candidate = &member.candidate;
                    let vararg_element =
                        vlie_inference_receiver_lookup::call_site::candidate_vararg_element(
                            ctx, candidate,
                        );
                    vlie_inference_expression_disambiguation::qualified_call_candidates::record_kotlin_invocation_signature(
                        ctx, call.expr_id, candidate, &candidate.params, vararg_element,
                    );
                }
                Some((*root, InferTy::Resolved(member.candidate.result.read(ctx))))
            }
        };
    };
    let selected = members
        .iter()
        .find(|(_, m)| m.candidate.name == candidate.name);
    let root = selected.map_or(0, |(root, _)| *root);
    // An inner supertype carries the enclosing type the clause naming it
    // gives (`extends Out<Long>.A`), which a return type naming an
    // enclosing class's parameter reads.
    let outer = selected.and_then(|(_, m)| m.outer);
    let lookup = &lookups[root];
    if vlie_inference_receiver_lookup::call_site::is_written_receiver_call(ctx, call.expr_id)
        && !any_incomplete_members
    {
        kotlin_overload_ambiguity(
            ctx,
            call.expr_id,
            call.method_name,
            &selection,
            call.arg_tys,
            lookup.written,
        );
    }
    vlie_inference_type_attribution::invocation_types::check_ambiguous_context_argument(
        ctx,
        call.expr_id,
        selection.context_parameters(&candidate.name),
    );
    let result = crate::call_result_completion::type_selected_member::<Walk>(
        ctx,
        call.expr_id,
        &candidate,
        call.arg_tys,
        call.args,
        call.type_args,
        lookup.written,
    )?;
    selection.record_navigation_candidates(
        ctx,
        call.expr_id,
        members
            .iter()
            .map(|(_, member)| member.candidate.name.clone()),
    );
    let result = match result {
        InferTy::Resolved(t) => InferTy::Resolved(
            vlie_inference_context::context::substitute_enclosing(ctx.db, outer, t),
        ),
        result => result,
    };
    Some((root, result))
}

/// A super call cannot use a default-bearing declaration unless every
/// parameter receives an argument. Missing required arguments are reported
/// independently, and an empty vararg is also an omitted argument. Use the
/// same Kotlin argument mapper as overload selection, without choosing an
/// overload again by its arity.
fn omits_argument_of_defaulted_super<'db>(
    ctx: &InferenceContext<'db>,
    call: &vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall<'_, 'db>,
    candidate: &Candidate<'db>,
) -> bool {
    use vlie_inference_candidate_preparation::kotlin_call_mapping::{
        effective_kotlin_parameters, kt_candidate_params,
    };
    let inherited_defaults = vlie_salsa::resolve_target_versions(ctx.db, ctx.file)
        .kotlinc_has(vlie_core::KotlincChange::SuperCallInheritedDefault);
    let params = if inherited_defaults {
        effective_kotlin_parameters(ctx, &candidate.name).map(|(params, _)| params)
    } else {
        kt_candidate_params(ctx, &candidate.name).or_else(|| {
            vlie_inference_receiver_lookup::kotlin_member_signatures::classpath_parameters(
                ctx,
                &candidate.name,
            )
        })
    };
    let Some(params) = params else { return false };
    if !params.iter().any(|param| param.has_default) {
        return false;
    }
    let names = vlie_inference_receiver_lookup::call_site::call_arg_names(ctx, call.expr_id);
    let last = vlie_inference_receiver_lookup::call_site::last_argument_of(ctx, call.expr_id);
    let mut filled = vec![false; params.len()];
    for argument in vlie_item_tree::map_each_kotlin_argument(&params, call.args.len(), &names, last)
    {
        let Ok(slot) = argument else { return false };
        filled[slot.index()] = true;
    }
    filled.contains(&false)
}
