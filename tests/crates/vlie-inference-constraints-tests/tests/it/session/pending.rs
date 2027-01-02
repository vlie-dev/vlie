// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What waits in a session: queued bounds, their memo, and the checkpoints
//! that take appended ones back.

use vlie_inference_constraints::{Bound, BoundSource};
use vlie_salsa::TestDb;
use vlie_type_model::{InferVarFlavour, InferVarId};

use crate::scripted::{CALL, Scripted, below, bounds, class, session};

#[test]
fn queued_bounds_are_read_in_the_order_they_came() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [a, b], _) = session(db);
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let (first, second, third) = (
        Bound::lower(s, CALL),
        Bound::upper(t, CALL),
        Bound::equal(s, BoundSource::Explicit),
    );
    sess.push_bound(a, first);
    sess.push_bound(b, second);
    sess.push_bound(a, third);
    assert_eq!(
        sess.pending_bounds().collect::<Vec<_>>(),
        [(a, first), (b, second), (a, third)]
    );
    assert_eq!(
        sess.queued_bounds_for(a).collect::<Vec<_>>(),
        [first, third]
    );
    assert_eq!(sess.queued_bounds_for(b).collect::<Vec<_>>(), [second]);
    assert_eq!(sess.queued_bounds_for(InferVarId::new(9)).count(), 0);
    assert!(sess.has_pending_work());
    // A queued bound is no bound of the variable yet.
    assert!(bounds(&sess, a).is_empty());
    sess.incorporate(db, &Scripted::default());
    assert!(!sess.has_pending_work());
    assert_eq!(sess.pending_bounds().count(), 0);
}

/// A call-site bound after a declared bound of the same type says something
/// new, that the call gave it, and one from another argument doesn't.
#[test]
fn a_bound_is_queued_again_only_for_another_class_of_source() {
    use BoundSource::{
        Argument, BuilderBody, DeclaredBound, ExpectedType, Explicit, Incorporated,
        IncorporatedFromDeclaredBound, Receiver,
    };
    let classes: [&[BoundSource]; 3] = [
        &[DeclaredBound],
        &[IncorporatedFromDeclaredBound],
        &[
            Argument(0),
            Argument(1),
            ExpectedType,
            Receiver,
            BuilderBody(7),
            Explicit,
            Incorporated,
        ],
    ];
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    for (i, first) in classes.iter().enumerate() {
        for (j, second) in classes.iter().enumerate() {
            for &kept in *first {
                for &added in *second {
                    let (mut sess, [a], _) = session(db);
                    sess.push_bound(a, Bound::lower(t, kept));
                    sess.push_bound(a, Bound::lower(t, added));
                    let queued: Vec<_> = sess.queued_bounds_for(a).map(|b| b.source).collect();
                    let expected = if i == j {
                        vec![kept]
                    } else {
                        vec![kept, added]
                    };
                    assert_eq!(queued, expected, "{added:?} after {kept:?}");
                }
            }
        }
    }
}

#[test]
fn a_bound_differs_by_variable_kind_and_type() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [a, b], _) = session(db);
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let pushed = [
        (a, Bound::lower(t, CALL)),
        (b, Bound::lower(t, CALL)),
        (a, Bound::upper(t, CALL)),
        (a, Bound::equal(t, CALL)),
        (a, Bound::lower(s, CALL)),
    ];
    for _ in 0..2 {
        for (id, bound) in pushed {
            sess.push_bound(id, bound);
        }
    }
    assert_eq!(sess.pending_bounds().collect::<Vec<_>>(), pushed);
}

#[test]
fn an_incorporated_bound_is_not_queued_again() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [a], _) = session(db);
    let bound = Bound::lower(class(db, "T"), CALL);
    sess.push_bound(a, bound);
    sess.incorporate(db, &Scripted::default());
    sess.push_bound(a, bound);
    assert!(!sess.has_pending_work());
    assert_eq!(bounds(&sess, a), [bound]);
}

#[test]
fn a_restored_session_forgets_what_was_appended_and_takes_it_again() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [a], _) = session(db);
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let before = (a, Bound::lower(s, CALL));
    sess.push_bound(before.0, before.1);
    let checkpoint = sess.pending_checkpoint();

    let appended = sess.new_var(InferVarFlavour::BuilderReceiver);
    let trial = [
        (a, Bound::upper(t, BoundSource::BuilderBody(1))),
        (appended, Bound::lower(t, CALL)),
        // Queued already, so it is no append and restoring must keep it.
        before,
    ];
    for (id, bound) in trial {
        sess.push_bound(id, bound);
    }
    assert_eq!(sess.pending_bounds().count(), 3);

    sess.restore_pending(checkpoint);
    assert_eq!(sess.pending_bounds().collect::<Vec<_>>(), [before]);
    assert_eq!(sess.var_count(), 1);
    assert!(sess.var(appended).is_none());

    // The memo forgot the dropped bounds and kept the other one.
    sess.register_var(appended, InferVarFlavour::BuilderReceiver);
    for (id, bound) in trial {
        sess.push_bound(id, bound);
    }
    assert_eq!(
        sess.pending_bounds().collect::<Vec<_>>(),
        [before, trial[0], trial[1]]
    );
}

#[test]
fn a_checkpoint_past_the_end_restores_nothing() {
    let db = TestDb::new();
    let db = db.db();
    let (mut larger, [a, _], _) = session(db);
    larger.push_bound(a, Bound::lower(class(db, "S"), CALL));
    larger.push_bound(a, Bound::lower(class(db, "T"), CALL));
    let checkpoint = larger.pending_checkpoint();
    larger.incorporate(db, &Scripted::default());
    let kept = Bound::upper(class(db, "U"), CALL);
    larger.push_bound(a, kept);
    larger.restore_pending(checkpoint);
    assert_eq!(larger.pending_bounds().collect::<Vec<_>>(), [(a, kept)]);
    assert_eq!(larger.var_count(), 2);
}

#[test]
fn a_session_has_pending_work_for_each_kind_of_waiting_thing() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));

    let (mut sess, [a, b], [ta, _]) = session(db);
    assert!(!sess.has_pending_work());
    sess.add_stuck(
        db,
        &Scripted::default(),
        vec![a],
        vec![b],
        vec![below(s, ta)],
    );
    assert!(sess.has_pending_work(), "a stuck constraint");

    let (mut sess, _, [ta]) = session(db);
    let policy = Scripted {
        forks: vec![(s, ta, vec![below(t, ta)])],
        ..Scripted::default()
    };
    assert!(sess.add_constraint(db, &policy, below(s, ta)));
    assert_eq!(sess.pending_bounds().count(), 0);
    assert!(sess.has_pending_work(), "a fork point");
}
