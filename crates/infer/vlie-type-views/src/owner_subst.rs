// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Owner type-parameter substitution and alpha-renaming.

use vlie_salsa::Db;
use vlie_type_model::{Nullability, Type, TypeKind};

/// Replace every `TypeKind::TypeParam { owner, index }` placeholder in `ty`
/// with `solved[index]`, visiting each distinct part on an explicit stack.
///
/// `on_missing` decides what an index with no entry in `solved` becomes:
/// `Some(t)` substitutes `t`; `None` leaves the placeholder untouched, which
/// is what a partially-applied (or entirely raw) owner needs — an unsupplied
/// parameter there is a real state, not an error. Capture self-placeholders
/// keep their identity (JLS 5.1.10). A nullable occurrence,
/// Kotlin's `T?`, is the nullable form of what replaces `T`. A platform
/// occurrence `T!` substitutes both its bounds: a non-null replacement
/// becomes flexible, while a nullable proper type stays nullable because
/// the bounds coincide. An inference variable retains the platform occurrence.
///
/// The same walk serves method inference, class parameter substitution,
/// partial application, and positional declaration-variable renaming.
pub fn substitute_owner_type_params<'db>(
    db: &'db dyn Db,
    owner: vlie_salsa::TypeId<'db>,
    ty: Type<'db>,
    solved: &[Type<'db>],
    on_missing: Option<Type<'db>>,
) -> Type<'db> {
    map_owner_type_params(db, owner, ty, &|param, index| match solved
        .get(index as usize)
        .copied()
        .or(on_missing)
    {
        Some(t) if param.nullability(db) == Nullability::Nullable => t.or_null(db),
        Some(t)
            if param.nullability(db) == Nullability::Unknown
                && (t.nullability(db) != Nullability::Nullable
                    || matches!(t.kind(db), TypeKind::InferVar { .. })) =>
        {
            t.with_platform_occurrence(db)
        }
        Some(t) => t,
        None => param,
    })
}

/// Alpha-rename every `TypeKind::TypeParam { owner: from_owner, index }` with
/// `index < count` in `ty` to `to_owner`, preserving each occurrence's
/// nullability (`T`, `T?`, `T!`), warning enhancements, and capture
/// self-placeholders.
///
/// `on_missing` decides what an index `>= count` of `from_owner` becomes:
/// `None` leaves the placeholder untouched, and `Some(t)` replaces it with `t`.
pub fn rename_owner_type_params<'db>(
    db: &'db dyn Db,
    from_owner: vlie_salsa::TypeId<'db>,
    to_owner: vlie_salsa::TypeId<'db>,
    count: usize,
    ty: Type<'db>,
    on_missing: Option<Type<'db>>,
) -> Type<'db> {
    if (from_owner == to_owner || count == 0) && on_missing.is_none() {
        return ty;
    }
    map_owner_type_params(db, from_owner, ty, &|param, index| {
        if usize::from(index) < count {
            Type::new(
                db,
                TypeKind::TypeParam {
                    owner: to_owner,
                    index,
                },
                param.nullability(db),
            )
        } else {
            on_missing.unwrap_or(param)
        }
    })
}

/// `ty` with `replace(occurrence, index)` for each occurrence of a type
/// parameter of `owner`. A capture's placeholder isn't one.
fn map_owner_type_params<'db>(
    db: &'db dyn Db,
    owner: vlie_salsa::TypeId<'db>,
    ty: Type<'db>,
    replace: &impl Fn(Type<'db>, u16) -> Type<'db>,
) -> Type<'db> {
    ty.replace_type_params(db, |param, of, index| {
        (of == owner && !param.is_capture_placeholder_of(db, owner)).then(|| replace(param, index))
    })
}
