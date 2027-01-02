// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin's reduction of a constraint to bounds and fork points.

use vlie_salsa::{Db, WellKnownType};
use vlie_type_hierarchy::kotlin_nullability;
use vlie_type_model::{Nullability, Type, TypeKind};
use vlie_type_relations::subtype_checker::glb;
use vlie_type_views::function_class::function_class;

use vlie_inference_constraints::constraints::{
    ReductionOptions, reduce_structural, reduce_var_bound,
};
use vlie_inference_constraints::{Constraint, InferenceSession, Reduced, Rel};

use crate::forks::{flatten_intersection, reduce_fork_candidates, reduce_multi_bound_type_param};
use crate::ground::reduce_ground_kotlin;
use crate::nullable::reduce_nullable_variable;
use crate::{KotlinPolicy, literal};

const KOTLIN_REDUCTION: ReductionOptions = ReductionOptions {
    declaration_site_variance: true,
    strict_wildcard_containment: false,
    skip_nested_functional_return: false,
};

/// Reduces `c` to bounds and fork points in `out`. `false` when it can't hold.
pub(crate) fn reduce<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    c: Constraint<'db>,
    out: &mut Reduced<'db>,
) -> bool {
    // Two types are equal when each is a subtype of the other, which says
    // of `T` in `T & Any` what it is and that it can hold null.
    if c.rel == Rel::Equal
        && (non_null_variable(db, c.lhs).is_some() || non_null_variable(db, c.rhs).is_some())
    {
        return [(c.lhs, c.rhs), (c.rhs, c.lhs)]
            .into_iter()
            .all(|(lhs, rhs)| {
                let rel = Rel::Subtype;
                reduce(db, sess, Constraint { lhs, rhs, rel, ..c }, out)
            });
    }
    // `T & Any` is below a type exactly where `T` is below that type made
    // nullable, and the variable of another `U & Any` is that type's.
    if let Some(lhs) = non_null_variable(db, c.lhs) {
        let rhs = non_null_variable(db, c.rhs).unwrap_or(c.rhs);
        let rhs = rhs.or_null(db);
        return reduce(db, sess, Constraint { lhs, rhs, ..c }, out);
    }
    reduce_core(db, sess, c, out)
}

/// The variable `α` of the definitely non-null type `α & Any`.
pub(crate) fn non_null_variable<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<Type<'db>> {
    let TypeKind::Intersection(parts) = ty.kind(db) else {
        return None;
    };
    match &**parts {
        [variable, any]
            if any.is_bare(db, WellKnownType::KotlinAny)
                && matches!(variable.kind(db), TypeKind::InferVar { .. }) =>
        {
            Some(*variable)
        }
        _ => None,
    }
}

/// Reduction after Kotlin's pre-rewrite arms (`TypeParam <: α?`, `T & Any`).
fn reduce_core<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    c: Constraint<'db>,
    out: &mut Reduced<'db>,
) -> bool {
    // `Error` carries no information; constraining on it would let a
    // missing fact masquerade as a bound.
    if matches!(c.lhs.kind(db), TypeKind::Error) || matches!(c.rhs.kind(db), TypeKind::Error) {
        return true;
    }
    if c.lhs == c.rhs {
        return true;
    }

    let is_ground = sess.is_ground(db, c.lhs) && sess.is_ground(db, c.rhs);

    // Kotlin has no primitive/boxed split or raw types at the type level,
    // so compatibility and incorporation subtyping are plain subtyping for
    // non-ground constraints.
    let c = if matches!(c.rel, Rel::Compatible | Rel::SubtypeUnchecked) && !is_ground {
        Constraint {
            rel: Rel::Subtype,
            ..c
        }
    } else {
        c
    };

    if let Some(holds) = reduce_nullable_variable(db, sess, c, out) {
        return holds;
    }
    let c = with_platform_ends(db, sess, c);
    if reduce_var_bound(db, sess, c, out) {
        return true;
    }
    if let Some(holds) = literal::reduce_integer_literal(db, sess, c, is_ground, out) {
        return holds;
    }

    // The lower end of a flexible type suffices for subtyping, even
    // when a derived constraint still contains open variables.
    if c.rel == Rel::Subtype
        && let TypeKind::Flexible { lower, .. } = c.lhs.kind(db)
    {
        return reduce(db, sess, Constraint { lhs: *lower, ..c }, out);
    }
    if c.rel == Rel::Subtype
        && let TypeKind::Flexible { upper, .. } = c.rhs.kind(db)
    {
        return reduce(db, sess, Constraint { rhs: *upper, ..c }, out);
    }

    if nullability_mismatch(db, c) {
        return false;
    }
    if is_ground {
        return reduce_ground_kotlin(db, sess.view, c);
    }
    if let Some(holds) = reduce_intersection(db, sess, c, out) {
        return holds;
    }

    // A Kotlin function type is the nominal class `kotlin.FunctionN` (or
    // `kotlin.coroutines.SuspendFunctionN`), so relating a function type
    // against a nominal class, interface, or declared type parameter lowers
    // the function side to its function class before bound reduction or
    // nominal structural reduction (`SPC-0510`, `SPC-0570`).
    match (c.lhs.kind(db), c.rhs.kind(db)) {
        (TypeKind::Applied { .. } | TypeKind::TypeParam { .. }, TypeKind::Function { .. }) => {
            return function_class(db, sess.view, c.rhs)
                .is_some_and(|rhs| reduce_core(db, sess, Constraint { rhs, ..c }, out));
        }
        (TypeKind::Function { .. }, TypeKind::Applied { .. }) => {
            return function_class(db, sess.view, c.lhs)
                .is_some_and(|lhs| reduce_core(db, sess, Constraint { lhs, ..c }, out));
        }
        _ => {}
    }

    // K2 fork point on a declared type parameter LHS with sibling or
    // multiple upper bounds (`S <: rhs`): collect transitive class bounds
    // iteratively with a cycle guard and fork when two or more satisfy
    // `rhs`.
    if c.rel == Rel::Subtype
        && let TypeKind::TypeParam { owner, index } = c.lhs.kind(db)
        && matches!(
            c.rhs.kind(db),
            TypeKind::Applied { .. } | TypeKind::Array(_)
        )
        && let Some(holds) = reduce_multi_bound_type_param(db, sess, *owner, *index, c, out)
    {
        return holds;
    }

    // A Java array is an `Any` to Kotlin.
    if c.rel == Rel::Subtype
        && matches!(c.lhs.kind(db), TypeKind::Array(_))
        && c.rhs.is_bare(db, WellKnownType::KotlinAny)
    {
        return true;
    }

    let mut unchecked = false;
    reduce_structural(
        &KotlinPolicy,
        db,
        sess,
        c,
        KOTLIN_REDUCTION,
        out,
        &mut unchecked,
    )
}

