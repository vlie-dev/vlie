// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `convention` in `vlie-infer-java-func`.

use vlie_types::{InferTy, Nullability, Type, TypeKind};

use vlie_infer_ctx::context::InferenceContext;

use vlie_infer_resolve::delegate::OperatorLookup;

/// The receiver type when at least one concrete class type bounds `ty` (after
/// peeling type aliases, flexible types, captured types, intersections, and
/// type parameter bounds via [`vlie_infer_resolve::receivers::member_classes`]).
use vlie_infer_solve::convention::Steps;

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
        || crate::receivers::member_classes(ctx, ty)
            .iter()
            .all(|class| class.nullability(ctx.db) == Nullability::Nullable)
}

/// The receiver type when at least one concrete class type bounds `ty` (after
/// peeling type aliases, flexible types, captured types, intersections, and
/// type parameter bounds via `crate::receivers::member_classes`).
pub fn resolved_class_receiver<'db>(
    ctx: &InferenceContext<'db>,
    ty: &InferTy<'db>,
) -> Option<Type<'db>> {
    let InferTy::Resolved(t) = *ty else {
        return None;
    };
    crate::receivers::member_classes(ctx, t)
        .into_iter()
        .any(|class| matches!(class.kind(ctx.db), TypeKind::Applied { .. }))
        .then_some(t)
}
