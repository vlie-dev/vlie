// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin's questions about types without inference variables.

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::{Db, WellKnownType};
use vlie_type_model::{Nullability, Type, TypeKind};
use vlie_type_relations::SubtypeChecker;
use vlie_type_views::kotlin_view::builtin;

use vlie_inference_constraints::constraints::{
    collect_type_variable_owners, has_unreadable_bounds,
};
use vlie_inference_constraints::{Constraint, Rel};

/// Decide a ground constraint under Kotlin's rules: nullability is part of the
/// question, so both sides are compared as they are, with every declared type
/// parameter held rigid and distinct.
pub(crate) fn reduce_ground_kotlin<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    c: Constraint<'db>,
) -> bool {
    if has_unreadable_bounds(db, c.lhs) || has_unreadable_bounds(db, c.rhs) {
        return true;
    }
    let mut owners = rustc_hash::FxHashSet::default();
    collect_type_variable_owners(db, c.lhs, &mut owners);
    collect_type_variable_owners(db, c.rhs, &mut owners);
    let mut checker =
        SubtypeChecker::with_distinct_rigid(db, view, owners).with_flexible_platform();
    // A platform type `T!` is any type from `T` to `T?`, so it is a subtype
    // of what its lower bound `T` is one of. A `Flexible` type has its own.
    let lower = |t: Type<'db>| {
        if t.nullability(db) == Nullability::Unknown
            && !matches!(t.kind(db), TypeKind::Flexible { .. })
        {
            Type::new(db, t.kind(db).clone(), Nullability::NotNull)
        } else {
            t
        }
    };
    let mut is_subtype = |sub: Type<'db>, sup: Type<'db>| checker.is_subtype(lower(sub), sup);
    match c.rel {
        Rel::Subtype | Rel::SubtypeUnchecked => is_subtype(c.lhs, c.rhs),
        Rel::Equal => is_subtype(c.lhs, c.rhs) && is_subtype(c.rhs, c.lhs),
        Rel::Compatible => checker.is_assignable(c.lhs, c.rhs),
    }
}

/// `ty` as Kotlin's nullable type: a JVM primitive and `void` as the nullable
/// Kotlin class each stands for (`int` as `Int?`, `void` as `Unit?`), and
/// `Nothing` as `Nothing?`.
pub(crate) fn kotlin_nullable<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    let ty = match ty.kind(db) {
        TypeKind::Primitive(primitive) => builtin(db, view, primitive.kotlin_name()),
        TypeKind::Unit => builtin(db, view, "Unit"),
        _ => ty,
    };
    match ty.kind(db) {
        TypeKind::Error => ty,
        kind => Type::new(db, kind.clone(), Nullability::Nullable),
    }
}

/// Whether `ty` is Kotlin's implicit default upper bound (`kotlin.Any?`,
/// platform `kotlin.Any!`, or `java.lang.Object`). Explicit non-null
/// `kotlin.Any` (`<T : Any>`) is a real constraint and returns `false`.
pub(crate) fn is_default_upper_bound<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    (ty.is_bare(db, WellKnownType::KotlinAny) && ty.nullability(db) != Nullability::NotNull)
        || ty.is_bare(db, WellKnownType::JavaLangObject)
}
