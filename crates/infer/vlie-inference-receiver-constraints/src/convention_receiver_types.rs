// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finds the typed receiver for iteration and other language convention calls.

use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_receiver_lookup::delegate_operator_contracts::OperatorLookup;

/// The receiver type when at least one concrete class type bounds `ty` (after
/// peeling type aliases, flexible types, captured types, intersections, and
/// type parameter bounds via [`vlie_inference_receiver_lookup::receiver_scope::member_classes`]).
use vlie_inference_type_attribution::iteration_steps::Steps;

/// What a `for` loop finds for the functions it calls.
pub struct ForLoop<'db> {
    /// `iterator()` on the value it loops over.
    pub iterator: OperatorLookup<'db>,
    /// The type `iterator()` gives, when a class bounds it, with `hasNext()`
    /// and `next()` on it. `None` where no operator answers `iterator()`:
    /// kotlinc reads nothing from an `iterator` it can't call as one.
    pub steps: Option<Steps<'db>>,
}

/// Whether a value of the type `ty` that a class bounds can be null: the type
/// says so, or each of the classes that bound it does.
pub fn can_be_null<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    ty.nullability(ctx.db) == Nullability::Nullable
        || vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, ty)
            .iter()
            .all(|class| class.nullability(ctx.db) == Nullability::Nullable)
}

/// The receiver type when at least one concrete class type bounds `ty` (after
/// peeling type aliases, flexible types, captured types, intersections, and
/// type parameter bounds via `vlie_inference_receiver_lookup::receiver_scope::member_classes`).
pub fn resolved_class_receiver<'db>(
    ctx: &InferenceContext<'db>,
    ty: &InferTy<'db>,
) -> Option<Type<'db>> {
    let InferTy::Resolved(t) = *ty else {
        return None;
    };
    vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, t)
        .into_iter()
        .any(|class| matches!(class.kind(ctx.db), TypeKind::Applied { .. }))
        .then_some(t)
}
