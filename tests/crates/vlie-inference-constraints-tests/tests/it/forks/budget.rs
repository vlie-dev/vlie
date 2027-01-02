// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How long the search for a consistent combination of branches goes on, and
//! what it says when it stops.

use vlie_inference_constraints::{Bound, CompletionMode, Constraint, KotlinCompletionMode};
use vlie_salsa::{Db, TestDb};
use vlie_type_model::Type;

use super::{FULL, fork};
use crate::scripted::{CALL, Scripted, array, below, bounds, class, fixed, same, session};

/// The most branches one connected component of fork points tries.
const ATTEMPTS: usize = 256;
const PARTIAL: CompletionMode = CompletionMode::Kotlin(KotlinCompletionMode::Partial);

/// `n` constraints that hold for no instantiation, each of its own types.
fn failing<'db>(db: &'db dyn Db, n: usize) -> Vec<Constraint<'db>> {
    let t = class(db, "T");
    (0..n)
        .map(|i| below(class(db, &format!("F{i}")), t))
        .collect()
}

#[test]
fn a_fork_is_contradicted_only_when_every_branch_was_tried() {
    let db = TestDb::new();
    let db = db.db();
    let [s, x] = ["S", "X"].map(|n| class(db, n));
    for (branches, tried, contradicted) in [
        (ATTEMPTS - 1, ATTEMPTS - 1, true),
        (ATTEMPTS, ATTEMPTS, true),
        (ATTEMPTS + 1, ATTEMPTS, false),
    ] {
        for mode in [FULL, PARTIAL] {
            let (mut sess, [a, b], [ta, _]) = session(db);
            let mut policy = Scripted::default();
            sess.push_bound(b, Bound::lower(s, CALL));
            fork(
                &mut sess,
                db,
                &mut policy,
                (x, array(db, ta)),
                failing(db, branches),
            );
            sess.solve(db, &policy, mode);
            let case = (branches, mode);
            let first_pass: Vec<_> = policy.take_reduced();
            // `Partial` probes again once `β` is fixed.
            let passes = if mode == PARTIAL && !contradicted {
                2
            } else {
                1
            };
            assert_eq!(first_pass.len(), passes * tried, "{case:?}");
            assert_eq!(sess.inconsistent, contradicted, "{case:?}");
            assert_eq!(sess.failure.is_some(), contradicted, "{case:?}");
            assert!(!sess.unsettled, "{case:?}");
            // An undecided fork says nothing of any variable, and the others
            // are solved as if it weren't there.
            assert_eq!(fixed(&sess, b), Some(s), "{case:?}");
            assert!(bounds(&sess, a).is_empty(), "{case:?}");
        }
    }
}

#[test]
fn the_last_attempt_can_still_be_the_one_that_holds() {
    let db = TestDb::new();
    let db = db.db();
    let [t, x] = ["T", "X"].map(|n| class(db, n));
    for (before, expected) in [(ATTEMPTS - 1, Some(t)), (ATTEMPTS, None)] {
        let (mut sess, [a], [ta]) = session(db);
        let mut policy = Scripted::default();
        let mut branches = failing(db, before);
        branches.push(same(ta, t));
        fork(&mut sess, db, &mut policy, (x, array(db, ta)), branches);
        sess.solve(db, &policy, FULL);
        let found = expected.unwrap_or(Type::new_error(db));
        assert_eq!(fixed(&sess, a), Some(found), "after {before}");
        assert!(!sess.inconsistent, "after {before}");
    }
}

/// Nine fork points of one component with two branches each, of which the last
/// has none that holds: 512 combinations, of which 256 attempts see few.
#[test]
fn an_entangled_component_shares_one_budget() {
    let db = TestDb::new();
    let db = db.db();
    let forks = 9;
    for mode in [FULL, PARTIAL] {
        let (mut sess, _, [shared]) = session(db);
        let mut policy = Scripted::default();
        for i in 0..forks {
            let own = class(db, &format!("X{i}"));
            let branches = if i + 1 == forks {
                failing(db, 2)
            } else {
                [0, 1]
                    .map(|b| class(db, &format!("B{i}{b}")))
                    .map(|branch| below(shared, branch))
                    .to_vec()
            };
            fork(
                &mut sess,
                db,
                &mut policy,
                (own, array(db, shared)),
                branches,
            );
        }
        sess.solve(db, &policy, mode);
        assert_eq!(policy.take_reduced().len(), ATTEMPTS, "{mode:?}");
        assert!(!sess.inconsistent && !sess.unsettled, "{mode:?}");
        assert!(sess.failure.is_none(), "{mode:?}");
        assert!(sess.vars()[0].bounds.is_empty(), "{mode:?}");
    }
}

