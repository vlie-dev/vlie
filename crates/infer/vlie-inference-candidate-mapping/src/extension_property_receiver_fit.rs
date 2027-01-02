// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks the actual receiver against an extension property's receiver type.

use vlie_hir_queries::ExprId;
use vlie_type_model::{Nullability, Type};

use vlie_inference_context::context::InferenceContext;

/// A selected extension property and its type through both receivers.
use vlie_inference_candidate_preparation::extension_property_lookup::on_receiver_matching_for_use;
use vlie_inference_candidate_preparation::extension_property_lookup::taking_receiver_for_use;
use vlie_inference_overload_applicability::source_extension_property::Property;

/// Search the property tower with the invocation's applicability predicate.
pub(crate) fn on_receiver_matching<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
    accepts: &dyn Fn(&Property<'db>) -> bool,
) -> Option<Property<'db>> {
    on_receiver_matching_for_use::<Walk>(
        ctx,
        expr,
        name,
        receiver,
        vlie_declaration_index::KotlinApiUseSite::Read,
        accepts,
    )
}

/// Whether a property `name` can be read at `expr` on a value of type
/// `receiver` as it is: a member of its type, unless the value may be null,
/// or an extension in scope.
pub fn takes_receiver<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
) -> bool {
    use vlie_declaration_types::FieldScope;
    use vlie_inference_candidate_preparation::value_member_lookup::select_field;
    let member = receiver.nullability(ctx.db) == Nullability::NotNull
        && vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, receiver)
            .into_iter()
            .any(|class| select_field(ctx, class, name, FieldScope::InstanceOnly).is_some());
    member || taking_receiver::<Walk>(ctx, expr, name, receiver, &|_| true).is_some()
}

/// The accepted extension property of the nearest level that takes `receiver`
/// as it is written, a nullable one included (Kotlin specification, "Overload
/// resolution": a candidate is applicable only when the receiver is a subtype
/// of the one it declares). Only the chosen property's type counts as used.
pub fn taking_receiver<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
    accepts: &dyn Fn(&Property<'db>) -> bool,
) -> Option<Property<'db>> {
    taking_receiver_for_use::<Walk>(
        ctx,
        expr,
        name,
        receiver,
        vlie_declaration_index::KotlinApiUseSite::Read,
        accepts,
    )
}
