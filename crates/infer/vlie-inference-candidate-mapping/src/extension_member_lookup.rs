// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finds extension members and functions available through a receiver.

use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;

use vlie_hir_queries::ExprId;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_declaration_types::FieldScope;
use vlie_inference_context::state::Candidate;

use vlie_inference_candidate_preparation::member_property_receiver::member_property_for_use;
use vlie_inference_overload_applicability::receiver_reachability::Reached;
/// An extension binds bare `this` and `this@name` to its receiver, in its
/// body or, for a property, in its accessors'. In a member of a class the
/// extension's body declares, only the label reaches the receiver.
use vlie_inference_receiver_lookup::receiver_scope::member_classes;

/// Every member extension named `name` of the implicit receivers at `expr`
/// that the code can access: the functions, and for a property access the
/// properties too. A call resolves among those of the first class that has
/// one it takes; a call that none takes counts them all.
pub fn all_member_extensions<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    access: vlie_inference_receiver_lookup::call_site::ReceiverAccess,
) -> Vec<ResolvedName<'db>> {
    let mut found = Vec::new();
    for receiver in
        vlie_inference_receiver_lookup::lexical_receiver_tower::lexical_receivers(ctx, expr)
    {
        let sites: Vec<(Type<'db>, std::sync::Arc<[Type<'db>]>)> = member_classes(ctx, receiver.ty)
            .into_iter()
            .map(|site| {
                let supers = vlie_type_hierarchy::supertypes::parameterized_supertypes(
                    ctx.db, ctx.view, site,
                );
                (site, supers)
            })
            .collect();
        let functions = sites.iter().flat_map(|(site, supers)| {
            let site = *site;
            std::iter::once(site)
                .chain(vlie_inference_receiver_lookup::call_site::overriders_first(
                    ctx,
                    supers,
                    &|class| {
                        vlie_inference_receiver_lookup::call_site::declares_method_named(
                            ctx, class, name,
                        )
                    },
                ))
                .flat_map(move |declaring| {
                    declared_extension_functions(ctx, site, supers, declaring, name)
                        .into_iter()
                        .map(move |function| {
                            let signature =
                                Candidate::member_extension_function(ctx, &function, site);
                            (function, signature)
                        })
                })
        });
        found.extend(one_per_signature(ctx, functions));
        if let vlie_inference_receiver_lookup::call_site::ReceiverAccess::Property(use_site) =
            access
        {
            let properties = sites.iter().flat_map(|(site, supers)| {
                let site = *site;
                let extra_supers: &[Type<'db>] = match site.kind(ctx.db) {
                    TypeKind::Applied { base, .. }
                        if vlie_hir_queries::is_local_or_anonymous(ctx.db, *base) =>
                    {
                        supers
                    }
                    _ => &[],
                };
                std::iter::once(site)
                    .chain(extra_supers.iter().copied())
                    .flat_map(move |declaring| {
                        vlie_inference_member_attribution::extension_property_visibility::declared_by(
                            ctx, declaring, name, use_site,
                        )
                        .into_iter()
                        .map(move |property| {
                            let signature =
                                Candidate::extension_property(ctx, &property, Some(site));
                            (property, signature)
                        })
                    })
            });
            found.extend(one_per_signature(ctx, properties));
        }
    }
    found
}

/// The extension functions named `name` that `class` declares and the code
/// can access through `site_ty`, the class it is reached through (whose
/// parameterized supertypes are `supers`).
pub fn declared_extension_functions<'db>(
    ctx: &InferenceContext<'db>,
    site_ty: Type<'db>,
    supers: &[Type<'db>],
    class: Type<'db>,
    name: &str,
) -> Vec<ResolvedName<'db>> {
    let (TypeKind::Applied { base: site, .. }, TypeKind::Applied { base: owner, .. }) =
        (site_ty.kind(ctx.db), class.kind(ctx.db))
    else {
        return Vec::new();
    };
    let (site, owner) = (*site, *owner);
    vlie_inference_candidate_preparation::candidate_preparation::declared_methods_named(
        ctx, owner, name,
    )
    .into_iter()
    .filter(|&index| {
        !vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_member_hidden(
            ctx, site, owner, index,
        ) && !vlie_inference_type_attribution::invocation_types::replaced_by_delegation(
            ctx,
            site,
            supers,
            (owner, index),
        )
    })
    .map(|member_index| ResolvedName::Member {
        owner,
        member_index,
    })
    .filter(|function| {
        vlie_inference_type_attribution::invocation_types::is_extension_function(ctx, function)
            && vlie_name_resolution::is_kotlin_callable_available(ctx.db, function, ctx.file)
    })
    .collect()
}

/// The extension functions named `name` that `accepts` takes among the
/// members of a receiver of type `receiver`, those of the first of its
/// classes and supertypes with one.
pub fn extension_functions_of<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    name: &str,
    accepts: &dyn Fn(&Reached<'db>) -> bool,
) -> smallvec::SmallVec<[Reached<'db>; 1]> {
    let declared = |site: Type<'db>, supers: &[Type<'db>], class: Type<'db>| {
        declared_extension_functions(ctx, site, supers, class, name)
            .into_iter()
            .map(|function| Reached::through(ctx, function, receiver))
            .filter(|function| accepts(function))
            .collect::<smallvec::SmallVec<[_; 1]>>()
    };
    member_classes(ctx, receiver)
        .into_iter()
        .find_map(|class| {
            let supers =
                vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, class);
            std::iter::once(class)
                .chain(vlie_inference_receiver_lookup::call_site::overriders_first(
                    ctx,
                    &supers,
                    &|class| {
                        vlie_inference_receiver_lookup::call_site::declares_method_named(
                            ctx, class, name,
                        )
                    },
                ))
                .map(|declaring| declared(class, &supers, declaring))
                .find(|functions| !functions.is_empty())
        })
        .unwrap_or_default()
}

/// The property `name` a receiver of type `receiver` has, its own or an
/// inherited one, and its type there.
pub fn member_property<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    name: &str,
    scope: FieldScope,
) -> Option<(ResolvedName<'db>, Type<'db>)> {
    member_property_for_use(
        ctx,
        receiver,
        name,
        scope,
        vlie_declaration_index::KotlinApiUseSite::Read,
    )
}

/// The declarations of `members` without those an earlier one has the
/// signature of: a receiver's member scope holds one for an override and the
/// declaration it overrides, or for the same one of two bounds.
pub fn one_per_signature<'db>(
    ctx: &InferenceContext<'db>,
    members: impl Iterator<Item = (ResolvedName<'db>, Option<Candidate<'db>>)>,
) -> Vec<ResolvedName<'db>> {
    let mut met: Vec<(Candidate<'db>, Vec<Type<'db>>)> = Vec::new();
    let mut found = Vec::new();
    for (name, signature) in members {
        if let Some(candidate) = signature {
            let erased: Vec<Type<'db>> = candidate
                .params
                .iter()
                .map(|&param| {
                    vlie_inference_type_attribution::application_diagnostics::erasure(ctx, param)
                })
                .collect();
            let repeated = met.iter().any(|(other, params)| {
                vlie_inference_candidate_preparation::kotlin_receiver_members::same_override_parameters(
                    ctx,
                    (other, params),
                    (&candidate, &erased),
                )
            });
            if repeated {
                continue;
            }
            met.push((candidate, erased));
        }
        found.push(name);
    }
    found
}
