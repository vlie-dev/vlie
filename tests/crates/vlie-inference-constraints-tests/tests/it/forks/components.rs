// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which fork points are decided together: two that a chain of bounds
//! connects, and no others, so that independent ones add up and don't
//! multiply.

use vlie_inference_constraints::{Bound, InferenceSession, Rel};
use vlie_salsa::{Db, TestDb};
use vlie_type_model::Type;

use super::{FULL, fork};
use crate::scripted::{CALL, Scripted, array, below, class, fixed, function, same, session};

/// Adds a fork point for each of `names`, which holds as `name = A` or
/// `name = B`.
fn forks_over<'db>(
    sess: &mut InferenceSession<'db>,
    db: &'db dyn Db,
    policy: &mut Scripted<'db>,
    names: &[Type<'db>],
) {
    let [a, b, x] = ["A", "B", "X"].map(|n| class(db, n));
    for name in names {
        fork(
            sess,
            db,
            policy,
            (x, array(db, *name)),
            vec![same(*name, a), same(*name, b)],
        );
    }
}

/// Solves a system in which no branch of the fork over `last` holds, and
/// counts how often its two branches are tried: once in a component of its
/// own, and once for each of the two branches of another fork in a shared one.
fn attempts_at_the_last<'db>(
    sess: &mut InferenceSession<'db>,
    db: &'db dyn Db,
    policy: &Scripted<'db>,
    last: Type<'db>,
) -> usize {
    sess.solve(db, policy, FULL);
    assert!(sess.inconsistent);
    let reduced = policy.take_reduced();
    let branches = reduced
        .iter()
        .filter(|(lhs, rel, _, source)| (*lhs, *rel, *source) == (last, Rel::Equal, CALL));
    branches.count()
}

#[test]
fn forks_are_independent_unless_bounds_connect_their_variables() {
    let db = TestDb::new();
    let db = db.db();
    let c = class(db, "C");
    for (case, connect, attempts) in [
        ("nothing", None, 2),
        ("a bound of the first", Some((0, 1)), 4),
        ("a bound of the second", Some((1, 0)), 4),
    ] {
        let (mut sess, ids, types) = session::<2>(db);
        let mut policy = Scripted::default();
        // No branch of the second fork goes with `C <: β`.
        sess.push_bound(ids[1], Bound::lower(c, CALL));
        if let Some((holder, named)) = connect {
            let ty = function(db, types[named], types[named]);
            sess.push_bound(ids[holder], Bound::upper(ty, CALL));
            // The connecting bound itself is met by everything.
            policy.subtypes = meets_all(db, ty);
        }
        forks_over(&mut sess, db, &mut policy, &types);
        let tried = attempts_at_the_last(&mut sess, db, &policy, types[1]);
        assert_eq!(tried, attempts, "{case}");
    }
}

/// The pairs that put each class below `open`, whatever class the branches make
/// of the variable it names twice.
fn meets_all<'db>(db: &'db dyn Db, open: Type<'db>) -> Vec<(Type<'db>, Type<'db>)> {
    let classes = ["A", "B", "C"].map(|n| class(db, n));
    let mut uppers = vec![open];
    uppers.extend(classes.map(|t| function(db, t, t)));
    let pairs = classes
        .into_iter()
        .flat_map(|lower| uppers.iter().map(move |upper| (lower, *upper)));
    pairs.collect()
}

/// `α` and `β` have no bound that names the other, and both of them are named
/// by one of `γ`.
#[test]
fn forks_are_connected_through_a_variable_no_fork_names() {
    let db = TestDb::new();
    let db = db.db();
    let c = class(db, "C");
    for (connected, attempts) in [(true, 4), (false, 2)] {
        let (mut sess, [_, b, third], [ta, tb, _]) = session(db);
        let mut policy = Scripted::default();
        sess.push_bound(b, Bound::lower(c, CALL));
        if connected {
            sess.push_bound(third, Bound::lower(function(db, ta, tb), CALL));
        }
        forks_over(&mut sess, db, &mut policy, &[ta, tb]);
        let tried = attempts_at_the_last(&mut sess, db, &policy, tb);
        assert_eq!(tried, attempts, "connected {connected}");
    }
}

/// `α := β[]` makes the fork over `α` one over `β`.
#[test]
fn forks_are_connected_by_a_variable_behind_an_instantiation() {
    let db = TestDb::new();
    let db = db.db();
    let [c, x, y] = ["C", "X", "Y"].map(|n| class(db, n));
    for (shared, attempts) in [(true, 4), (false, 2)] {
        let (mut sess, [first, second, _], [ta, tb, other]) = session(db);
        let behind = array(db, if shared { tb } else { other });
        let mut policy = Scripted {
            subtypes: vec![(behind, x), (behind, y)],
            ..Scripted::default()
        };
        sess.push_bound(second, Bound::lower(c, CALL));
        let branches = vec![below(ta, x), below(ta, y)];
        fork(&mut sess, db, &mut policy, (x, array(db, ta)), branches);
        forks_over(&mut sess, db, &mut policy, &[tb]);
        sess.fix(db, &policy, first, behind);
        let tried = attempts_at_the_last(&mut sess, db, &policy, tb);
        assert_eq!(tried, attempts, "shared {shared}");
    }
}

/// Three fork points: the third shares a variable with each of the others,
/// which share none, so all of them are one component.
#[test]
fn a_fork_joins_the_components_of_every_variable_it_names() {
    let db = TestDb::new();
    let db = db.db();
    let [c, t, x] = ["C", "T", "X"].map(|n| class(db, n));
    let (mut sess, _, [ta, tb, alone]) = session(db);
    let mut policy = Scripted::default();
    forks_over(&mut sess, db, &mut policy, &[ta, alone, tb]);
    let pair = function(db, ta, tb);
    fork(
        &mut sess,
        db,
        &mut policy,
        (x, pair),
        vec![same(pair, c), same(pair, t)],
    );
    sess.solve(db, &policy, FULL);
    assert!(sess.inconsistent);
    let reduced = policy.take_reduced();
    let tries = |lhs: Type<'_>| reduced.iter().filter(|c| c.0 == lhs).count();
    // `α` two ways, `β` two for each of them, the pair two for each of those.
    assert_eq!(tries(ta), 2);
    assert_eq!(tries(tb), 4);
    assert_eq!(reduced.len() - tries(ta) - tries(tb) - tries(alone), 8);
    // The fork between them in order is of no component of theirs, and the
    // contradiction comes before it.
    assert_eq!(tries(alone), 0);
}

#[test]
fn components_are_decided_in_the_order_their_first_fork_came() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [_, _, _, link], [ta, tb, tc, _]) = session(db);
    let mut policy = Scripted::default();
    sess.push_bound(link, Bound::lower(function(db, ta, tc), CALL));
    forks_over(&mut sess, db, &mut policy, &[ta, tb, tc]);
    sess.solve(db, &policy, FULL);
    let order: Vec<_> = policy
        .take_reduced()
        .into_iter()
        .map(|c| c.0)
        .filter(|lhs| [ta, tb, tc].contains(lhs))
        .collect();
    assert_eq!(order, [ta, tc, tb]);
    let a = class(db, "A");
    for var in &sess.vars()[..3] {
        assert_eq!(fixed(&sess, var.id), Some(a));
    }
}
