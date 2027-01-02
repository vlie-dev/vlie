// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which branches a full-like solve commits.

use vlie_inference_constraints::{
    Bound, BoundSource, CompletionMode, KotlinCompletionMode, Reduced, Rel,
};
use vlie_salsa::TestDb;
use vlie_type_model::InferVarId;

use super::{FULL, fork};
use crate::scripted::{
    CALL, Scripted, array, below, bounds, class, fixed, function, related, same, seen, session,
};

#[test]
fn a_fork_takes_its_first_branch_that_holds_with_everything_else() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t, u, x] = ["S", "T", "U", "X"].map(|n| class(db, n));
    for (branches, expected) in [
        ([t, u], t),
        ([u, t], u),
        // `S <: α` rules the first branch out.
        ([x, u], u),
        ([x, t], t),
    ] {
        let (mut sess, [a], [ta]) = session(db);
        let mut policy = Scripted {
            subtypes: vec![(s, t), (s, u)],
            ..Scripted::default()
        };
        sess.push_bound(a, Bound::lower(s, CALL));
        fork(
            &mut sess,
            db,
            &mut policy,
            (x, array(db, ta)),
            branches.map(|branch| same(ta, branch)).to_vec(),
        );
        sess.solve(db, &policy, FULL);
        assert_eq!(fixed(&sess, a), Some(expected), "{branches:?}");
        // The bounds of a branch that failed are gone with it.
        assert_eq!(
            bounds(&sess, a),
            [Bound::lower(s, CALL), Bound::equal(expected, CALL)]
        );
        assert!(!sess.inconsistent && sess.failure.is_none());
        assert!(!sess.has_pending_work());
    }
}

/// A fork point waits for the constraints that hold in one way alone,
/// whatever order the call gives them in.
#[test]
fn a_constraint_that_comes_after_a_fork_still_decides_it() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t, u, x] = ["S", "T", "U", "X"].map(|n| class(db, n));
    let (mut sess, [a], [ta]) = session(db);
    let mut policy = Scripted {
        subtypes: vec![(s, u)],
        ..Scripted::default()
    };
    fork(
        &mut sess,
        db,
        &mut policy,
        (x, array(db, ta)),
        vec![same(ta, t), same(ta, u)],
    );
    assert!(bounds(&sess, a).is_empty(), "no branch is taken yet");
    assert!(sess.add_constraint(db, &policy, below(s, ta)));
    sess.solve(db, &policy, FULL);
    assert_eq!(fixed(&sess, a), Some(u));
}

/// `α` is `T` or `U`, `β` is `U` or `V`, and they are one: only the second
/// branch of the first with the first of the second is consistent, and the
/// first choice has to be taken back for it.
#[test]
fn forks_that_share_a_variable_are_decided_together() {
    let db = TestDb::new();
    let db = db.db();
    let [t, u, v, x] = ["T", "U", "V", "X"].map(|n| class(db, n));
    let (mut sess, [a, b], [ta, tb]) = session(db);
    let mut policy = Scripted::default();
    for (var, branches) in [(ta, [t, u]), (tb, [u, v])] {
        fork(
            &mut sess,
            db,
            &mut policy,
            (x, array(db, var)),
            branches.map(|branch| same(var, branch)).to_vec(),
        );
    }
    assert!(sess.add_constraint(db, &policy, same(ta, tb)));
    sess.solve(db, &policy, FULL);
    assert!(!sess.inconsistent);
    assert_eq!([fixed(&sess, a), fixed(&sess, b)], [Some(u); 2]);
}

#[test]
fn a_fork_found_in_a_branch_is_decided_with_it() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t, u, x, y] = ["S", "T", "U", "X", "Y"].map(|n| class(db, n));
    for (inner, expected) in [
        // The branch's own fork has a way to hold.
        ([t, u], u),
        // It has none, so the branch has none either.
        ([t, t], s),
    ] {
        let (mut sess, [a], [ta]) = session(db);
        let inner_fork = (y, array(db, ta));
        let mut policy = Scripted {
            subtypes: vec![(s, u)],
            forks: vec![(
                inner_fork.0,
                inner_fork.1,
                inner.map(|branch| same(ta, branch)).to_vec(),
            )],
            ..Scripted::default()
        };
        sess.push_bound(a, Bound::lower(s, CALL));
        fork(
            &mut sess,
            db,
            &mut policy,
            (x, array(db, ta)),
            vec![below(inner_fork.0, inner_fork.1), below(ta, u)],
        );
        sess.solve(db, &policy, FULL);
        assert!(!sess.inconsistent, "{inner:?}");
        assert_eq!(fixed(&sess, a), Some(expected), "{inner:?}");
        assert!(!sess.has_pending_work());
    }
}

