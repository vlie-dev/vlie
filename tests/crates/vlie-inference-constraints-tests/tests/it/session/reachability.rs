// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! javac's inference graph: which deferred argument's output can decide
//! another's input (JLS 18.5.2.2).

use vlie_inference_constraints::{Bound, BoundKind};
use vlie_salsa::TestDb;
use vlie_type_model::InferVarId;

use crate::scripted::{CALL, Scripted, array, class, session};

#[test]
fn a_variable_reaches_itself_and_what_its_bounds_name() {
    let db = TestDb::new();
    let db = db.db();
    let policy = Scripted::default();
    for kind in [BoundKind::Lower, BoundKind::Upper] {
        let (mut sess, [a, b, c, d], [_, tb, tc, _]) = session(db);
        for (id, named) in [(a, tb), (b, tc)] {
            let ty = array(db, named);
            sess.push_bound(
                id,
                Bound {
                    kind,
                    ty,
                    source: CALL,
                },
            );
        }
        sess.incorporate(db, &policy);
        assert_eq!(
            sess.reach(db, &[a, b, c, d]),
            [vec![0, 1, 2], vec![1, 2], vec![2], vec![3]],
            "{kind:?}"
        );
        // Positions are those in the list asked, and a variable outside it
        // still leads on: `α` reaches `γ` through `β`.
        assert_eq!(sess.reach(db, &[c, a]), [vec![0], vec![0, 1]], "{kind:?}");
        assert!(sess.reach(db, &[]).is_empty());
    }
}

/// `β = α[]` lets whatever produces `β` decide `α` by reducing the equality,
/// so the dependency runs both ways.
#[test]
fn an_equality_is_reached_from_the_variable_it_names() {
    let db = TestDb::new();
    let db = db.db();
    let policy = Scripted::default();
    let (mut sess, [a, b, c], [ta, tb, _]) = session(db);
    sess.push_bound(b, Bound::equal(array(db, ta), CALL));
    sess.push_bound(c, Bound::equal(array(db, tb), CALL));
    sess.incorporate(db, &policy);
    assert_eq!(sess.reach(db, &[a, b, c]), vec![vec![0, 1, 2]; 3]);

    // Once `γ` is fixed it produces nothing any more, though what it is bound
    // by still leads from it.
    sess.fix(db, &policy, c, class(db, "T"));
    assert_eq!(
        sess.reach(db, &[a, b, c]),
        [vec![0, 1], vec![0, 1], vec![0, 1, 2]]
    );
}

#[test]
fn a_variable_the_session_does_not_hold_reaches_itself_alone() {
    let db = TestDb::new();
    let db = db.db();
    let (sess, [a], _) = session(db);
    let foreign = InferVarId::new(9);
    assert_eq!(sess.reach(db, &[foreign, a]), [vec![0], vec![1]]);
}

#[test]
fn an_output_waits_for_the_inputs_of_every_atom_it_comes_from() {
    let db = TestDb::new();
    let db = db.db();
    let policy = Scripted::default();
    let (mut sess, [a, b, c, d], _) = session(db);
    sess.add_stuck(db, &policy, vec![a, b], vec![c], vec![]);
    // A lambda that returns its own parameter doesn't wait for itself.
    sess.add_stuck(db, &policy, vec![d, c], vec![c, a], vec![]);
    assert_eq!(sess.stuck_inputs_of(c), [a, b, d]);
    assert_eq!(sess.stuck_inputs_of(a), [d, c]);
    assert!(sess.stuck_inputs_of(b).is_empty());
}
