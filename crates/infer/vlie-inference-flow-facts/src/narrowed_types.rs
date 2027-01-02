// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type a place has under the facts about it.

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::Db;
use vlie_type_hierarchy::kotlin_nullability;
use vlie_type_model::{Nullability, Type, TypeKind};
use vlie_type_views::kotlin_view;

use super::{Narrowing, checker_for, excludes_null, is_null_only_type};

/// The type of a place of type `ty` where `narrowing` holds.
pub(crate) fn apply<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    narrowing: &Narrowing<'db>,
) -> Type<'db> {
    match narrowing {
        Narrowing::NotNull => kotlin_nullability::non_null(db, view, ty),
        Narrowing::Null if kotlin_view::is_kotlin(view) => null_only(db, view, ty),
        // Kotlin has no denotable complement type. Keep any positive facts.
        Narrowing::IsNotType(_) | Narrowing::NotEqualTo(_) | Narrowing::Null => ty,
        // Joining alternative paths can express a known null as a type
        // test for Nothing?. It has the same member scope as a null check.
        Narrowing::IsType(tested)
            if kotlin_view::is_kotlin(view) && tested.is_nullable_nothing(db) =>
        {
            null_only(db, view, ty)
        }
        Narrowing::IsType(tested) => intersect(db, view, ty, *tested),
    }
}

/// The equal-to-null path has a bottom value constraint, but still exposes
/// the declared members for nullable member lookup. Keep both types; on an
/// impossible non-null path the intersection is non-null.
fn null_only<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> Type<'db> {
    let null = Type::null_type(db);
    if is_null_only_type(db, ty) || ty.has_error(db) {
        return ty;
    }
    let nullability = if ty.nullability(db) != Nullability::NotNull
        || kotlin_nullability::holds_null(db, view, ty)
    {
        Nullability::Nullable
    } else {
        Nullability::NotNull
    };
    Type::new(
        db,
        TypeKind::Intersection(Box::new([ty, null])),
        nullability,
    )
}

/// The type of an instance of both `ty` and `tested`. A type the other one
/// is a subtype of adds nothing to the intersection.
fn intersect<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    tested: Type<'db>,
) -> Type<'db> {
    let kotlin = kotlin_view::is_kotlin(view);
    // Both components describe the same instance, so where one of them
    // excludes null in Kotlin, the other one does too.
    let (ty, tested) = if kotlin && (excludes_null(db, view, ty) || excludes_null(db, view, tested))
    {
        (
            kotlin_nullability::non_null(db, view, ty),
            kotlin_nullability::non_null(db, view, tested),
        )
    } else {
        (ty, tested)
    };
    let mut checker = checker_for(db, view, [ty, tested]);
    if checker.is_subtype(tested, ty) {
        return tested;
    }
    // An unresolved or unsolved part is related to anything.
    let known = [ty, tested]
        .iter()
        .all(|part| !part.has_error(db) && !part.has_infer_var(db));
    if known && checker.is_subtype(ty, tested) {
        return ty;
    }
    // The intersection is nullable when both components accept null. A
    // Kotlin platform type neither accepts nor excludes it.
    let nullability = match (ty.nullability(db), tested.nullability(db)) {
        (Nullability::Nullable, Nullability::Nullable) => Nullability::Nullable,
        (Nullability::NotNull, _) | (_, Nullability::NotNull) => Nullability::NotNull,
        _ if kotlin => Nullability::Unknown,
        _ => Nullability::NotNull,
    };
    Type::new(
        db,
        TypeKind::Intersection(Box::new([ty, tested])),
        nullability,
    )
}