#[test]
fn a_branch_is_read_through_what_is_fixed() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t, x] = ["S", "T", "X"].map(|n| class(db, n));
    let (mut sess, [a, b], [ta, tb]) = session(db);
    let mut policy = Scripted::default();
    let source = BoundSource::Argument(6);
    fork(
        &mut sess,
        db,
        &mut policy,
        (x, array(db, tb)),
        vec![
            related(function(db, ta, ta), Rel::Compatible, s, source),
            related(tb, Rel::Equal, array(db, ta), source),
        ],
    );
    sess.fix(db, &policy, a, t);
    policy.take_reduced();
    sess.solve(db, &policy, FULL);
    assert_eq!(
        policy.take_reduced(),
        [
            (function(db, t, t), Rel::Compatible, s, source),
            (tb, Rel::Equal, array(db, t), source),
        ]
    );
    assert_eq!(fixed(&sess, b), Some(array(db, t)));
}

/// Every mode that decides the call's lambdas commits its fork points, so
/// that their input types are known (K2's `shouldForkPointConstraintsBeResolved`).
#[test]
fn every_mode_but_partial_commits_a_branch() {
    let db = TestDb::new();
    let db = db.db();
    let [t, x] = ["T", "X"].map(|n| class(db, n));
    for (mode, commits) in [
        (CompletionMode::Full, true),
        (CompletionMode::Applicability, true),
        (FULL, true),
        (
            CompletionMode::Kotlin(KotlinCompletionMode::UntilFirstLambda),
            true,
        ),
        (
            CompletionMode::Kotlin(KotlinCompletionMode::PclaPostponedCall),
            true,
        ),
        (CompletionMode::Kotlin(KotlinCompletionMode::Partial), false),
    ] {
        let (mut sess, [a], [ta]) = session(db);
        let mut policy = Scripted::default();
        fork(
            &mut sess,
            db,
            &mut policy,
            (x, array(db, ta)),
            vec![same(ta, t)],
        );
        sess.solve(db, &policy, mode);
        let expected = commits.then_some(t);
        assert_eq!(fixed(&sess, a), expected, "{mode:?}");
        assert_eq!(sess.has_pending_work(), !commits, "{mode:?}");
        assert_eq!(bounds(&sess, a).is_empty(), !commits, "{mode:?}");
    }
}

#[test]
fn a_fork_found_by_a_fixation_is_decided_before_the_next_variable() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t, u, x] = ["S", "T", "U", "X"].map(|n| class(db, n));
    let (mut sess, [a, b, c], [ta, tb, _]) = session(db);
    // `X <: γ <: (α) -> β` is a fork once `α` is known.
    let policy = Scripted {
        subtypes: vec![(s, u), (x, function(db, ta, tb)), (x, function(db, t, u))],
        forks: vec![(x, function(db, t, tb), vec![same(tb, t), same(tb, u)])],
        order: vec![a, b],
        ..Scripted::default()
    };
    for (id, bound) in [
        (a, Bound::lower(t, CALL)),
        (b, Bound::lower(s, CALL)),
        (c, Bound::lower(x, CALL)),
        (c, Bound::upper(function(db, ta, tb), CALL)),
    ] {
        sess.push_bound(id, bound);
    }
    sess.solve(db, &policy, FULL);
    assert!(!sess.inconsistent, "{:?}", sess.failure.map(seen));
    assert_eq!([fixed(&sess, a), fixed(&sess, b)], [Some(t), Some(u)]);
}

#[test]
fn a_reduction_collects_bounds_and_forks_in_order() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let point = |origin| vlie_inference_constraints::ForkPoint {
        origin,
        branches: vec![],
    };
    let [a, b] = [0, 1].map(InferVarId::new);
    let mut whole = Reduced::default();
    whole.push_bound(a, Bound::lower(s, CALL));
    whole.push_fork(point(below(s, t)));
    let mut part = Reduced::default();
    part.push_bound(b, Bound::upper(t, CALL));
    part.push_bound(a, Bound::equal(t, CALL));
    part.push_fork(point(below(t, s)));
    whole.extend(part);
    assert_eq!(
        whole.bounds,
        [
            (a, Bound::lower(s, CALL)),
            (b, Bound::upper(t, CALL)),
            (a, Bound::equal(t, CALL))
        ]
    );
    let origins: Vec<_> = whole.forks.iter().map(|f| seen(f.origin)).collect();
    assert_eq!(origins, [seen(below(s, t)), seen(below(t, s))]);
}
