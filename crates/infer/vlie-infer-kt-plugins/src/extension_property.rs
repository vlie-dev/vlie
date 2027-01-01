// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `extension_property` in `vlie-infer-kt-plugins`.

use vlie_hir::ExprId;
use vlie_resolve::ResolvedName;
use vlie_types::{InferTy, Type};

use vlie_infer_ctx::context::InferenceContext;


/// A selected extension property and its type through both receivers.
use vlie_infer_kt_call::extension_property::on_receiver_for_use;

/// The type of the access `receiver.name` at `expr` when an extension
/// property gives it one. A class name stands for its companion object, or
/// for itself when it is an object.
pub fn infer_access<'db, Walk: vlie_infer_ctx::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    receiver: Type<'db>,
    name: &str,
) -> Option<InferTy<'db>> {
    if vlie_infer_ctx::utils::is_java(ctx) {
        return None;
    }
    let receiver = match vlie_infer_resolve::receivers::class_qualifier(ctx, receiver_expr) {
        Some(class) => vlie_infer_resolve::receivers::companion_value(ctx, class)?,
        None => receiver,
    };
    let use_site = if ctx.is_assignment_target(expr) {
        vlie_def::KotlinApiUseSite::Write
    } else {
        vlie_def::KotlinApiUseSite::Read
    };
    let property = on_receiver_for_use::<Walk>(ctx, expr, name, receiver, use_site)?;
    property.check_dispatch(ctx, expr);
    let mut ty = property.ty;
    if let ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    } = property.name
    {
        ctx.in_progress
            .field_resolutions
            .insert(expr, Some((owner, member_index)));
        if let Some(dispatch) = property.dispatch {
            ctx.in_progress
                .dispatch_receiver_types
                .insert(expr, dispatch);
        }
        vlie_infer_kt_dispatch::contract_returns::apply_getter_contracts::<Walk>(
            ctx,
            expr,
            receiver_expr,
            vlie_infer_kt_call::contracts::ContractSource::Getter {
                owner,
                member_index,
                receiver: property.receiver,
                dispatch: property.dispatch,
            },
        );
        ty = vlie_infer_kt_dispatch::resolve::field_smartcast::<Walk>(
            ctx,
            expr,
            receiver_expr,
            name,
            owner,
            member_index,
            ty,
        );
    }
    Some(InferTy::Resolved(ty))
}

