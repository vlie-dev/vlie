// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks if the candidate extension receiver accepts the actual receiver type.

use vlie_type_model::{Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_type_relations::SubtypeChecker;

/// Whether a function type's `receiver` takes a value of type `value`, type
/// arguments included and the nullability of the value itself left out,
/// which the call's own checks report. What can't be read is never ruled
/// out, and a type still being inferred is compared by class alone.
pub fn receiver_accepts<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    value: Type<'db>,
) -> bool {
    let mut nominal = receiver;
    if let Some(class) = vlie_type_views::function_class::function_class(ctx.db, ctx.view, nominal)
    {
        nominal = class;
    }
    let TypeKind::Applied { base, .. } = nominal.kind(ctx.db) else {
        return true;
    };
    if base.is(ctx.db, vlie_salsa::WellKnownType::KotlinAny)
        || base.is(ctx.db, vlie_salsa::WellKnownType::JavaLangObject)
    {
        return true;
    }
    let vlie_inference_receiver_lookup::receiver_bounds::ReceiverBounds::Classes(classes) =
        vlie_inference_receiver_lookup::receiver_bounds::receiver_bound_classes(ctx, value)
    else {
        return true;
    };
    let mut checker = SubtypeChecker::with_rigid(
        ctx.db,
        ctx.view,
        vlie_inference_type_lookup::body_scope_type_lookup::rigid_type_param_owners(ctx).clone(),
    );
    let unread = |ty: Type<'db>| ty.has_error(ctx.db) || ty.has_solver_state(ctx.db);
    let class = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: *base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Nullable,
    );
    classes.into_iter().any(|bound| {
        if unread(receiver) || unread(bound) {
            return checker.is_subtype(bound, class);
        }
        let bound = Type::new(ctx.db, bound.kind(ctx.db).clone(), Nullability::NotNull);
        checker.is_assignable(bound, receiver)
    })
}
