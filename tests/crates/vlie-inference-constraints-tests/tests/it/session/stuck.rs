// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The constraints of a lambda or method reference that waits for its input
//! variables (JLS 18.5.2.2, javac's `STUCK` edges).

use vlie_inference_constraints::{Bound, BoundSource, CompletionMode, KotlinCompletionMode, Rel};
use vlie_salsa::TestDb;
use vlie_type_model::InferVarId;

use crate::scripted::{
    CALL, Scripted, array, below, bounds, class, fixed, related, same, seen, session,
};

#[test]
fn constraints_without_an_open_input_are_reduced_at_once() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    for (case, foreign) in [("no input", None), ("an unknown one", Some(9))] {
        let (mut sess, [a, b], [_, tb]) = session(db);
        let policy = Scripted::default();
        sess.fix(db, &policy, a, s);
        let inputs = std::iter::once(a).chain(foreign.map(InferVarId::new));
        let constraints = vec![below(s, tb), same(tb, t)];
        sess.add_stuck(db, &policy, inputs.collect(), vec![b], constraints.clone());
        let expected: Vec<_> = constraints.into_iter().map(seen).collect();
        assert_eq!(policy.take_reduced(), expected, "{case}");
        assert!(sess.stuck_inputs_of(b).is_empty(), "{case}");
        // They only wait for the next incorporation now.
        assert_eq!(sess.pending_bounds().count(), 2, "{case}");
    }
}

#[test]
fn constraints_wait_until_every_open_input_is_fixed_and_read_what_it_is() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let (mut sess, [a, b, c, done], [ta, tb, tc, _]) = session(db);
    let policy = Scripted {
        order: vec![a, b],
        ..Scripted::default()
    };
    sess.fix(db, &policy, done, s);
    sess.push_bound(a, Bound::lower(s, CALL));
    sess.push_bound(b, Bound::lower(t, CALL));
    let source = BoundSource::Argument(1);
    sess.add_stuck(
        db,
        &policy,
        vec![a, done, b],
        vec![c],
        vec![
            related(array(db, tb), Rel::Compatible, tc, source),
            related(array(db, ta), Rel::Compatible, array(db, s), source),
        ],
    );
    assert_eq!(sess.stuck_inputs_of(c), [a, b]);
    assert!(policy.take_reduced().is_empty());
    sess.solve(db, &policy, CompletionMode::Full);
    assert_eq!(
        policy.take_reduced(),
        [(array(db, t), Rel::Compatible, tc, source)],
        "the second constraint relates `S[]` to itself"
    );
    assert_eq!(fixed(&sess, c), Some(array(db, t)));
    assert!(!sess.inconsistent && !sess.has_pending_work());
    // Every input was resolved before the output that depends on it.
    let order: Vec<_> = policy.fixations.take().iter().map(|(id, _)| *id).collect();
    assert_eq!(order, [done, a, b, c]);
}

/// Two lambdas that take each other's results, or an input the solve leaves to
/// the enclosing call, would wait for ever.
#[test]
fn constraints_are_reduced_against_what_is_known_when_nothing_is_left_to_fix() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let (mut sess, [a, b], [ta, tb]) = session(db);
    let policy = Scripted::default();
    sess.add_stuck(
        db,
        &policy,
        vec![a],
        vec![b],
        vec![below(array(db, ta), tb), below(s, ta), below(t, ta)],
    );
    sess.solve(db, &policy, CompletionMode::Applicability);
    // `α` was left open for want of bounds before the atom gave it two.
    assert_eq!([fixed(&sess, a), fixed(&sess, b)], [None, None]);
    assert!(!sess.has_pending_work());
    assert_eq!(bounds(&sess, a).len(), 2);
    assert_eq!(bounds(&sess, b), [Bound::lower(array(db, ta), CALL)]);
}

#[test]
fn each_atom_is_released_once_its_own_inputs_are_known() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let (mut sess, [a, b, c], [ta, tb, tc]) = session(db);
    let policy = Scripted {
        order: vec![c, b, a],
        ..Scripted::default()
    };
    // `α` decides `β`, which decides `γ`, and the atoms come the other way.
    sess.push_bound(a, Bound::lower(t, CALL));
    sess.add_stuck(
        db,
        &policy,
        vec![b],
        vec![c],
        vec![below(array(db, tb), tc)],
    );
    sess.add_stuck(
        db,
        &policy,
        vec![a],
        vec![b],
        vec![below(array(db, ta), tb)],
    );
    let policy = Scripted {
        order: vec![a, b, c],
        ..policy
    };
    sess.solve(db, &policy, CompletionMode::Full);
    let array_t = array(db, t);
    assert_eq!(
        [a, b, c].map(|id| fixed(&sess, id)),
        [Some(t), Some(array_t), Some(array(db, array_t))]
    );
}

/// A released constraint that fails is an argument that doesn't fit its
/// parameter; bounds that conflict afterwards are an inference failure.
#[test]
fn only_a_constraint_that_fails_itself_is_a_mismatched_argument() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t, u] = ["S", "T", "U"].map(|n| class(db, n));
    let [second, third] = [1, 2].map(BoundSource::Argument);
    let (_, _, [_, tb]) = session::<2>(db);
    for (case, constraints, mismatched) in [
        (
            "a mismatch",
            vec![
                related(s, Rel::Compatible, t, second),
                related(s, Rel::Compatible, u, third),
            ],
            Some(second),
        ),
        (
            "a conflict of bounds",
            vec![
                related(s, Rel::Compatible, tb, second),
                related(tb, Rel::Compatible, t, third),
            ],
            None,
        ),
    ] {
        let (mut sess, [a, b], _) = session(db);
        let policy = Scripted::default();
        sess.push_bound(a, Bound::lower(s, CALL));
        sess.add_stuck(db, &policy, vec![a], vec![b], constraints);
        sess.solve(db, &policy, CompletionMode::Full);
        assert!(sess.inconsistent, "{case}");
        assert_eq!(sess.stuck_failure, mismatched, "{case}");
    }
}

