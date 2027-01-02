// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! javac's `InferenceContext.min`: the variables of a nested invocation that
//! nothing the enclosing one sees reaches are dropped before it joins.

use vlie_inference_constraints::{
    Bound, BoundKind, BoundSource, CaptureOf, CompletionMode, InferenceSession,
    KotlinCompletionMode,
};
use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_model::{InferVarFlavour, InferVarId, TypeArg};

use crate::scripted::{CALL, Scripted, array, below, bounds, class, fixed, function, session};

fn kept(sess: &InferenceSession<'_>) -> Vec<InferVarId> {
    sess.vars().iter().map(|v| v.id).collect()
}

#[test]
fn a_variable_no_root_reaches_is_dropped_from_the_nested_ones() {
    let db = TestDb::new();
    let db = db.db();
    let policy = Scripted::default();
    let (mut before, [a, b, c, d], [_, _, tc, _]) = session(db);
    before.push_bound(b, Bound::upper(array(db, tc), CALL));
    before.incorporate(db, &policy);
    for (first, roots, expected) in [
        (0, vec![a, b, c, d], vec![a, b, c, d]),
        (0, vec![b], vec![b, c]),
        (0, vec![c, a], vec![a, c]),
        // Only a nested invocation's variables can go.
        (1, vec![b], vec![a, b, c]),
        (2, vec![], vec![a, b]),
        (4, vec![], vec![a, b, c, d]),
        // A count from before an earlier minimization can be past the end,
        // and a root can be gone.
        (9, vec![], vec![a, b, c, d]),
        (3, vec![InferVarId::new(9)], vec![a, b, c]),
    ] {
        let mut sess = before.clone();
        sess.minimize(db, first, &roots);
        assert_eq!(kept(&sess), expected, "from {first}, roots {roots:?}");
        for id in [a, b, c, d] {
            let found = sess.var(id).map(|v| v.id);
            let expected = expected.contains(&id).then_some(id);
            assert_eq!(found, expected, "from {first}, roots {roots:?}");
        }
    }
}

#[test]
fn a_root_reaches_through_bounds_of_every_kind_and_through_instantiations() {
    let db = TestDb::new();
    let db = db.db();
    let policy = Scripted::default();
    for kind in [BoundKind::Lower, BoundKind::Upper, BoundKind::Equal] {
        let (mut sess, [a, b, c, d], [_, tb, tc, _]) = session(db);
        for (id, named) in [(a, tb), (b, tc)] {
            sess.push_bound(
                id,
                Bound {
                    kind,
                    ty: array(db, named),
                    source: CALL,
                },
            );
        }
        sess.incorporate(db, &policy);
        sess.minimize(db, 1, &[a]);
        assert_eq!(kept(&sess), [a, b, c], "{kind:?}");
        assert!(sess.var(d).is_none());
    }
    let (mut sess, [a, b, _], [_, tb, _]) = session(db);
    sess.fix(db, &policy, a, array(db, tb));
    sess.minimize(db, 1, &[a]);
    assert_eq!(kept(&sess), [a, b]);
}

#[test]
fn a_context_with_a_capture_variable_is_kept_whole() {
    let db = TestDb::new();
    let db = db.db();
    let owner = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &["Box"]));
    let capture = CaptureOf {
        owner,
        index: 0,
        wildcard: TypeArg::Star,
        declared: None,
        group: None,
    };
    for captured_nested in [true, false] {
        let (mut sess, [a, b, c], _) = session(db);
        sess.mark_captured(if captured_nested { c } else { a }, capture.clone());
        sess.minimize(db, 1, &[]);
        let expected = if captured_nested {
            vec![a, b, c]
        } else {
            vec![a]
        };
        assert_eq!(kept(&sess), expected);
    }
}

#[test]
fn a_bound_that_names_a_dropped_variable_goes_with_it() {
    let db = TestDb::new();
    let db = db.db();
    let policy = Scripted::default();
    let t = class(db, "T");
    for kind in [BoundKind::Lower, BoundKind::Upper] {
        let (mut sess, [a, b], [ta, tb]) = session(db);
        let bound = |ty| Bound {
            kind,
            ty,
            source: CALL,
        };
        sess.push_bound(a, bound(function(db, t, tb)));
        sess.push_bound(a, bound(array(db, ta)));
        sess.incorporate(db, &policy);
        sess.minimize(db, 1, &[]);
        assert_eq!(kept(&sess), [a]);
        assert_eq!(bounds(&sess, a), [bound(array(db, ta))], "{kind:?}");
        assert!(sess.var(b).is_none());
    }
    let (mut sess, [a, _], [_, tb]) = session(db);
    sess.push_bound(a, Bound::equal(array(db, tb), CALL));
    sess.incorporate(db, &policy);
    sess.minimize(db, 1, &[]);
    assert!(bounds(&sess, a).is_empty());
}

