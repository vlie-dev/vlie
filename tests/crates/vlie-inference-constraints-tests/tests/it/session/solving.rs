// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The solve loop: the order variables are fixed in, the step sets each is
//! tried with, and what stands for one that can't be resolved.

use vlie_inference_constraints::{Bound, BoundSource, CompletionMode, StepSet};
use vlie_salsa::TestDb;
use vlie_type_model::Type;

use crate::scripted::{CALL, Scripted, array, below, bounds, class, fixed, same, seen, session};

/// javac tries `EQ`, then `EQ_LOWER`, then every step
/// (`GraphInferenceSteps`).
#[test]
fn a_variable_is_tried_with_wider_step_sets_until_one_applies() {
    use StepSet::{All, Eq, EqLower};
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    for (bound, steps) in [
        (Bound::equal(t, CALL), vec![Eq]),
        (Bound::lower(t, CALL), vec![Eq, EqLower]),
        (Bound::upper(t, CALL), vec![Eq, EqLower, All]),
    ] {
        let (mut sess, [a], _) = session(db);
        let policy = Scripted::default();
        sess.push_bound(a, bound);
        sess.solve(db, &policy, CompletionMode::Full);
        assert_eq!(fixed(&sess, a), Some(t), "{bound:?}");
        let tried: Vec<_> = policy.resolved.take().into_iter().collect();
        let expected: Vec<_> = steps.into_iter().map(|s| (a, s)).collect();
        assert_eq!(tried, expected, "{bound:?}");
    }
}

#[test]
fn a_variable_is_what_the_policy_approximates_its_solution_to() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let (mut sess, [a], _) = session(db);
    let policy = Scripted {
        approximated: vec![(s, t)],
        ..Scripted::default()
    };
    sess.push_bound(a, Bound::lower(s, CALL));
    sess.solve(db, &policy, CompletionMode::Full);
    assert_eq!(fixed(&sess, a), Some(t));
}

#[test]
fn a_fixed_variable_makes_the_next_ones_bounds_proper() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let (mut sess, [a, b, c], [ta, tb, _]) = session(db);
    let policy = Scripted {
        order: vec![c, b, a],
        ..Scripted::default()
    };
    for c in [below(t, tb), same(ta, array(db, tb))] {
        assert!(sess.add_constraint(db, &policy, c));
    }
    sess.push_bound(c, Bound::lower(array(db, ta), CALL));
    let policy = Scripted {
        order: vec![b, a, c],
        ..policy
    };
    sess.solve(db, &policy, CompletionMode::Full);
    let array_t = array(db, t);
    assert_eq!(
        [a, b, c].map(|id| fixed(&sess, id)),
        [Some(array_t), Some(t), Some(array(db, array_t))]
    );
    let order: Vec<_> = policy.fixations.take().iter().map(|(id, _)| *id).collect();
    assert_eq!(order, [b, a, c]);
}

/// A missing fact must not become a wrong one: JLS 18.1.3's implicit `Object`
/// bound isn't there to take.
#[test]
fn a_variable_nothing_says_anything_of_is_an_error_type() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let (mut sess, [a, b], [ta, _]) = session(db);
    let policy = Scripted::default();
    sess.push_bound(b, Bound::lower(array(db, ta), CALL));
    sess.push_bound(b, Bound::lower(t, CALL));
    sess.solve(db, &policy, CompletionMode::Full);
    let error = Type::new_error(db);
    assert_eq!(fixed(&sess, a), Some(error));
    assert!(!sess.inconsistent && sess.failure.is_none());
    // It is no bound of anything, so `β` still has its own.
    assert!(bounds(&sess, a).is_empty());
    assert!(bounds(&sess, b).contains(&Bound::lower(t, CALL)));
}

#[test]
fn a_contradicted_system_still_gives_every_variable_a_type() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let (mut sess, [a, b, c], _) = session(db);
    let policy = Scripted::default();
    sess.push_bound(b, Bound::lower(t, CALL));
    sess.incorporate(db, &policy);
    let failed = below(s, t);
    assert!(!sess.add_constraint(db, &policy, failed));
    sess.push_bound(c, Bound::lower(t, CALL));
    sess.solve(db, &policy, CompletionMode::Full);
    assert!(sess.inconsistent);
    assert_eq!(sess.failure.map(seen), Some(seen(failed)));
    let error = Type::new_error(db);
    // The bound of `γ` came after the contradiction, and nothing reads it.
    assert_eq!(
        [a, b, c].map(|id| fixed(&sess, id)),
        [Some(error), Some(t), Some(error)]
    );
}

#[test]
fn a_solved_session_solves_again_to_the_same_answer() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let (mut sess, [a], _) = session(db);
    let policy = Scripted::default();
    sess.push_bound(a, Bound::lower(s, CALL));
    sess.solve(db, &policy, CompletionMode::Full);
    policy.resolved.take();
    sess.push_bound(a, Bound::lower(t, BoundSource::ExpectedType));
    sess.solve(db, &policy, CompletionMode::Full);
    assert_eq!(fixed(&sess, a), Some(s));
    assert!(policy.resolved.take().is_empty());
}
