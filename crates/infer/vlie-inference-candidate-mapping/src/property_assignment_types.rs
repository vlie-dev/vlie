// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finds the type assigned through a field, setter or property.

use vlie_hir_queries::ExprId;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::InferTy;

use vlie_inference_candidate_preparation::java_property_lookup::JavaPropertyOps as _;
use vlie_inference_context::context::InferenceContext;

use vlie_inference_candidate_preparation::extension_property_lookup::ImplicitProperty;

/// The property whose value or accessor the body under inference is.
use crate::explicit_property_fields::has_explicit_field;

/// The declared type of the variable or property a Kotlin assignment to
/// `target` writes, whatever a smart cast makes of it when read; an unknown
/// type for a target only its own typing finds. The target uses its write
/// site's availability and lexical receiver scope, so a function literal's
/// receiver comes before the classes around the literal.
pub fn assigned_type<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    target: ExprId<'db>,
) -> InferTy<'db> {
    let hir = std::sync::Arc::clone(&ctx.bwsm);
    let declared = match &hir.body.exprs[target] {
        vlie_hir_queries::Expr::LocalRef(binding) => ctx.binding_types.get(binding).cloned(),
        vlie_hir_queries::Expr::Path(path) if path.segments.len() == 1 => {
            let name = &path.segments[0];
            let found =
                vlie_inference_candidate_preparation::value_member_lookup::resolve_value_path(
                    ctx, target, name,
                );
            let nearer =
                match &found {
                    candidate
                        if vlie_inference_type_lookup::body_scope_type_lookup::is_local_read(
                            ctx, candidate,
                        ) =>
                    {
                        None
                    }
                    ResolvedName::Error => {
                        vlie_inference_candidate_preparation::extension_property_lookup::before::<
                            Walk,
                        >(ctx, target, name, &[])
                    }
                    _ => vlie_inference_candidate_preparation::extension_property_lookup::before::<
                        Walk,
                    >(ctx, target, name, std::slice::from_ref(&found)),
                };
            if let Some(nearer) = nearer {
                Some(InferTy::Resolved(match nearer {
                    ImplicitProperty::Declared(property) => {
                        ctx.in_progress
                            .path_resolutions
                            .insert(target, property.resolved_name());
                        property.ty
                    }
                    ImplicitProperty::Extension(property) => {
                        ctx.in_progress
                            .path_resolutions
                            .insert(target, property.name);
                        property.ty
                    }
                    ImplicitProperty::Java(property) => property.ty(ctx),
                }))
            } else {
                let declared = match &found {
                    ResolvedName::Local(binding) => ctx.binding_types.get(binding).cloned(),
                    ResolvedName::Member {
                        owner,
                        member_index,
                    } if !has_explicit_field(ctx, *owner, *member_index) => Some(
                        vlie_inference_candidate_preparation::value_member_lookup::member_type_from_index_via_receiver(
                            ctx,
                            *owner,
                            *member_index,
                            vlie_inference_member_attribution::member_access_and_type_resolution::implicit_receiver_for_property(
                                ctx,
                                *owner,
                                *member_index,
                            ),
                        ),
                    ),
                    _ => None,
                };
                if !matches!(found, ResolvedName::Error) {
                    ctx.in_progress.path_resolutions.insert(target, found);
                }
                declared
            }
        }
        _ => None,
    };
    match declared {
        Some(InferTy::Resolved(ty)) if !ty.has_error(ctx.db) => InferTy::Resolved(ty),
        _ => ctx.table.fresh_var(),
    }
}
