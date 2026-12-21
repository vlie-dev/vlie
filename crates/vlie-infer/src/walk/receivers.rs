// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin smart casts follow the receiver selected by name resolution.
//! A loop can ask about a write before the walk has typed its target.

use vlie_hir::{Expr, ExprId, ImplicitReceiverKind};
use vlie_resolve::ResolvedName;
use vlie_salsa::TypeId;
use vlie_types::{Type, TypeKind};

use crate::context::InferenceContext;
use crate::refinements::{NarrowTarget, resolve_local};

use super::resolve::{
    enclosing_class_type_with_identity_args, implicit_receiver_candidates,
    resolve_type_ref_in_body_scope, resolve_value_path,
};

/// An extension function binds bare `this` and `this@functionName`.
pub(super) fn extension_type<'db>(
    ctx: &InferenceContext<'db>,
    label: Option<&str>,
) -> Option<Type<'db>> {
    let file = ctx.db.lookup_file(ctx.func.file(ctx.db))?;
    let function = ctx.func.function_item(ctx.db, ctx.declarations(file))?;
    if label.is_some_and(|label| function.name.as_str() != label) {
        return None;
    }
    let ty = function.receiver_type.as_ref()?;
    Some(resolve_type_ref_in_body_scope(ctx, ty, None))
}

/// Keep receiver identity separate from type. In `class C { fun C.f() }`,
/// `this@C` and `this@f` have equal types but can refer to different objects.
pub(super) fn kotlin_this<'db>(
    ctx: &InferenceContext<'db>,
    label: Option<&str>,
) -> Option<(ImplicitReceiverKind, Type<'db>)> {
    if let Some(ty) = extension_type(ctx, label) {
        return Some((ImplicitReceiverKind::Extension, ty));
    }
    let ty = match label {
        None => enclosing_class_type_with_identity_args(ctx),
        Some(label) => implicit_receiver_candidates(ctx).into_iter().find(|ty| {
            matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. }
                if base.fqn(ctx.db).class_path.last().is_some_and(|name| name.as_str() == label))
        })?,
    };
    Some((ImplicitReceiverKind::Dispatch, ty))
}

/// Use the same key for guards, reads, contracts and writes, including writes
/// found before expression evaluation by the loop and exception prepasses.
pub(crate) fn resolve_narrow_target<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<NarrowTarget<'db>> {
    let body = &ctx.bwsm.body;
    if super::flow::is_java(ctx) {
        return resolve_local(expr, body, ctx.scopes()).map(NarrowTarget::Local);
    }
    let (kind, receiver, name) = match &body.exprs[expr] {
        Expr::LocalRef(local) => return Some(NarrowTarget::Local(*local)),
        Expr::Path(path) if path.segments.len() == 1 => {
            let name = &path.segments[0];
            let resolved;
            let value = match ctx.in_progress.path_resolutions.get(expr) {
                Some(value) => value,
                None => {
                    // A prepass can identify local writes directly in the
                    // scope tree. Only a member needs the receiver tower.
                    if let Some(local) = resolve_local(expr, body, ctx.scopes()) {
                        return Some(NarrowTarget::Local(local));
                    }
                    resolved = resolve_value_path(ctx, expr, name);
                    &resolved
                }
            };
            match value {
                ResolvedName::Local(local) => return Some(NarrowTarget::Local(*local)),
                ResolvedName::Member { owner, .. } => {
                    let receiver = dispatch_receiver_id(ctx, *owner);
                    (ImplicitReceiverKind::Dispatch, receiver, name)
                }
                ResolvedName::Extension { receiver, .. } => {
                    (ImplicitReceiverKind::Extension, *receiver, name)
                }
                _ => return None,
            }
        }
        Expr::FieldAccess { receiver, name } => {
            let Expr::This { qualifier } = &body.exprs[*receiver] else {
                return None;
            };
            let (kind, ty) = kotlin_this(ctx, qualifier.as_deref())?;
            let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
                return None;
            };
            (kind, *base, name)
        }
        _ => return None,
    };
    Some(NarrowTarget::Property {
        receiver,
        kind,
        name: name.clone(),
    })
}

/// The enclosing dispatch receiver that owns or inherits `owner`, falling back
/// to `owner` itself for non-instance owners such as top-level file facades.
fn dispatch_receiver_id<'db>(ctx: &InferenceContext<'db>, owner: TypeId<'db>) -> TypeId<'db> {
    implicit_receiver_candidates(ctx)
        .into_iter()
        .find_map(|self_ty| {
            let TypeKind::Applied { base, .. } = self_ty.kind(ctx.db) else {
                return None;
            };
            if *base == owner
                || crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, self_ty)
                    .iter()
                    .any(|s| {
                        matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if *base == owner)
                    })
            {
                Some(*base)
            } else {
                None
            }
        })
        .unwrap_or(owner)
}
