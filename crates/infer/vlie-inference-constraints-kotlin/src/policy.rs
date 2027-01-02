// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin's [`InferencePolicy`]: what the shared engine asks of K2's rules.

use std::cmp::Reverse;

use vlie_salsa::Db;
use vlie_type_model::{InferVarId, Type};

use vlie_inference_constraints::bounds::{Bound, BoundSource};
use vlie_inference_constraints::constraints::preferring_proper;
use vlie_inference_constraints::{
    Constraint, InferVar, InferencePolicy, InferenceSession, Reduced, Resolution, StepSet,
    contains_unresolved_type,
};

use crate::ground::is_default_upper_bound;
use crate::{bounds_check, capture, literal, readiness, reduction, resolution};

/// K2 inference policy.
pub struct KotlinPolicy;

impl<'db> InferencePolicy<'db> for KotlinPolicy {
    fn initial_bounds(
        &self,
        db: &'db dyn Db,
        _var: &InferVar<'db>,
        declared: &[Type<'db>],
    ) -> Vec<Bound<'db>> {
        declared
            .iter()
            .filter(|b| !is_default_upper_bound(db, **b))
            .map(|b| Bound::upper(*b, BoundSource::DeclaredBound))
            .collect()
    }

    fn reduce(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        c: Constraint<'db>,
        out: &mut Reduced<'db>,
    ) -> bool {
        reduction::reduce(db, sess, c, out)
    }

    /// K2's `VariableFixationFinder`: fix the variable of greatest
    /// fixation readiness, computed lexicographically across K2's
    /// readiness qualities. Ties go to declaration order, as K2's
    /// `maxByOrNull` chooses the earliest candidate. Among variables without
    /// any proper constraint, one with a proper declared upper bound comes
    /// ahead of a wholly unbounded one.
    fn next_to_fix(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
    ) -> Option<(InferVarId, StepSet)> {
        sess.open_vars()
            .enumerate()
            .max_by_key(|(i, v)| {
                let readiness = readiness::fixation_readiness(db, sess, v);
                let declared_fallback = !readiness.has_proper_constraints
                    && readiness::has_proper_declared_upper_bound(db, sess, v);
                (readiness, declared_fallback, Reverse(*i))
            })
            .map(|(_, v)| (v.id, StepSet::Eq))
    }

    fn resolve(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        var: &InferVar<'db>,
        steps: StepSet,
    ) -> Resolution<'db> {
        resolution::resolve(db, sess, var, steps)
    }

    /// K2 type approximation inside the solver. Integer literal types settle
    /// first: a top-level `IntegerLiteral` to a fitting proper upper bound
    /// (such as `Long` for `val x: Long = id(1)`) or its default
    /// (`Int` / `UInt`), preserving `Nothing?` nullability from lower bounds,
    /// and nested ones recursively. Captured types are then approximated to
    /// their supertype or subtype by position when resolved from lower or
    /// upper bounds, keeping equality solutions captured inside the constraint
    /// system and keeping the captured type when approximation would
    /// contradict a bound.
    fn approximate(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        var: &InferVar<'db>,
        t: Type<'db>,
    ) -> Type<'db> {
        let t = literal::approximate_integer_literal(db, sess, var, t);
        if !preferring_proper(db, sess, &var.bounds.equal).is_empty() {
            return t;
        }
        capture::approximate_captured_type(db, sess, var, t)
    }

    fn check_solved_bounds(&self, db: &'db dyn Db, sess: &mut InferenceSession<'db>) {
        bounds_check::check_solved_bounds(db, sess);
    }

    fn incorporate_fixation(
        &self,
        db: &'db dyn Db,
        sess: &mut InferenceSession<'db>,
        id: InferVarId,
        bound: Bound<'db>,
    ) {
        // K2's NewConstraintSystemImpl.fixVariable incorporates an initial
        // equality before substituting the fixed type. In particular,
        // fixing T to Box<String> must reduce an existing Box<U> <: T.
        // Ground bounds already participate in choosing the instantiation;
        // retain the equality here when it can inform another open variable.
        if !sess.inconsistent
            && !contains_unresolved_type(db, bound.ty)
            && sess.is_ground(db, bound.ty)
            && sess.var(id).is_some_and(|var| {
                var.bounds
                    .all()
                    .any(|b| readiness::mentions_other_open_var(db, sess, b.ty, id))
            })
        {
            sess.push_bound(id, bound);
            sess.incorporate(db, self);
        }
    }
}