#[test]
fn a_queued_bound_of_a_dropped_variable_goes_with_it() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let (mut sess, [a, b], [_, tb]) = session(db);
    let stays = (a, Bound::lower(t, CALL));
    for (id, bound) in [
        (b, Bound::lower(t, CALL)),
        stays,
        (a, Bound::upper(array(db, tb), CALL)),
    ] {
        sess.push_bound(id, bound);
    }
    sess.minimize(db, 1, &[]);
    assert_eq!(sess.pending_bounds().collect::<Vec<_>>(), [stays]);
}

#[test]
fn a_stuck_constraint_that_names_a_dropped_variable_goes_with_it() {
    let db = TestDb::new();
    let db = db.db();
    let policy = Scripted::default();
    let t = class(db, "T");
    let (_, [a, b, c], [ta, tb, tc]) = session::<3>(db);
    for (case, inputs, outputs, constraint, stays) in [
        ("unrelated", vec![a], vec![b], below(ta, tb), true),
        ("an input", vec![a, c], vec![b], below(ta, tb), false),
        ("an output", vec![a], vec![b, c], below(ta, tb), false),
        (
            "a left side",
            vec![a],
            vec![b],
            below(array(db, tc), t),
            false,
        ),
        (
            "a right side",
            vec![a],
            vec![b],
            below(t, array(db, tc)),
            false,
        ),
    ] {
        let (mut sess, ..) = session::<3>(db);
        sess.add_stuck(db, &policy, inputs, outputs, vec![below(t, tb), constraint]);
        sess.minimize(db, 2, &[]);
        let inputs = if stays { vec![a] } else { vec![] };
        assert_eq!(sess.stuck_inputs_of(b), inputs, "{case}");
        assert_eq!(sess.has_pending_work(), stays, "{case}");
    }
}

#[test]
fn a_fork_point_that_names_a_dropped_variable_goes_with_it() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let (_, _, [ta, _, tc]) = session::<3>(db);
    for (case, origin, branch, stays) in [
        ("unrelated", below(s, ta), below(t, ta), true),
        ("its origin", below(array(db, tc), ta), below(t, ta), false),
        ("a branch", below(s, ta), below(ta, array(db, tc)), false),
    ] {
        let (mut sess, ..) = session::<3>(db);
        let policy = Scripted {
            forks: vec![(origin.lhs, origin.rhs, vec![below(s, ta), branch])],
            ..Scripted::default()
        };
        assert!(sess.add_constraint(db, &policy, origin));
        sess.minimize(db, 1, &[]);
        assert_eq!(sess.has_pending_work(), stays, "{case}");
    }
}

#[test]
fn a_variable_behind_a_dropped_one_is_still_solved() {
    let db = TestDb::new();
    let db = db.db();
    let policy = Scripted::default();
    let t = class(db, "T");
    let (mut sess, [a, _, c], [ta, _, tc]) = session(db);
    sess.minimize(db, 1, &[c]);
    assert_eq!(kept(&sess), [a, c]);
    assert!(sess.add_constraint(db, &policy, below(t, tc)));
    assert!(sess.add_constraint(db, &policy, below(tc, ta)));
    sess.solve(db, &policy, CompletionMode::Full);
    assert_eq!([fixed(&sess, a), fixed(&sess, c)], [Some(t); 2]);
}

/// A dropped identity registered again is a new variable: nothing remembers
/// that the old one was left open, or that it was a callback's output.
#[test]
fn a_dropped_variable_leaves_no_mark_on_its_identity() {
    let db = TestDb::new();
    let db = db.db();
    let policy = Scripted::default();
    let t = class(db, "T");
    let (mut sess, [_, b], _) = session(db);
    sess.mark_postponed_output(b);
    sess.solve(db, &policy, CompletionMode::Applicability);
    assert_eq!(sess.open_vars().count(), 0);
    sess.minimize(db, 1, &[]);

    sess.register_var(b, InferVarFlavour::Invocation);
    assert_eq!(sess.open_vars().map(|v| v.id).collect::<Vec<_>>(), [b]);
    sess.push_bound(b, Bound::upper(t, BoundSource::Argument(1)));
    let mode = CompletionMode::Kotlin(KotlinCompletionMode::UntilFirstLambda);
    sess.solve(db, &policy, mode);
    assert_eq!(fixed(&sess, b), Some(t));
}