/// Ten independent fork points, each with enough failing branches before the
/// one that holds to take more than a tenth of a budget.
#[test]
fn independent_forks_have_a_budget_each() {
    let db = TestDb::new();
    let db = db.db();
    let [t, x] = ["T", "X"].map(|n| class(db, n));
    let (mut sess, ids, types) = session::<10>(db);
    let mut policy = Scripted::default();
    for var in types {
        let mut branches = failing(db, 200);
        branches.push(same(var, t));
        fork(&mut sess, db, &mut policy, (x, array(db, var)), branches);
    }
    sess.solve(db, &policy, FULL);
    assert_eq!(policy.take_reduced().len(), 10 * 201);
    assert!(!sess.inconsistent);
    assert_eq!(ids.map(|id| fixed(&sess, id)), [Some(t); 10]);
}

#[test]
fn an_undecided_component_does_not_keep_the_next_from_being_decided() {
    let db = TestDb::new();
    let db = db.db();
    let [t, x] = ["T", "X"].map(|n| class(db, n));
    for (holds, mode) in [
        (true, FULL),
        (false, FULL),
        (true, PARTIAL),
        (false, PARTIAL),
    ] {
        let (mut sess, [_, b], [ta, tb]) = session(db);
        let mut policy = Scripted::default();
        fork(
            &mut sess,
            db,
            &mut policy,
            (x, array(db, ta)),
            failing(db, ATTEMPTS + 1),
        );
        let second = if holds { same(tb, t) } else { below(x, t) };
        fork(&mut sess, db, &mut policy, (x, array(db, tb)), vec![second]);
        sess.solve(db, &policy, mode);
        let case = (holds, mode);
        assert_eq!(sess.inconsistent, !holds, "{case:?}");
        if holds {
            let expected = (mode == FULL).then_some(t);
            assert_eq!(fixed(&sess, b), expected, "{case:?}");
        }
    }
}

/// A branch that never settles is no contradiction and no solution: the
/// session has no answer, wherever in the search it was found.
#[test]
fn a_branch_that_does_not_settle_leaves_the_session_unsettled() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t, x, y] = ["S", "T", "X", "Y"].map(|n| class(db, n));
    for mode in [FULL, PARTIAL] {
        for nested in [false, true] {
            let case = (mode, nested);
            let (mut sess, [_, b, _], [ta, _, tc]) = session(db);
            let mut policy = Scripted {
                endless: vec![(s, t)],
                ..Scripted::default()
            };
            sess.push_bound(b, Bound::lower(s, CALL));
            let endless = below(s, t);
            if nested {
                // The first fork's branch holds, and the second one's in it
                // doesn't settle.
                fork(
                    &mut sess,
                    db,
                    &mut policy,
                    (x, array(db, ta)),
                    vec![below(ta, y), below(ta, s)],
                );
            }
            fork(
                &mut sess,
                db,
                &mut policy,
                (y, array(db, ta)),
                vec![endless, same(ta, t)],
            );
            // Another component isn't tried any more.
            fork(
                &mut sess,
                db,
                &mut policy,
                (x, array(db, tc)),
                vec![same(tc, x)],
            );
            sess.solve(db, &policy, mode);
            assert!(sess.unsettled, "{case:?}");
            assert!(!sess.inconsistent && sess.failure.is_none(), "{case:?}");
            assert_eq!(policy.take_reduced().len(), 1 + usize::from(nested));
            assert_eq!(fixed(&sess, b), None, "{case:?}");
        }
    }
}
