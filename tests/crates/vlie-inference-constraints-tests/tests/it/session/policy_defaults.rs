// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a policy that answers only the required questions stands for: none of
//! Java's or K2's own rules.

use vlie_declaration_index::ClassViewKey;
use vlie_inference_constraints::{
    Bound, CompletionMode, Constraint, InferVar, InferencePolicy, InferenceSession, Reduced,
    Resolution, StepSet,
};
use vlie_salsa::{Db, TestDb};
use vlie_type_model::{InferVarId, Type};

use crate::scripted::{CALL, below, bounds, class, fixed, session};

/// Answers every constraint with `holds` and every variable with its first
/// bound.
struct Required {
    holds: bool,
}

impl<'db> InferencePolicy<'db> for Required {
    fn initial_bounds(
        &self,
        _db: &'db dyn Db,
        _var: &InferVar<'db>,
        _declared: &[Type<'db>],
    ) -> Vec<Bound<'db>> {
        Vec::new()
    }

    fn reduce(
        &self,
        _db: &'db dyn Db,
        _sess: &InferenceSession<'db>,
        c: Constraint<'db>,
        out: &mut Reduced<'db>,
    ) -> bool {
        out.push_bound(InferVarId::new(0), Bound::lower(c.lhs, c.source));
        self.holds
    }

    fn next_to_fix(
        &self,
        _db: &'db dyn Db,
        sess: &InferenceSession<'db>,
    ) -> Option<(InferVarId, StepSet)> {
        sess.open_vars().next().map(|v| (v.id, StepSet::All))
    }

    fn resolve(
        &self,
        _db: &'db dyn Db,
        _sess: &InferenceSession<'db>,
        var: &InferVar<'db>,
        _steps: StepSet,
    ) -> Resolution<'db> {
        let first = var.bounds.all().next();
        first.map_or(Resolution::NoBound, |b| Resolution::Solved(b.ty))
    }

    fn approximate(
        &self,
        _db: &'db dyn Db,
        _sess: &InferenceSession<'db>,
        _var: &InferVar<'db>,
        t: Type<'db>,
    ) -> Type<'db> {
        t
    }
}

#[test]
fn a_reduction_needs_no_unchecked_conversion() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    for holds in [true, false] {
        let (sess, [a], _) = session(db);
        let policy = Required { holds };
        for before in [true, false] {
            let mut out = Reduced::default();
            let mut unchecked = before;
            let reduced = policy.reduce_with(db, &sess, below(s, t), &mut out, &mut unchecked);
            assert_eq!(reduced, holds);
            assert_eq!(out.bounds, [(a, Bound::lower(s, CALL))]);
            assert_eq!(unchecked, before);
        }
    }
}

/// K2 reports no upper bounds without a greatest lower bound and derives no
/// equality from two of them, which are javac's rules.
#[test]
fn any_two_upper_bounds_are_compatible_and_imply_nothing() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let policy = Required { holds: true };
    assert!(policy.upper_bounds_compatible(db, ClassViewKey::POOL, &[s], t));
    assert!(
        policy
            .upper_bounds_imply(db, ClassViewKey::POOL, s, t)
            .is_empty()
    );
}

#[test]
fn a_solve_retries_checks_and_incorporates_nothing_of_its_own() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let (mut sess, [a, b], _) = session(db);
    let policy = Required { holds: true };
    let var = sess.var(a).expect("registered").clone();
    assert_eq!(policy.fresh_type_variable(db, &sess, &var), None);
    assert_eq!(policy.fresh_cycle_instantiations(db, &sess, &var), None);

    let bound = Bound::lower(t, CALL);
    sess.push_bound(a, bound);
    sess.solve(db, &policy, CompletionMode::Full);
    assert_eq!(fixed(&sess, a), Some(t));
    // Fixing `a` recorded no equality beside its own bound.
    assert_eq!(bounds(&sess, a), [bound]);
    // No declared bound is checked, whatever the instantiations are.
    assert_eq!(fixed(&sess, b), Some(Type::new_error(db)));
    assert!(sess.declared_bound_violations.is_empty());
    assert!(!sess.inconsistent);
}
