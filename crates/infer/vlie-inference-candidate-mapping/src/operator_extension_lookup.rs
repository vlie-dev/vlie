// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Collects extension functions implementing the required operator convention.

use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_item_tree::Modifiers;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;
use vlie_type_model::{Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::{Candidate, Receiver, Site};

/// What an operator's call selects.
use vlie_inference_receiver_lookup::operator_candidate_shapes::is_kotlin_function;
use vlie_inference_receiver_lookup::operator_candidate_shapes::method_shape;

/// Whether a Kotlin operator can call the function `name`: a Kotlin one
/// declared `operator`, an override of such a function, which inherits the
/// modifier, or a Java method, which has no modifier to state it.
pub fn is_operator<'db>(ctx: &InferenceContext<'db>, name: &ResolvedName<'db>) -> bool {
    let Some((owner, member_index)) = vlie_inference_context::utils::called_member(ctx, name)
    else {
        if let Some((_, function)) = vlie_inference_context::utils::source_function(ctx, name) {
            return function.modifiers.contains(Modifiers::OPERATOR);
        }
        return matches!(name, ResolvedName::Local(_) | ResolvedName::Captured { .. });
    };
    let Some(modifiers) = ctx.method_modifiers(owner, member_index) else {
        return false;
    };
    modifiers.contains(Modifiers::OPERATOR)
        || !is_kotlin_function(ctx, owner, member_index)
        || (modifiers.contains(Modifiers::OVERRIDE) && overrides_operator(ctx, owner, member_index))
}

/// The operator function `name`, an extension found in scope, with its
/// receiver as the first parameter.
pub fn operator_extension<'db>(
    ctx: &InferenceContext<'db>,
    name: &vlie_inference_overload_applicability::receiver_reachability::Reached<'db>,
) -> Option<Candidate<'db>> {
    if !name.is_dispatched() {
        return Candidate::operator_function(ctx, name);
    }
    is_operator(ctx, name)
        .then(|| Candidate::extension_function(ctx, name, name.site(ctx)))
        .flatten()
}

/// Whether the method `member_index` of `owner` overrides one an operator can
/// call. A supertype that didn't resolve may declare it.
///
/// `parameterized_supertypes` already returns the transitive supertype closure
/// with cycle protection, so checking each ancestor's direct `operator`
/// modifier (or Java origin) without recursing avoids stack overflow on cyclic
/// hierarchies and exponential blowup on diamond hierarchies.
pub fn overrides_operator<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    let Some((name, arity)) = method_shape(ctx, owner, member_index) else {
        return false;
    };
    let site =
        vlie_inference_type_attribution::member_type_projection::identity_class_type(ctx, owner);
    if !vlie_inference_type_attribution::member_type_projection::supertypes_fully_resolved(
        ctx, site,
    ) {
        return true;
    }
    let sub_name = ResolvedName::Member {
        owner,
        member_index,
    };
    let sub_candidate = Candidate::of(ctx, &sub_name, Site::Receiver(Receiver::written(site)));
    let sub_erased: Option<Vec<Type<'db>>> = sub_candidate.as_ref().map(|candidate| {
        candidate
            .params
            .iter()
            .map(|&param| {
                vlie_inference_type_attribution::application_diagnostics::erasure(ctx, param)
            })
            .collect()
    });
    vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, site)
        .iter()
        .filter_map(|&sup_ty| match sup_ty.kind(ctx.db) {
            TypeKind::Applied { base, .. } if *base != owner => Some((sup_ty, *base)),
            _ => None,
        })
        .any(|(sup_ty, base)| {
            vlie_inference_candidate_preparation::candidate_preparation::declared_methods_named(ctx, base, &name)
                .into_iter()
                .any(|index| {
                    let is_direct_operator = ctx.method_modifiers(base, index).is_some_and(|m| {
                        m.contains(Modifiers::OPERATOR) || !is_kotlin_function(ctx, base, index)
                    });
                    if !is_direct_operator {
                        return false;
                    }
                    if !method_shape(ctx, base, index).is_some_and(|(_, other)| other == arity) {
                        return false;
                    }
                    let (Some(sub), Some(sub_params)) = (&sub_candidate, &sub_erased) else {
                        return true;
                    };
                    let sup_name = ResolvedName::Member {
                        owner: base,
                        member_index: index,
                    };
                    let sup_site = Site::Receiver(Receiver {
                        ty: sup_ty,
                        whole: site,
                        written: Some(site),
                    });
                    let Some(sup) = Candidate::of(ctx, &sup_name, sup_site) else {
                        return true;
                    };
                    let sup_params: Vec<Type<'db>> = sup
                        .params
                        .iter()
                        .map(|&param| {
                            vlie_inference_type_attribution::application_diagnostics::erasure(
                                ctx, param,
                            )
                        })
                        .collect();
                    vlie_inference_candidate_preparation::kotlin_receiver_members::same_override_parameters(
                        ctx,
                        (sub, sub_params),
                        (&sup, &sup_params),
                    )
                })
        })
}
