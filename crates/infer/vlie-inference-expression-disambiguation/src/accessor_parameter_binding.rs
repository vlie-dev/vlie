// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Binds accessor parameters using the expected property type.

use vlie_item_tree::PropertyItem;
use vlie_type_model::InferTy;

use vlie_inference_context::context::InferenceContext;

use crate::patterns::infer_pat;

/// The property whose value or accessor the body under inference is.
use vlie_inference_type_lookup::property_type_inference::own_value_type;
use vlie_inference_type_lookup::property_type_inference::signature_type;
use vlie_inference_receiver_lookup::property_declarations::accessor_setter;

/// Type the parameters an accessor has, `field` and a setter's value, as the
/// property. Returns whether the body is one.
pub fn bind_accessor_params<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    property: &PropertyItem,
) -> bool {
    let Some(setter) = accessor_setter(ctx) else {
        return false;
    };
    let ty = match &property.type_ref {
        Some(ty) => signature_type(ctx, property, ty),
        None => own_value_type(ctx, property, setter),
    };
    if let Some(field) = ctx.bwsm.body.backing_field {
        let field_ty = if property.explicit_field.is_some() {
            match property.stored_type_ref() {
                Some(stored) => signature_type(ctx, property, stored),
                None => own_value_type(ctx, property, setter),
            }
        } else {
            ty
        };
        ctx.binding_types.insert(field, InferTy::Resolved(field_ty));
    }
    let hir = std::sync::Arc::clone(&ctx.bwsm);
    for pat in &hir.body.params {
        infer_pat::<Walk>(ctx, *pat, InferTy::Resolved(ty));
    }
    true
}