#[test]
fn a_constraint_released_into_a_failed_system_is_no_mismatch() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let (mut sess, [a, b], _) = session(db);
    let policy = Scripted::default();
    sess.add_stuck(db, &policy, vec![a], vec![b], vec![below(s, t)]);
    assert!(!sess.add_constraint(db, &policy, below(t, s)));
    sess.solve(db, &policy, CompletionMode::Full);
    assert_eq!(
        policy.take_reduced(),
        [seen(below(t, s)), seen(below(s, t))]
    );
    assert_eq!(sess.stuck_failure, None);
}

#[test]
fn a_released_constraint_is_reduced_for_the_invocation_it_belongs_to() {
    let db = TestDb::new();
    let db = db.db();
    let [s, raw, list, other] = ["S", "Raw", "List", "Other"].map(|n| class(db, n));
    let (mut sess, [a, b], [_, tb]) = session(db);
    let policy = Scripted {
        unchecked: vec![(raw, list), (raw, other)],
        ..Scripted::default()
    };
    sess.push_bound(a, Bound::lower(s, CALL));
    sess.current_owner = 7;
    sess.add_stuck(db, &policy, vec![a], vec![b], vec![below(raw, list)]);
    sess.current_owner = 8;
    sess.add_stuck(db, &policy, vec![a], vec![b], vec![below(raw, tb)]);
    sess.current_owner = 2;
    sess.push_bound(b, Bound::upper(other, CALL));
    // The target's own conversions don't count, and the atoms' do.
    sess.track_unchecked = false;
    sess.solve(db, &policy, CompletionMode::Full);
    assert!(!sess.inconsistent);
    assert!(sess.is_unchecked(7));
    // `Raw <: β <: Other` is found by incorporation, which belongs to the
    // invocation that solves and not to the one of the atom.
    assert!(!sess.is_unchecked(8));
    assert!(sess.is_unchecked(2));
    assert_eq!(sess.current_owner, 2);
    assert!(!sess.track_unchecked);
}

/// K2 resolves the fork points a postponed argument adds before it fixes the
/// next variable.
#[test]
fn a_fork_point_a_released_constraint_adds_comes_before_the_next_variable() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t, x] = ["S", "T", "X"].map(|n| class(db, n));
    for mode in [
        KotlinCompletionMode::Full,
        KotlinCompletionMode::UntilFirstLambda,
        KotlinCompletionMode::PclaPostponedCall,
    ] {
        let (mut sess, [a, b], [_, tb]) = session(db);
        let policy = Scripted {
            forks: vec![(x, tb, vec![same(tb, t)])],
            subtypes: vec![(s, t)],
            ..Scripted::default()
        };
        sess.push_bound(a, Bound::lower(s, CALL));
        sess.push_bound(b, Bound::lower(s, CALL));
        sess.add_stuck(db, &policy, vec![a], vec![b], vec![below(x, tb)]);
        sess.solve(db, &policy, CompletionMode::Kotlin(mode));
        // From its lower bound alone `β` would be `S`.
        assert_eq!(fixed(&sess, b), Some(t), "{mode:?}");
        assert!(!sess.inconsistent && !sess.has_pending_work(), "{mode:?}");
    }
}

/// Nothing is left to fix when the atom is reduced, and what it says can still
/// contradict the call.
#[test]
fn a_fork_point_the_last_released_constraint_adds_is_still_tried() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t, x] = ["S", "T", "X"].map(|n| class(db, n));
    for mode in [
        CompletionMode::Full,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
        CompletionMode::Kotlin(KotlinCompletionMode::Partial),
    ] {
        for holds in [true, false] {
            let (mut sess, [a], [ta]) = session(db);
            let branch = if holds { below(s, t) } else { below(x, t) };
            let policy = Scripted {
                forks: vec![(x, array(db, s), vec![branch])],
                subtypes: vec![(s, t)],
                ..Scripted::default()
            };
            sess.push_bound(a, Bound::lower(s, CALL));
            let waiting = below(x, array(db, ta));
            sess.add_stuck(db, &policy, vec![a], vec![], vec![waiting]);
            sess.solve(db, &policy, mode);
            assert_eq!(fixed(&sess, a), Some(s), "{mode:?}");
            assert_eq!(sess.inconsistent, !holds, "{mode:?}");
            // The argument itself fits in some way, as far as it says.
            assert_eq!(sess.stuck_failure, None, "{mode:?}");
        }
    }
}

#[test]
fn a_release_that_does_not_settle_ends_the_solve() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let (mut sess, [a, b], _) = session(db);
    let policy = Scripted {
        endless: vec![(s, t)],
        ..Scripted::default()
    };
    sess.push_bound(a, Bound::lower(s, CALL));
    sess.push_bound(b, Bound::lower(s, CALL));
    sess.add_stuck(db, &policy, vec![a], vec![b], vec![below(s, t)]);
    sess.solve(db, &policy, CompletionMode::Full);
    assert!(sess.unsettled);
    assert_eq!([fixed(&sess, a), fixed(&sess, b)], [Some(s), None]);
    assert_eq!(policy.solved_checks.get(), 0);
}
