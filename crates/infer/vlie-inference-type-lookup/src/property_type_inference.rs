// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Obtains a property type from its written declaration, signature or initializer.

use vlie_hir_queries::{InnerMember, InnerStep, ItemLoc};
use vlie_item_tree::{PropertyItem, TypeRef};
use vlie_salsa::SourceFile;
use vlie_type_model::Type;

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::utils::resolve_inner_signature_type;

/// The property whose value or accessor the body under inference is.
use vlie_inference_type_attribution::property_typing_body::declared_typing_body;

/// The type of the property `property`, member `index` of the class or
/// position `loc` of `file`, which declares none, read by this body as
/// [`InferenceContext::implicit_return_type`] reads a function's.
/// `None` when no body gives it one, or the type depends on itself.
pub fn inferred_property_type<'db>(
    ctx: &InferenceContext<'db>,
    file: SourceFile,
    loc: &ItemLoc,
    index: u32,
    property: &PropertyItem,
) -> Option<Type<'db>> {
    let body = declared_typing_body(ctx, file, loc, index, property)?;
    ctx.record_implicit_return(body);
    ctx.viewed_implicit_return_type(file, body)
}

/// The type of the property under inference as its initializer gives it, or
/// for a setter also as its getter does.
pub fn own_value_type<'db>(
    ctx: &InferenceContext<'db>,
    property: &PropertyItem,
    setter: bool,
) -> Type<'db> {
    let error = || Type::new_error(ctx.db);
    if !setter && !property.has_value() {
        return error();
    }
    if let Some(step) = ctx.func.inner_step(ctx.db) {
        let InnerMember::Accessor {
            property: prop_idx, ..
        } = step.member
        else {
            return error();
        };
        let member = if property.has_value() {
            InnerMember::Property(prop_idx)
        } else if setter
            && property
                .accessors
                .iter()
                .any(|accessor| !accessor.setter && accessor.has_body)
        {
            InnerMember::Accessor {
                property: prop_idx,
                setter: false,
            }
        } else {
            return error();
        };
        let body = ctx.func.parent(ctx.db).child(
            ctx.db,
            InnerStep {
                class: step.class,
                member,
            },
        );
        return ctx.implicit_return_type(body).unwrap_or_else(error);
    }
    let (Some(loc), Some(index)) = (ctx.func.item_loc(ctx.db), ctx.func.member(ctx.db)) else {
        return error();
    };
    ctx.db
        .lookup_file(ctx.func.file(ctx.db))
        .and_then(|file| inferred_property_type(ctx, file, loc, index, property))
        .unwrap_or_else(error)
}

/// `ty`, written in the declaration of `property`, the one under inference,
/// whose own type parameters it may name.
pub fn signature_type<'db>(
    ctx: &InferenceContext<'db>,
    property: &PropertyItem,
    ty: &TypeRef,
) -> Type<'db> {
    let own: Vec<(&str, u16)> = property
        .type_params
        .iter()
        .enumerate()
        .filter_map(|(i, param)| Some((param.name.as_str(), u16::try_from(i).ok()?)))
        .collect();
    let own_owner = (!own.is_empty())
        .then(|| crate::body_scope_type_lookup::own_type_param_owner(ctx))
        .flatten();
    if ctx.func.inner_class(ctx.db).is_some() {
        if !own.is_empty() && own_owner.is_none() {
            return Type::new_error(ctx.db);
        }
        return resolve_inner_signature_type(ctx, own_owner.map(|o| (own.as_slice(), o)), ty);
    }
    let class =
        vlie_inference_type_attribution::member_type_projection::enclosing_owner_type_id(ctx);
    if own.is_empty() {
        return vlie_inference_context::context::resolve_type_ref_with_owner(
            ctx.db,
            ctx.fim(),
            ty,
            class,
        );
    }
    let Some(own_owner) = own_owner else {
        return Type::new_error(ctx.db);
    };
    let class_params = class
        .map(|class| vlie_hir_queries::class_type_params(ctx.db, ctx.view, class))
        .unwrap_or_default();
    let class_names: Vec<(&str, u16)> = class_params
        .iter()
        .enumerate()
        .filter_map(|(i, param)| Some((param.name.as_str(), u16::try_from(i).ok()?)))
        .collect();
    vlie_inference_context::context::resolve_type_ref_with_type_params(
        ctx.db,
        ctx.fim(),
        ty,
        &own,
        own_owner,
        class.map(|class| (class_names.as_slice(), class)),
    )
}
