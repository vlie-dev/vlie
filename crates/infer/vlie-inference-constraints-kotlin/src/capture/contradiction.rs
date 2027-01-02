// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Contradiction-preserving guard for Kotlin captured-type approximation.
//!
//! Approximating a solved variable's captured type is rejected (keeping the
//! original captured type) whenever doing so breaks a bound on that variable,
//! breaks a dependent constraint on any other variable (open, `left_open`, or
//! fixed), or makes pending fork points unsatisfiable while the original type
//! remains consistent.

use vlie_salsa::Db;
use vlie_type_model::Type;

use crate::KotlinPolicy;
use crate::ground::reduce_ground_kotlin;
use vlie_inference_constraints::bounds::{Bound, BoundKind};
use vlie_inference_constraints::forks::check_fork_satisfiability;
use vlie_inference_constraints::{Constraint, InferVar, InferenceSession, Rel};

/// What `bound`, read as `bound_ty`, says of `var_ty`, the type of its
/// variable.
fn bound_constraint<'db>(
    bound: &Bound<'db>,
    var_ty: Type<'db>,
    bound_ty: Type<'db>,
) -> Constraint<'db> {
    let (lhs, rhs, rel) = match bound.kind {
        BoundKind::Lower => (bound_ty, var_ty, Rel::Subtype),
        BoundKind::Upper => (var_ty, bound_ty, Rel::Subtype),
        BoundKind::Equal => (var_ty, bound_ty, Rel::Equal),
    };
    Constraint {
        lhs,
        rhs,
        rel,
        source: bound.source,
    }
}

/// Returns `true` when instantiating `var` to `candidate` instead of
/// `original` breaks any bound of `var`, any cross-variable constraint in
/// `sess` (including fixed and `left_open` variables), or any pending fork
/// point that `original` satisfies.
pub(super) fn approximation_introduces_contradiction<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    original: Type<'db>,
    candidate: Type<'db>,
) -> bool {
    let mut has_non_ground = false;
    for bound in var.bounds.all() {
        let with = |ty| bound_constraint(bound, ty, sess.replace_var(db, bound.ty, var.id, ty));
        let (kept, approximated) = (with(original), with(candidate));
        let ground = |c: &Constraint<'db>| sess.is_ground(db, c.lhs) && sess.is_ground(db, c.rhs);
        if !ground(&kept) || !ground(&approximated) {
            has_non_ground = true;
        } else if reduce_ground_kotlin(db, sess.view, kept)
            && !reduce_ground_kotlin(db, sess.view, approximated)
        {
            return true;
        }
    }

    if sess.inconsistent {
        return false;
    }

    let mentioned_elsewhere = sess.vars().iter().any(|other| {
        other.id != var.id
            && (other.bounds.all().any(|b| sess.mentions(db, b.ty, var.id))
                || other
                    .instantiation
                    .is_some_and(|inst| sess.mentions(db, inst, var.id)))
    });
    if !has_non_ground && !mentioned_elsewhere && !sess.has_pending_work() {
        return false;
    }

    trial_stays_consistent(db, sess, var, original)
        && !trial_stays_consistent(db, sess, var, candidate)
}

/// Clones `sess`, fixes `var` to `ty`, which rewrites every dependent bound of
/// the open variables, re-checks `var`'s own bounds and every dependent bound
/// of the variables fixed before it, drains incorporation, probes pending
/// fork-point satisfiability, and reports whether the session remains
/// consistent.
fn trial_stays_consistent<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    ty: Type<'db>,
) -> bool {
    let mut trial = sess.clone();
    trial.fix(db, &KotlinPolicy, var.id, ty);
    if trial.inconsistent || trial.unsettled {
        return false;
    }

    // A fixed variable's instantiation was checked against bounds that
    // mention `var` while `var` was open.
    let fixed = sess.vars().iter().filter(|other| other.id != var.id);
    let fixed = fixed.filter_map(|other| Some((other.instantiation?, other)));
    let dependent = fixed.flat_map(|(inst, other)| {
        let bounds = other.bounds.all().filter(move |bound| {
            sess.mentions(db, bound.ty, var.id) || sess.mentions(db, inst, var.id)
        });
        bounds.map(move |bound| (inst, bound))
    });
    for (var_ty, bound) in var.bounds.all().map(|bound| (ty, bound)).chain(dependent) {
        let var_ty = trial.substitute(db, var_ty);
        let bound_ty = trial.substitute(db, bound.ty);
        if !trial.add_constraint(db, &KotlinPolicy, bound_constraint(bound, var_ty, bound_ty)) {
            return false;
        }
    }

    trial.incorporate(db, &KotlinPolicy);
    check_fork_satisfiability(&mut trial, db, &KotlinPolicy);
    !trial.inconsistent && !trial.unsettled
}
