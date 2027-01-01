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
use vlie_type_model::{InferVarId, Type};

use crate::{KotlinPolicy, reduce_ground_kotlin};
use vlie_inference_constraints::bounds::BoundKind;
use vlie_inference_constraints::forks::check_fork_satisfiability;
use vlie_inference_constraints::{Constraint, InferVar, InferenceSession, Rel};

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
    for b in var.bounds.all() {
        let orig_bound = sess.replace_var(db, b.ty, var.id, original);
        let cand_bound = sess.replace_var(db, b.ty, var.id, candidate);
        if sess.is_ground(db, orig_bound) && sess.is_ground(db, cand_bound) {
            let check = |self_ty: Type<'db>, bound_ty: Type<'db>| {
                let (lhs, rhs, rel) = match b.kind {
                    BoundKind::Lower => (bound_ty, self_ty, Rel::Subtype),
                    BoundKind::Upper => (self_ty, bound_ty, Rel::Subtype),
                    BoundKind::Equal => (self_ty, bound_ty, Rel::Equal),
                };
                reduce_ground_kotlin(
                    db,
                    sess.view,
                    Constraint {
                        lhs,
                        rhs,
                        rel,
                        source: b.source,
                    },
                )
            };
            if check(original, orig_bound) && !check(candidate, cand_bound) {
                return true;
            }
        } else {
            has_non_ground = true;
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

    trial_stays_consistent(db, sess, var.id, original)
        && !trial_stays_consistent(db, sess, var.id, candidate)
}

/// Clones `sess`, fixes `id` to `ty`, re-checks `id`'s own bounds and every
/// dependent bound on other variables (open, `left_open`, or fixed), drains
/// incorporation, probes pending fork-point satisfiability, and reports
/// whether the session remains consistent.
fn trial_stays_consistent<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    id: InferVarId,
    ty: Type<'db>,
) -> bool {
    let mut trial = sess.clone();
    trial.fix(db, &KotlinPolicy, id, ty);
    if trial.inconsistent || trial.unsettled {
        return false;
    }

    if let Some(bounds) = sess
        .var(id)
        .map(|v| v.bounds.all().copied().collect::<Vec<_>>())
    {
        for b in bounds {
            let bound_ty = trial.substitute(db, b.ty);
            let (lhs, rhs, rel) = match b.kind {
                BoundKind::Lower => (bound_ty, ty, Rel::Subtype),
                BoundKind::Upper => (ty, bound_ty, Rel::Subtype),
                BoundKind::Equal => (ty, bound_ty, Rel::Equal),
            };
            if !trial.add_constraint(
                db,
                &KotlinPolicy,
                Constraint {
                    lhs,
                    rhs,
                    rel,
                    source: b.source,
                },
            ) {
                return false;
            }
        }
    }

    // Re-check bounds on any other variable (including already-fixed and
    // `left_open` variables) that reference `id`, so cross-variable
    // constraints cannot silently pass when `id` is approximated.
    for other in sess.vars() {
        if other.id == id {
            continue;
        }
        let other_self = match other.instantiation {
            Some(inst) => trial.substitute(db, inst),
            None => trial.var_type(db, other.id),
        };
        for b in other.bounds.all() {
            if !sess.mentions(db, b.ty, id)
                && !other
                    .instantiation
                    .is_some_and(|inst| sess.mentions(db, inst, id))
            {
                continue;
            }
            let bound_ty = trial.substitute(db, b.ty);
            let (lhs, rhs, rel) = match b.kind {
                BoundKind::Lower => (bound_ty, other_self, Rel::Subtype),
                BoundKind::Upper => (other_self, bound_ty, Rel::Subtype),
                BoundKind::Equal => (other_self, bound_ty, Rel::Equal),
            };
            if !trial.add_constraint(
                db,
                &KotlinPolicy,
                Constraint {
                    lhs,
                    rhs,
                    rel,
                    source: b.source,
                },
            ) {
                return false;
            }
        }
    }

    trial.incorporate(db, &KotlinPolicy);
    if trial.inconsistent || trial.unsettled {
        return false;
    }

    check_fork_satisfiability(&mut trial, db, &KotlinPolicy);
    !trial.inconsistent && !trial.unsettled
}
