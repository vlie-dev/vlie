// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Order-independent greatest lower bound (intersection) for Kotlin upper
//! bounds.
//!
//! Computes a canonical meet over proper upper bounds: flattens nested
//! intersections (keeping definitely non-null `T & Any` intact), normalizes
//! component nullabilities to the meet nullability (`NotNull < Unknown <
//! Nullable`) so `I1?` intersected with `I2` yields non-null `I1 & I2` (a
//! subtype of non-null `I1`), and sorts candidates by a deterministic
//! structural key before minimizing so both equivalent-bound selection and
//! intersection component order are independent of arrival order (`REQ-2403`).

use rustc_hash::FxHashSet;
use vlie_salsa::{Db, WellKnownType};
use vlie_type_model::{Nullability, Type, TypeKind};

use crate::subtype_checker::SubtypeChecker;

use vlie_type_views::type_keys::collect_type_variable_owners;

/// Greatest lower bound (canonical minimal intersection) of Kotlin upper
/// bounds.
pub fn resolve_upper_glb<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    uppers: &[Type<'db>],
) -> Type<'db> {
    if uppers.len() == 1 {
        return uppers[0];
    }

    let flattened = flatten_upper_bounds(db, uppers);
    let meet = meet_nullability(db, view, &flattened);

    let mut candidates: Vec<Type<'db>> = flattened
        .into_iter()
        .map(|ty| normalize_component_nullability(db, view, ty, meet))
        .collect();
    // Sort by a stable structural key before minimizing so equivalent bounds
    // always keep the same canonical representative and incomparable bounds
    // form identically ordered intersections regardless of arrival order.
    let mut keyed: Vec<(String, Type<'db>)> = candidates
        .drain(..)
        .map(|ty| (vlie_type_views::type_keys::canonical_type_key(db, ty), ty))
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    keyed.dedup_by(|a, b| a.1 == b.1);

    let mut owners = FxHashSet::default();
    for &(_, ty) in &keyed {
        collect_type_variable_owners(db, ty, &mut owners);
    }
    let mut checker = SubtypeChecker::with_distinct_rigid(db, view, owners);
    let mut minimal: Vec<Type<'db>> = Vec::new();
    for (_, candidate) in keyed {
        db.unwind_if_revision_cancelled();
        if minimal
            .iter()
            .any(|&kept| checker.is_subtype(kept, candidate))
        {
            continue;
        }
        minimal.retain(|&kept| !checker.is_subtype(candidate, kept));
        minimal.push(candidate);
    }

    match minimal.as_slice() {
        [] => uppers
            .first()
            .copied()
            .unwrap_or_else(|| Type::new_error(db)),
        [only] => *only,
        _ => Type::new(
            db,
            TypeKind::Intersection(minimal.into_boxed_slice()),
            meet.top_nullability(),
        ),
    }
}

/// Whether `ty` is Kotlin's definitely non-null intersection `T & Any`.
pub fn is_definitely_non_null<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    let TypeKind::Intersection(parts) = ty.kind(db) else {
        return false;
    };
    matches!(
        &**parts,
        [inner, any]
            if any.is_bare(db, WellKnownType::KotlinAny)
                && matches!(inner.kind(db), TypeKind::TypeParam { .. })
    )
}

/// Flattens nested intersection upper bounds iteratively while preserving
/// definitely non-null `T & Any` intersections intact. The parts of an
/// intersection are no intersections of their own, so a member of each of
/// them is found in it.
pub fn flatten_upper_bounds<'db>(db: &'db dyn Db, uppers: &[Type<'db>]) -> Vec<Type<'db>> {
    let mut out = Vec::with_capacity(uppers.len());
    let mut work: Vec<Type<'db>> = uppers.iter().rev().copied().collect();
    let mut seen_intersections = FxHashSet::default();
    while let Some(cur) = work.pop() {
        db.unwind_if_revision_cancelled();
        if let TypeKind::Intersection(parts) = cur.kind(db)
            && !is_definitely_non_null(db, cur)
        {
            if !seen_intersections.insert(cur) {
                continue;
            }
            let outer_null = cur.nullability(db);
            for &part in parts.iter().rev() {
                let lifted = match outer_null {
                    Nullability::Nullable => part.or_null(db),
                    Nullability::Unknown if part.nullability(db) == Nullability::NotNull => {
                        part.with_top_nullability(db, Nullability::Unknown)
                    }
                    _ => part,
                };
                work.push(lifted);
            }
        } else {
            out.push(cur);
        }
    }
    out
}

/// Nullability strength of an upper-bound intersection meet.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum MeetNullability {
    /// At least one component definitely excludes `null`; every component is
    /// tightened to non-null (`T & Any` for unbounded type parameters).
    DefinitelyNotNull,
    /// No component definitely excludes `null`, no platform bound appears, and
    /// at least one component is an unbounded `NotNull` type parameter (`T`).
    /// Top-level intersection stays `NotNull` (`T & U`, not `(T & U)?`), but
    /// unbounded type-parameter components are not forced into `T & Any`.
    UnboundedNotNull,
    /// No component excludes `null` and at least one platform bound appears.
    Unknown,
    /// Every component is explicitly `Nullable`.
    Nullable,
}

impl MeetNullability {
    fn top_nullability(self) -> Nullability {
        match self {
            Self::DefinitelyNotNull | Self::UnboundedNotNull => Nullability::NotNull,
            Self::Unknown => Nullability::Unknown,
            Self::Nullable => Nullability::Nullable,
        }
    }
}

/// Meet nullability of upper bounds: `DefinitelyNotNull < UnboundedNotNull <
/// Unknown < Nullable`.
fn meet_nullability<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    components: &[Type<'db>],
) -> MeetNullability {
    let mut has_unknown = false;
    let mut all_explicitly_nullable = true;
    for &ty in components {
        match ty.nullability(db) {
            Nullability::NotNull
                if !vlie_type_hierarchy::kotlin_nullability::holds_null(db, view, ty) =>
            {
                return MeetNullability::DefinitelyNotNull;
            }
            Nullability::NotNull => {
                all_explicitly_nullable = false;
            }
            Nullability::Unknown => {
                has_unknown = true;
                all_explicitly_nullable = false;
            }
            Nullability::Nullable => {}
        }
    }
    if has_unknown {
        MeetNullability::Unknown
    } else if all_explicitly_nullable {
        MeetNullability::Nullable
    } else {
        MeetNullability::UnboundedNotNull
    }
}

/// Tightens `ty`'s nullability to `meet` so every component of a
/// definitely-non-null or platform intersection proves the corresponding
/// supertype in `SubtypeChecker`, without turning unbounded `T & U` into
/// `(T & Any) & (U & Any)`.
fn normalize_component_nullability<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
    meet: MeetNullability,
) -> Type<'db> {
    match meet {
        MeetNullability::DefinitelyNotNull => {
            if ty.nullability(db) != Nullability::NotNull
                || vlie_type_hierarchy::kotlin_nullability::holds_null(db, view, ty)
            {
                vlie_type_hierarchy::kotlin_nullability::non_null(db, view, ty)
            } else {
                ty
            }
        }
        MeetNullability::Unknown => {
            if ty.nullability(db) == Nullability::Nullable {
                ty.with_top_nullability(db, Nullability::Unknown)
            } else {
                ty
            }
        }
        MeetNullability::UnboundedNotNull | MeetNullability::Nullable => ty,
    }
}
