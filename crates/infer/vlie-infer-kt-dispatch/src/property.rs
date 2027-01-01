// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `property` in `vlie-infer-kt-dispatch`.

use vlie_hir::ExprId;
use vlie_resolve::ResolvedName;
use vlie_types::InferTy;

use vlie_infer_ctx::context::InferenceContext;
use vlie_infer_kt_call::java_property::JavaPropertyOps as _;

use vlie_infer_kt_call::extension_property::ImplicitProperty;

/// The property whose value or accessor the body under inference is.
use vlie_infer_kt_call::property::has_explicit_field;

/// The declared type of the variable or property a Kotlin assignment to
/// `target` writes, whatever a smart cast makes of it when read; an unknown
/// type for a target only its own typing finds. The target names what a read
/// at its place would, so a function literal's receiver comes before the
/// classes around the literal.
pub fn assigned_type<'db, Walk: vlie_infer_ctx::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    target: ExprId<'db>,
) -> InferTy<'db> {
    let hir = std::sync::Arc::clone(&ctx.bwsm);
    let declared = match &hir.body.exprs[target] {
        vlie_hir::Expr::LocalRef(binding) => ctx.binding_types.get(binding).cloned(),
        vlie_hir::Expr::Path(path) if path.segments.len() == 1 => {
            let name = &path.segments[0];
            let found = vlie_infer_kt_call::resolve::resolve_value_path(ctx, target, name);
            let nearer = match &found {
                candidate if vlie_infer_java_func::resolve::is_local_read(ctx, candidate) => None,
                ResolvedName::Error => {
                    vlie_infer_kt_call::extension_property::before::<Walk>(ctx, target, name, &[])
                }
                _ => vlie_infer_kt_call::extension_property::before::<Walk>(
                    ctx,
                    target,
                    name,
                    std::slice::from_ref(&found),
                ),
            };
            if let Some(nearer) = nearer {
                Some(InferTy::Resolved(match nearer {
                    ImplicitProperty::Declared(property, ty) => {
                        ctx.in_progress.path_resolutions.insert(target, property);
                        ty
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
                        vlie_infer_kt_call::resolve::member_type_from_index_via_receiver(
                            ctx,
                            *owner,
                            *member_index,
                            vlie_infer_java_call::resolve::implicit_receiver_for_property(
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
