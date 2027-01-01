// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Attributes an extension property read using its receiver and contracts.

use vlie_hir_queries::ExprId;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, Type};

use vlie_inference_context::context::InferenceContext;

/// A selected extension property and its type through both receivers.
use vlie_inference_candidate_preparation::extension_property_lookup::on_receiver_for_use;

/// The type of the access `receiver.name` at `expr` when an extension
/// property gives it one. A class name stands for its companion object, or
/// for itself when it is an object.
pub fn infer_access<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    receiver: Type<'db>,
    name: &str,
) -> Option<InferTy<'db>> {
    if vlie_inference_context::utils::is_java(ctx) {
        return None;
    }
    let receiver =
        match vlie_inference_receiver_lookup::receiver_scope::class_qualifier(ctx, receiver_expr) {
            Some(class) => {
                vlie_inference_receiver_lookup::receiver_scope::companion_value(ctx, class)?
            }
            None => receiver,
        };
    let use_site = if ctx.is_assignment_target(expr) {
        vlie_declaration_index::KotlinApiUseSite::Write
    } else {
        vlie_declaration_index::KotlinApiUseSite::Read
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
        vlie_inference_flow_attribution::contract_returns::apply_getter_contracts::<Walk>(
            ctx,
            expr,
            receiver_expr,
            vlie_inference_contract_attribution_kotlin::contracts::ContractSource::Getter {
                owner,
                member_index,
                receiver: property.receiver,
                dispatch: property.dispatch,
            },
        );
        ty = vlie_inference_flow_attribution::smart_cast_application::field_smartcast::<Walk>(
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
