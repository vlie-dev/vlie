// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Post-solve declared-bound verification for Kotlin inference sessions
//! (`REQ-6055`).

use vlie_salsa::Db;
use vlie_type_model::{InferVarId, Type};

use crate::ground::reduce_ground_kotlin;
use vlie_inference_constraints::bounds::{Bound, BoundKind, BoundSource};
use vlie_inference_constraints::{
    Constraint, InferVar, InferenceSession, Rel, contains_unresolved_type,
};

/// Verifies each variable's solved approximated instantiation (or concrete
/// call-site bounds when incorporation stopped early on a declared-bound
/// failure) against its concrete resolved declared upper bounds after full
/// Kotlin completion, recording each distinct violating type parameter at
/// most once (`K10005`, `REQ-6055`).
pub(crate) fn check_solved_bounds<'db>(db: &'db dyn Db, sess: &mut InferenceSession<'db>) {
    if !sess.inconsistent {
        let violations: Vec<(InferVarId, Constraint<'db>)> = sess
            .vars()
            .iter()
            .filter_map(|var| {
                let uppers = var.bounds.upper.iter().filter(|b| is_declared_upper(b));
                Some((
                    var.id,
                    declared_bound_violation(db, sess, &[var.instantiation?], uppers)?,
                ))
            })
            .collect();
        for (id, check) in violations {
            sess.inconsistent = true;
            sess.record_declared_bound_violation(id);
            sess.failure.get_or_insert(check);
        }
        return;
    }

    if !sess
        .failure
        .is_some_and(|c| c.source.is_from_declared_bound())
    {
        return;
    }

    // Incorporation halts on the first declared-bound contradiction. Inspect
    // remaining variables whose concrete non-declared lower/equal bounds (in
    // their bound sets or still queued) violate a concrete declared upper
    // bound so each distinct violating parameter is recorded once (`REQ-6055`).
    let violating: Vec<InferVarId> = sess
        .vars()
        .iter()
        .filter(|var| violates_declared_bound_early(db, sess, var))
        .map(|var| var.id)
        .collect();
    for id in violating {
        sess.record_declared_bound_violation(id);
    }
}

/// Whether what the call says of `var` violates one of its declared bounds,
/// in a session whose incorporation stopped early.
fn violates_declared_bound_early<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
) -> bool {
    let bounds: Vec<Bound<'db>> = var
        .bounds
        .all()
        .copied()
        .chain(sess.queued_bounds_for(var.id))
        .collect();
    let candidates: Vec<Type<'db>> = var
        .instantiation
        .into_iter()
        .chain(
            bounds
                .iter()
                .filter(|b| b.kind != BoundKind::Upper && !b.source.is_from_declared_bound())
                .map(|b| b.ty),
        )
        .collect();
    let uppers = bounds.iter().filter(|b| is_declared_upper(b));
    declared_bound_violation(db, sess, &candidates, uppers).is_some()
}

fn is_declared_upper(bound: &Bound<'_>) -> bool {
    bound.kind == BoundKind::Upper && bound.source.is_from_declared_bound()
}

/// The check that fails of a type of `candidates` against a bound of `uppers`,
/// among the types whose parts are all known.
fn declared_bound_violation<'a, 'db: 'a>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    candidates: &[Type<'db>],
    uppers: impl Iterator<Item = &'a Bound<'db>>,
) -> Option<Constraint<'db>> {
    let known = |ty: Type<'db>| {
        let ty = sess.substitute(db, ty);
        (sess.is_ground(db, ty) && !contains_unresolved_type(db, ty)).then_some(ty)
    };
    let candidates: Vec<Type<'db>> = candidates.iter().filter_map(|ty| known(*ty)).collect();
    uppers
        .filter_map(|bound| known(bound.ty))
        .flat_map(|rhs| {
            candidates.iter().map(move |lhs| Constraint {
                lhs: *lhs,
                rhs,
                rel: Rel::Subtype,
                source: BoundSource::DeclaredBound,
            })
        })
        .find(|check| !reduce_ground_kotlin(db, sess.view, *check))
}
