// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Guarantees that survive alternative execution paths.

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use vlie_declaration_index::ClassViewKey;
use vlie_salsa::{Db, WellKnownType};
use vlie_type_hierarchy::kotlin_nullability;
use vlie_type_model::{Nullability, Type, TypeKind};
use vlie_type_relations::SubtypeChecker;
use vlie_type_views::kotlin_view;

use super::facts::{NarrowingVec, excludes_null};
use super::{NarrowTarget, Narrowing};

/// The guarantees on a place that hold on both paths. Java keeps its
/// definite-match facts; Kotlin also joins the types proved by each path.
pub(crate) fn join_narrowings<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    left: &[Narrowing<'db>],
    right: &[Narrowing<'db>],
) -> SmallVec<[Narrowing<'db>; 2]> {
    let mut common: SmallVec<_> = left
        .iter()
        .filter(|fact| right.contains(fact))
        .cloned()
        .collect();
    if left == right || left.is_empty() || right.is_empty() || !kotlin_view::is_kotlin(view) {
        return common;
    }

    let non_null = |facts: &[Narrowing<'db>]| {
        facts.iter().any(|fact| match fact {
            Narrowing::NotNull => true,
            Narrowing::IsType(ty) => excludes_null(db, view, *ty),
            _ => false,
        })
    };
    let left_non_null = non_null(left);
    let right_non_null = non_null(right);
    if let Some(a) = upper_type(db, view, left, left_non_null)
        && let Some(b) = upper_type(db, view, right, right_non_null)
    {
        let mut checker = checker_for(db, view, [a, b]);
        let mut joined = checker.jls_lub(&[a, b]);
        if joined.nullability(db) == Nullability::NotNull
            && [a, b]
                .iter()
                .any(|ty| ty.nullability(db) == Nullability::Unknown)
        {
            joined = as_platform_type(db, joined);
        }
        // A recovery or unresolved type must not create a new guarantee.
        if !is_top(db, joined)
            && !joined.has_error(db)
            && checker.is_subtype(a, joined)
            && checker.is_subtype(b, joined)
            && !common.iter().any(|fact| match fact {
                Narrowing::IsType(ty) => !ty.has_error(db) && checker.is_subtype(*ty, joined),
                _ => false,
            })
        {
            common.push(Narrowing::IsType(joined));
        }
    }
    if left_non_null && right_non_null && !non_null(&common) {
        common.push(Narrowing::NotNull);
    }
    common
}

/// The platform type of `ty`. A common supertype of a platform type is one
/// too, which the JLS has no notion of.
fn as_platform_type<'db>(db: &'db dyn Db, ty: Type<'db>) -> Type<'db> {
    let platform = |ty: Type<'db>| ty.with_top_nullability(db, Nullability::Unknown);
    if let TypeKind::Intersection(parts) = ty.kind(db) {
        let parts = parts.iter().map(|part| platform(*part)).collect();
        Type::new(db, TypeKind::Intersection(parts), Nullability::Unknown)
    } else {
        platform(ty)
    }
}

fn is_top<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    ty.is_bare(db, WellKnownType::KotlinAny) || ty.is_bare(db, WellKnownType::JavaLangObject)
}

/// A checker for `types` as one body has them, where each type variable is a
/// type of its own: no other type is a subtype of a plain `T`.
pub fn checker_for<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    types: impl IntoIterator<Item = Type<'db>>,
) -> SubtypeChecker<'db> {
    let mut owners = FxHashSet::default();
    for ty in types {
        vlie_type_views::type_keys::collect_type_variable_owners(db, ty, &mut owners);
    }
    SubtypeChecker::with_distinct_rigid(db, view, owners)
}

/// Intersect the positive type tests on one path, where a null check is a
/// test for `Nothing?`. A separate non-null fact also constrains every upper
/// bound, including a nullable tested type. An unresolved or unsolved type
/// and the non-null bottom type of a dead path bound nothing.
fn upper_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    facts: &[Narrowing<'db>],
    non_null: bool,
) -> Option<Type<'db>> {
    facts
        .iter()
        .filter_map(|fact| match fact {
            Narrowing::Null => Some(Type::null_type(db)),
            Narrowing::IsType(ty)
                if !ty.has_error(db) && !ty.has_infer_var(db) && !ty.is_nothing(db) =>
            {
                Some(*ty)
            }
            _ => None,
        })
        .map(|ty| {
            if non_null {
                kotlin_nullability::non_null(db, view, ty)
            } else {
                ty
            }
        })
        .reduce(|a, b| intersect(db, view, a, b))
}

/// The type of an instance of both `a` and `b`.
fn intersect<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    a: Type<'db>,
    b: Type<'db>,
) -> Type<'db> {
    let mut checker = checker_for(db, view, [a, b]);
    if checker.is_subtype(a, b) {
        return a;
    }
    if checker.is_subtype(b, a) {
        return b;
    }
    // A platform type neither accepts nor excludes null, so it leaves the
    // nullability of the intersection open.
    let nullability = match (a.nullability(db), b.nullability(db)) {
        (Nullability::Nullable, Nullability::Nullable) => Nullability::Nullable,
        (Nullability::NotNull, _) | (_, Nullability::NotNull) => Nullability::NotNull,
        _ => Nullability::Unknown,
    };
    Type::new(db, TypeKind::Intersection(Box::new([a, b])), nullability)
}

/// Join the facts about every place mentioned on both alternative paths.
pub fn common_facts_with<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    left: &[(NarrowTarget<'db>, Narrowing<'db>)],
    right: &[(NarrowTarget<'db>, Narrowing<'db>)],
) -> NarrowingVec<'db> {
    if left.is_empty() || right.is_empty() {
        return Vec::new();
    }
    let group = |facts: &[(NarrowTarget<'db>, Narrowing<'db>)]| {
        let mut by_target =
            FxHashMap::<NarrowTarget<'db>, SmallVec<[Narrowing<'db>; 2]>>::default();
        for (target, fact) in facts {
            by_target
                .entry(target.clone())
                .or_default()
                .push(fact.clone());
        }
        by_target
    };
    let mut left_grouped = group(left);
    let right_grouped = group(right);
    let mut common = Vec::new();
    for (target, _) in left {
        // The first fact about a place gives the order of its group.
        if let Some(left_facts) = left_grouped.remove(target)
            && let Some(right_facts) = right_grouped.get(target)
        {
            common.extend(
                join_narrowings(db, view, &left_facts, right_facts)
                    .into_iter()
                    .map(|fact| (target.clone(), fact)),
            );
        }
    }
    common
}