/// `c` with the type across from a platform occurrence `α!` as an interval.
///
/// `α!` admits `S?` through its nullable upper end. K2 describes the precise
/// lower constraint as `(S & Any .. S?) <: α`. Keep both ends: an invariant
/// argument can fix `α` to a non-null `S`, but this argument on its own still
/// informs inference with the actual nullable type.
fn with_platform_ends<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    c: Constraint<'db>,
) -> Constraint<'db> {
    let platform_var =
        |ty: Type<'db>| ty.nullability(db) == Nullability::Unknown && sess.var_of(db, ty).is_some();
    let flexible = |ty: Type<'db>| {
        if kotlin_nullability::holds_null(db, sess.view, ty) {
            Type::new(
                db,
                TypeKind::Flexible {
                    lower: kotlin_nullability::non_null(db, sess.view, ty),
                    upper: ty,
                },
                Nullability::Unknown,
            )
        } else {
            ty
        }
    };
    Constraint {
        lhs: if platform_var(c.rhs) {
            flexible(c.lhs)
        } else {
            c.lhs
        },
        rhs: if c.rel == Rel::Equal && platform_var(c.lhs) {
            flexible(c.rhs)
        } else {
            c.rhs
        },
        ..c
    }
}

/// Whether the nullability of its two sides alone contradicts `c`.
///
/// In Kotlin, a nullable type (`Nothing?`, `String?`, `List<Int>?`) is
/// never a subtype of a concrete non-null type (`Iterable<α>`, `Box<α>`),
/// and concrete types of opposite nullability are never equal.
fn nullability_mismatch<'db>(db: &'db dyn Db, c: Constraint<'db>) -> bool {
    let concrete = |ty: Type<'db>| {
        !matches!(
            ty.kind(db),
            TypeKind::InferVar { .. }
                | TypeKind::TypeParam { .. }
                | TypeKind::Flexible { .. }
                | TypeKind::Captured { .. }
                | TypeKind::Intersection(_)
        )
    };
    let sides = (c.lhs.nullability(db), c.rhs.nullability(db));
    match c.rel {
        Rel::Subtype => sides == (Nullability::Nullable, Nullability::NotNull) && concrete(c.rhs),
        Rel::Equal => {
            matches!(
                sides,
                (Nullability::Nullable, Nullability::NotNull)
                    | (Nullability::NotNull, Nullability::Nullable)
            ) && concrete(c.lhs)
                && concrete(c.rhs)
        }
        Rel::SubtypeUnchecked | Rel::Compatible => false,
    }
}

/// Reduces a subtype constraint with an intersection on a side, or answers
/// `None` for any other.
fn reduce_intersection<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    c: Constraint<'db>,
    out: &mut Reduced<'db>,
) -> Option<bool> {
    if c.rel != Rel::Subtype {
        return None;
    }
    // Decompose a right-hand intersection first (conjunction: `lhs <: Ri`
    // for every component `Ri`) before forking on a left-hand intersection
    // or multi-bounded type parameter.
    if let TypeKind::Intersection(parts) = c.rhs.kind(db) {
        return Some(
            parts
                .iter()
                .all(|part| reduce(db, sess, Constraint { rhs: *part, ..c }, out)),
        );
    }
    let TypeKind::Intersection(parts) = c.lhs.kind(db) else {
        return None;
    };
    // K2 fork point on an intersection LHS (`I1 & ... & In <: rhs`):
    // definitely non-null `T & Any` reduces directly through `T <: rhs?`,
    // while general intersections flatten nested intersections and order
    // right-to-left so smart-cast components added after the declared type
    // (`[declared, narrowed]`) are tried first, matching K2.
    if let [inner, _] = &**parts
        && glb::is_definitely_non_null(db, c.lhs)
    {
        let rhs = c.rhs.or_null(db);
        return Some(reduce(
            db,
            sess,
            Constraint {
                lhs: *inner,
                rhs,
                ..c
            },
            out,
        ));
    }
    let parts = flatten_intersection(db, c.lhs).into_iter().rev();
    Some(reduce_fork_candidates(db, sess, c, parts, out))
}
