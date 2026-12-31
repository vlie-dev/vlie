// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Guarantees that survive alternative execution paths.

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use vlie_def::ClassViewKey;
use vlie_salsa::{Db, WellKnownType};
use vlie_types::{Nullability, Type, TypeKind};

use crate::context::InferenceContext;
use crate::kotlin_view;
use crate::subtype_checker::SubtypeChecker;

use super::{NarrowTarget, Narrowing, NarrowingVec, excludes_null};

/// The guarantees on a place that hold on both paths. Java keeps its
/// definite-match facts; Kotlin also joins the types proved by each path.
pub(super) fn join_narrowings<'db>(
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
        let joined = checker.jls_lub(&[a, b]);
        // A recovery or unresolved type must not create a new guarantee.
        if !is_top(db, joined)
            && !joined.has_error(db)
            && checker.is_subtype(a, joined)
            && checker.is_subtype(b, joined)
            && !common.iter().any(|fact| {
                matches!(fact, Narrowing::IsType(ty) if !ty.has_error(db) && checker.is_subtype(*ty, joined))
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
        crate::infer::constraints::collect_type_variable_owners(db, ty, &mut owners);
    }
    SubtypeChecker::with_distinct_rigid(db, view, owners)
}

/// Intersect the positive type tests on one path. A separate non-null fact
/// also constrains every upper bound, including a nullable tested type.
fn upper_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    facts: &[Narrowing<'db>],
    non_null: bool,
) -> Option<Type<'db>> {
    let mut types = facts.iter().filter_map(|fact| match fact {
        Narrowing::IsType(ty)
            if !ty.has_error(db)
                && !matches!(ty.kind(db), TypeKind::Never | TypeKind::InferVar { .. })
                && !ty.is_bare(db, WellKnownType::KotlinNothing) =>
        {
            Some(if non_null {
                kotlin_view::non_null(db, view, *ty)
            } else {
                *ty
            })
        }
        _ => None,
    });
    let first = types.next()?;
    Some(types.fold(first, |a, b| {
        let mut checker = checker_for(db, view, [a, b]);
        if checker.is_subtype(a, b) {
            a
        } else if checker.is_subtype(b, a) {
            b
        } else {
            let nullability = if non_null {
                Nullability::NotNull
            } else {
                match (a.nullability(db), b.nullability(db)) {
                    (Nullability::Nullable, Nullability::Nullable) => Nullability::Nullable,
                    (Nullability::Unknown, Nullability::Unknown) => Nullability::Unknown,
                    _ => Nullability::NotNull,
                }
            };
            Type::new(db, TypeKind::Intersection(Box::new([a, b])), nullability)
        }
    }))
}

/// Join the facts about every place mentioned on both alternative paths.
pub(crate) fn common_facts<'db>(
    ctx: &InferenceContext<'db>,
    left: &[(NarrowTarget<'db>, Narrowing<'db>)],
    right: &[(NarrowTarget<'db>, Narrowing<'db>)],
) -> NarrowingVec<'db> {
    common_facts_with(ctx.db, ctx.view, left, right)
}

/// [`common_facts`] parameterized directly by `db` and `view` so layer merges
/// can reuse it without an [`InferenceContext`].
pub(super) fn common_facts_with<'db>(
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
    let left_grouped = group(left);
    let right_grouped = group(right);
    let mut seen = FxHashSet::default();
    let mut common = Vec::new();
    for (target, _) in left {
        if !seen.insert(target) {
            continue;
        }
        if let (Some(left_facts), Some(right_facts)) =
            (left_grouped.get(target), right_grouped.get(target))
        {
            common.extend(
                join_narrowings(db, view, left_facts, right_facts)
                    .into_iter()
                    .map(|fact| (target.clone(), fact)),
            );
        }
    }
    common
}

#[cfg(test)]
mod tests {
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};

    use super::*;

    #[test]
    fn upper_type_joining_unmarked_type_params_stays_non_null() {
        let db = TestDb::default();
        let db = db.db();
        let owner = TypeId::new(
            db,
            DeclOrigin::Source(vlie_common::FileId::new(1)),
            FqName::from_segments("test", &["Owner"]),
        );
        let t = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::NotNull,
        );
        let u = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 1 },
            Nullability::NotNull,
        );
        let joined = upper_type(
            db,
            ClassViewKey::POOL,
            &[Narrowing::IsType(t), Narrowing::IsType(u)],
            false,
        )
        .expect("intersection upper type");
        assert!(matches!(joined.kind(db), TypeKind::Intersection(_)));
        assert_eq!(joined.nullability(db), Nullability::NotNull);

        let t_null = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::Nullable,
        );
        let u_null = Type::new(
            db,
            TypeKind::TypeParam { owner, index: 1 },
            Nullability::Nullable,
        );
        let joined_null = upper_type(
            db,
            ClassViewKey::POOL,
            &[Narrowing::IsType(t_null), Narrowing::IsType(u_null)],
            false,
        )
        .expect("nullable intersection upper type");
        assert_eq!(joined_null.nullability(db), Nullability::Nullable);
    }
}
