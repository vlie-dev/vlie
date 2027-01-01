// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `extension_property` in `vlie-infer-kt-dispatch`.

use vlie_hir::ExprId;
use vlie_types::{Nullability, Type};

use vlie_infer_ctx::context::InferenceContext;

/// A selected extension property and its type through both receivers.
use vlie_infer_kt_call::extension_property::on_receiver_matching_for_use;
use vlie_infer_kt_call::extension_property::taking_receiver_for_use;
use vlie_infer_kt_lookup::extension_property::Property;

/// Search the property tower with the invocation's applicability predicate.
pub fn on_receiver_matching<'db, Walk: vlie_infer_ctx::ExprWalk<'db>>(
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
        vlie_def::KotlinApiUseSite::Read,
        accepts,
    )
}

/// Whether a property `name` can be read at `expr` on a value of type
/// `receiver` as it is: a member of its type, unless the value may be null,
/// or an extension in scope.
pub fn takes_receiver<'db, Walk: vlie_infer_ctx::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
) -> bool {
    use vlie_def::FieldScope;
    use vlie_infer_kt_call::resolve::select_field;
    let member = receiver.nullability(ctx.db) == Nullability::NotNull
        && vlie_infer_java_func::receivers::member_classes(ctx, receiver)
            .into_iter()
            .any(|class| select_field(ctx, class, name, FieldScope::InstanceOnly).is_some());
    member || taking_receiver::<Walk>(ctx, expr, name, receiver, &|_| true).is_some()
}

/// The accepted extension property of the nearest level that takes `receiver`
/// as it is written, a nullable one included (Kotlin specification, "Overload
/// resolution": a candidate is applicable only when the receiver is a subtype
/// of the one it declares). Only the chosen property's type counts as used.
pub fn taking_receiver<'db, Walk: vlie_infer_ctx::ExprWalk<'db>>(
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
        vlie_def::KotlinApiUseSite::Read,
        accepts,
    )
}
