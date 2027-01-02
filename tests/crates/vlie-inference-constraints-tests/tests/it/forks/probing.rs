// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K2's `PARTIAL` mode: a call is applicable when its fork points can hold
//! together, and none of them is decided.

use std::panic::AssertUnwindSafe;

use vlie_inference_constraints::forks::check_fork_satisfiability;
use vlie_inference_constraints::{Bound, CompletionMode, KotlinCompletionMode};
use vlie_salsa::TestDb;

use super::{FULL, fork};
use crate::scripted::{
    CALL, Scripted, array, below, bounds, class, fixed, function, same, seen, session,
};

const PARTIAL: CompletionMode = CompletionMode::Kotlin(KotlinCompletionMode::Partial);

#[test]
fn a_probe_decides_nothing() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t, u, x] = ["S", "T", "U", "X"].map(|n| class(db, n));
    let (mut sess, [a], [ta]) = session(db);
    let mut policy = Scripted {
        subtypes: vec![(s, u)],
        ..Scripted::default()
    };
    sess.push_bound(a, Bound::lower(s, CALL));
    fork(
        &mut sess,
        db,
        &mut policy,
        (x, array(db, ta)),
        vec![same(ta, t), same(ta, u)],
    );
    sess.incorporate(db, &policy);
    check_fork_satisfiability(&mut sess, db, &policy);
    assert!(!sess.inconsistent && sess.failure.is_none());
    assert_eq!(bounds(&sess, a), [Bound::lower(s, CALL)]);
    assert!(sess.has_pending_work());
    // So a later solve still has both branches to take from.
    sess.solve(db, &policy, FULL);
    assert_eq!(fixed(&sess, a), Some(u));
}

#[test]
fn a_probe_of_a_session_without_forks_or_an_answer_asks_nothing() {
    let db = TestDb::new();
    let db = db.db();
    let [t, x] = ["T", "X"].map(|n| class(db, n));
    for (forked, inconsistent, unsettled) in [
        (false, false, false),
        (true, true, false),
        (true, false, true),
    ] {
        let (mut sess, _, [ta]) = session(db);
        let mut policy = Scripted::default();
        if forked {
            let branches = vec![below(x, t)];
            fork(&mut sess, db, &mut policy, (x, array(db, ta)), branches);
        }
        sess.inconsistent = inconsistent;
        sess.unsettled = unsettled;
        check_fork_satisfiability(&mut sess, db, &policy);
        assert!(policy.take_reduced().is_empty());
        assert_eq!(
            (sess.inconsistent, sess.unsettled),
            (inconsistent, unsettled)
        );
        assert!(sess.failure.is_none());
    }
}

#[test]
fn a_probe_rejects_forks_that_cannot_hold_together() {
    let db = TestDb::new();
    let db = db.db();
    let [t, u, x] = ["T", "U", "X"].map(|n| class(db, n));
    for (second, consistent) in [(t, true), (u, false)] {
        let (mut sess, [a, b], [ta, tb]) = session(db);
        let mut policy = Scripted::default();
        for (var, branch) in [(ta, t), (tb, second)] {
            fork(
                &mut sess,
                db,
                &mut policy,
                (x, array(db, var)),
                vec![same(var, branch)],
            );
        }
        assert!(sess.add_constraint(db, &policy, same(ta, tb)));
        sess.solve(db, &policy, PARTIAL);
        assert_eq!(sess.inconsistent, !consistent);
        assert_eq!(sess.failure.is_some(), !consistent);
        assert_eq!([fixed(&sess, a), fixed(&sess, b)], [None; 2]);
    }
}

/// A fixation can rewrite a bound into one that forks, so the forks are tried
/// again after each of them, the last one too.
#[test]
fn a_fork_the_last_fixation_adds_is_still_tried() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t, x] = ["S", "T", "X"].map(|n| class(db, n));
    for mode in [FULL, PARTIAL] {
        for holds in [true, false] {
            let (mut sess, [a], [ta]) = session(db);
            let open = function(db, ta, ta);
            // `S <: α <: (α) -> α` forks once `α` is `S`.
            let branch = if holds { below(x, x) } else { below(x, t) };
            let policy = Scripted {
                subtypes: vec![(s, open)],
                forks: vec![(s, function(db, s, s), vec![branch])],
                ..Scripted::default()
            };
            sess.push_bound(a, Bound::lower(s, CALL));
            sess.push_bound(a, Bound::upper(open, CALL));
            sess.solve(db, &policy, mode);
            assert_eq!(fixed(&sess, a), Some(s), "{mode:?}");
            assert_eq!(sess.inconsistent, !holds, "{mode:?}");
            let failure = (!holds).then_some(seen(branch));
            assert_eq!(sess.failure.map(seen), failure, "{mode:?}");
        }
    }
}

#[test]
fn a_probe_is_repeated_while_variables_are_fixed_and_forks_stay() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t, u, x] = ["S", "T", "U", "X"].map(|n| class(db, n));
    let (mut sess, [a, b, c], [ta, ..]) = session(db);
    let mut policy = Scripted::default();
    for id in [b, c] {
        sess.push_bound(id, Bound::lower(s, CALL));
    }
    sess.set_return_type(ta);
    for (origin, branches) in [(s, [t, u]), (x, [x, u])] {
        fork(
            &mut sess,
            db,
            &mut policy,
            (origin, array(db, ta)),
            branches.map(|branch| same(ta, branch)).to_vec(),
        );
    }
    sess.solve(db, &policy, PARTIAL);
    assert!(!sess.inconsistent);
    assert_eq!(
        [a, b, c].map(|id| fixed(&sess, id)),
        [None, Some(s), Some(s)]
    );
    assert!(bounds(&sess, a).is_empty());
    sess.solve(db, &policy, FULL);
    assert_eq!(fixed(&sess, a), Some(u), "the one type both forks allow");
}

#[test]
fn a_cancelled_revision_unwinds_the_search_before_the_next_branch() {
    let db = TestDb::new();
    let db = db.db();
    let [t, x] = ["T", "X"].map(|n| class(db, n));
    let (mut sess, [a], [ta]) = session(db);
    let mut policy = Scripted::default();
    fork(
        &mut sess,
        db,
        &mut policy,
        (x, array(db, ta)),
        vec![below(t, ta)],
    );
    salsa::Database::cancellation_token(db).cancel();
    let run = salsa::Cancelled::catch(AssertUnwindSafe(|| {
        check_fork_satisfiability(&mut sess, db, &policy);
    }));
    assert!(matches!(run, Err(salsa::Cancelled::Local)), "{run:?}");
    assert!(policy.take_reduced().is_empty());
    assert!(bounds(&sess, a).is_empty());
}
