// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reduction against a nullable inference variable, `α?`.

use rustc_hash::FxHashSet;
use vlie_salsa::Db;
use vlie_type_hierarchy::kotlin_nullability;
use vlie_type_model::{InferVarId, Nullability, Type, TypeKind};

use vlie_inference_constraints::bounds::{Bound, BoundSource};
use vlie_inference_constraints::constraints::has_unreadable_bounds;
use vlie_inference_constraints::{Constraint, InferenceSession, Reduced, Rel};

/// Reduce a constraint with Kotlin's `α?` on one side, or answer `None` for
/// any other. `S <: α?` holds for `null` whatever `α` is, so it bounds `α` by
/// the non-null part of `S`; `α? <: T` needs a `T` that takes `null` and
/// bounds `α` by it; and an equality is both. Two variables bound each other
/// as they are written.
pub(crate) fn reduce_nullable_variable<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    c: Constraint<'db>,
    out: &mut Reduced<'db>,
) -> Option<bool> {
    let holds = match (
        sess.nullable_var_of(db, c.lhs),
        sess.nullable_var_of(db, c.rhs),
    ) {
        (None, None) => return None,
        // Two nullable variables relate as the variables do.
        (Some(a), Some(b)) => {
            let b = sess.var_type(db, b);
            out.push_bound(
                a,
                match c.rel {
                    Rel::Equal => Bound::equal(b, c.source),
                    Rel::Subtype | Rel::SubtypeUnchecked | Rel::Compatible => {
                        Bound::upper(b, c.source)
                    }
                },
            );
            true
        }
        (Some(var), None) if c.rel == Rel::Equal => {
            equate_nullable(db, sess, (var, c.lhs), c.rhs, c.source, out)
        }
        (None, Some(var)) if c.rel == Rel::Equal => {
            equate_nullable(db, sess, (var, c.rhs), c.lhs, c.source, out)
        }
        (Some(var), None) => bound_nullable_above(db, sess, (var, c.lhs), c.rhs, c.source, out),
        (None, Some(var)) => {
            match sess.var_of(db, c.lhs) {
                // Keep `β <: α?` as an upper bound on `β` rather than stripping
                // `?` from the open variable `β`: when `β` receives a nullable
                // lower bound `S? <: β` or fixes to `S?`, incorporation derives
                // `S? <: α?` -> `S <: α` instead of leaking `S?` into `α`.
                Some(below) => out.push_bound(below, Bound::upper(c.rhs, c.source)),
                None => {
                    let lower = kotlin_nullability::non_null(db, sess.view, c.lhs);
                    out.push_bound(var, Bound::lower(lower, c.source));
                }
            }
            true
        }
    };
    Some(holds)
}

/// Whether `null` is a value of `ty` whatever its type variables are, as K2
/// asks with `Nothing? <: ty`. A type parameter that can hold `null` takes
/// none, since it can be a type without it too, and a captured type takes what
/// its lower bound takes. An open variable can become a type that takes it.
fn takes_null<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    let mut work = vec![ty];
    let mut seen = FxHashSet::default();
    while let Some(ty) = work.pop() {
        db.unwind_if_revision_cancelled();
        if !seen.insert(ty) || ty.nullability(db) != Nullability::NotNull {
            continue;
        }
        match ty.kind(db) {
            TypeKind::InferVar { .. } | TypeKind::Error => {}
            TypeKind::Flexible { upper, .. } => work.push(*upper),
            TypeKind::Captured {
                lower: Some(lower), ..
            } => work.push(*lower),
            TypeKind::Intersection(parts) => work.extend(parts.iter().copied()),
            _ if has_unreadable_bounds(db, ty) => {}
            _ => return false,
        }
    }
    true
}

/// Relates `nullable`, the variable `α` and its type `α?`, to the type
/// `other` it equals.
fn equate_nullable<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    nullable: (InferVarId, Type<'db>),
    other: Type<'db>,
    source: BoundSource,
    out: &mut Reduced<'db>,
) -> bool {
    if !takes_null(db, other) {
        return false;
    }
    let (var, nullable) = nullable;
    match sess.var_of(db, other) {
        Some(other) => {
            bound_nullable_below(db, other, nullable, source, out);
            // Store the reverse relation on β while it is open.
            // `β <: α?` cannot become `β <: α`: β may itself be
            // nullable, even if α has a declared non-null bound.
            out.push_bound(other, Bound::upper(nullable, source));
        }
        None => {
            out.push_bound(var, Bound::upper(other, source));
            let lower = kotlin_nullability::non_null(db, sess.view, other);
            out.push_bound(var, Bound::lower(lower, source));
        }
    }
    true
}

/// Bounds `nullable`, the variable `α` and its type `α?`, by its supertype
/// `upper`.
fn bound_nullable_above<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    nullable: (InferVarId, Type<'db>),
    mut upper: Type<'db>,
    source: BoundSource,
    out: &mut Reduced<'db>,
) -> bool {
    while let TypeKind::Captured {
        lower: Some(lower), ..
    } = upper.kind(db)
    {
        db.unwind_if_revision_cancelled();
        // A captured contravariant argument accepts every subtype of
        // its actual lower bound, including nullable values. Preserve
        // outer nullability when unfolding `CAP?`.
        upper = if upper.nullability(db) == Nullability::Nullable {
            lower.or_null(db)
        } else {
            *lower
        };
    }
    let (var, nullable) = nullable;
    if let Some(other) = sess.nullable_var_of(db, upper) {
        let other = sess.var_type(db, other);
        out.push_bound(var, Bound::upper(other, source));
        return true;
    }
    if !takes_null(db, upper) {
        return false;
    }
    match sess.var_of(db, upper) {
        Some(above) => bound_nullable_below(db, above, nullable, source, out),
        None => out.push_bound(var, Bound::upper(upper, source)),
    }
    true
}

/// Bounds the variable `above` from below by `nullable`, a type `α?`.
fn bound_nullable_below<'db>(
    db: &'db dyn Db,
    above: InferVarId,
    nullable: Type<'db>,
    source: BoundSource,
    out: &mut Reduced<'db>,
) {
    out.push_bound(above, Bound::lower(nullable, source));
    // `Nothing? <: α? <: β` holds for every `α`, so `β` must be
    // nullable even if `β` fixes before `α` does.
    let null = Type::new_never(db, Nullability::Nullable);
    out.push_bound(above, Bound::lower(null, source));
}
