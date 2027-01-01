// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Post-solve declared-bound verification for Kotlin inference sessions
//! (`REQ-6055`).

use vlie_salsa::Db;
use vlie_type_model::{InferVarId, Type};

use crate::{has_unreadable_bounds, reduce_ground_kotlin};
use vlie_inference_constraints::bounds::{BoundKind, BoundSource};
use vlie_inference_constraints::{Constraint, InferenceSession, Rel};

/// Verifies each variable's solved approximated instantiation (or concrete
/// call-site bounds when incorporation stopped early on a declared-bound
/// failure) against its concrete resolved declared upper bounds after full
/// Kotlin completion, recording each distinct violating type parameter at
/// most once (`K10005`, `REQ-6055`).
pub(super) fn check_solved_bounds<'db>(db: &'db dyn Db, sess: &mut InferenceSession<'db>) {
    if !sess.inconsistent {
        let mut violations: Vec<(InferVarId, Constraint<'db>)> = Vec::new();
        for var in sess.vars() {
            let Some(inst) = var.instantiation else {
                continue;
            };
            let solved = sess.substitute(db, inst);
            if contains_unresolved_type(db, solved)
                || !sess.is_ground(db, solved)
                || has_unreadable_bounds(db, solved)
            {
                continue;
            }
            for bound in &var.bounds.upper {
                if !bound.source.is_from_declared_bound() {
                    continue;
                }
                let expected = sess.substitute(db, bound.ty);
                if contains_unresolved_type(db, expected)
                    || !sess.is_ground(db, expected)
                    || has_unreadable_bounds(db, expected)
                {
                    continue;
                }
                let check = Constraint {
                    lhs: solved,
                    rhs: expected,
                    rel: Rel::Subtype,
                    source: BoundSource::DeclaredBound,
                };
                if !reduce_ground_kotlin(db, sess.view, check) {
                    violations.push((var.id, check));
                    break;
                }
            }
        }
        if !violations.is_empty() {
            sess.inconsistent = true;
            for (id, check) in violations {
                sess.record_declared_bound_violation(id);
                sess.failure.get_or_insert(check);
            }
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
    let mut extra_violations: Vec<InferVarId> = Vec::new();
    for var in sess.vars() {
        if sess.declared_bound_violations.contains(&var.id) {
            continue;
        }
        let mut candidates: Vec<Type<'db>> = Vec::new();
        if let Some(inst) = var.instantiation {
            candidates.push(sess.substitute(db, inst));
        }
        for b in var.bounds.equal.iter().chain(&var.bounds.lower) {
            if !b.source.is_from_declared_bound() {
                candidates.push(sess.substitute(db, b.ty));
            }
        }
        let mut declared_uppers: Vec<Type<'db>> = var
            .bounds
            .upper
            .iter()
            .filter(|b| b.source.is_from_declared_bound())
            .map(|b| sess.substitute(db, b.ty))
            .collect();
        for b in sess.queued_bounds_for(var.id) {
            match b.kind {
                BoundKind::Equal | BoundKind::Lower if !b.source.is_from_declared_bound() => {
                    candidates.push(sess.substitute(db, b.ty));
                }
                BoundKind::Upper if b.source.is_from_declared_bound() => {
                    declared_uppers.push(sess.substitute(db, b.ty));
                }
                _ => {}
            }
        }
        let mut violated = false;
        for &candidate in &candidates {
            if contains_unresolved_type(db, candidate)
                || !sess.is_ground(db, candidate)
                || has_unreadable_bounds(db, candidate)
            {
                continue;
            }
            for &expected in &declared_uppers {
                if contains_unresolved_type(db, expected)
                    || !sess.is_ground(db, expected)
                    || has_unreadable_bounds(db, expected)
                {
                    continue;
                }
                let check = Constraint {
                    lhs: candidate,
                    rhs: expected,
                    rel: Rel::Subtype,
                    source: BoundSource::DeclaredBound,
                };
                if !reduce_ground_kotlin(db, sess.view, check) {
                    violated = true;
                    break;
                }
            }
            if violated {
                break;
            }
        }
        if violated {
            extra_violations.push(var.id);
        }
    }
    for id in extra_violations {
        sess.record_declared_bound_violation(id);
    }
}

pub use vlie_inference_constraints::contains_unresolved_type;
