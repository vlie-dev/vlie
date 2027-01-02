// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How much each completion mode decides, and which variables it leaves for
//! the enclosing call.

use vlie_inference_constraints::{
    Bound, BoundSource, CompletionMode, InferenceSession, KotlinCompletionMode,
};
use vlie_salsa::{Db, TestDb};
use vlie_type_model::{InferVarId, Type};

use crate::scripted::{CALL, Scripted, array, below, class, fixed, function, same, session};

const DECLARED: BoundSource = BoundSource::DeclaredBound;
const PARTIAL: CompletionMode = CompletionMode::Kotlin(KotlinCompletionMode::Partial);
const UNTIL_FIRST_LAMBDA: CompletionMode =
    CompletionMode::Kotlin(KotlinCompletionMode::UntilFirstLambda);
const MODES: [CompletionMode; 6] = [
    CompletionMode::Full,
    CompletionMode::Applicability,
    CompletionMode::Kotlin(KotlinCompletionMode::Full),
    PARTIAL,
    UNTIL_FIRST_LAMBDA,
    CompletionMode::Kotlin(KotlinCompletionMode::PclaPostponedCall),
];

#[test]
fn a_mode_is_partial_when_it_decides_less_than_the_call() {
    assert_eq!(
        MODES.map(CompletionMode::is_partial),
        [false, true, false, true, false, false]
    );
}

#[derive(Copy, Clone, Debug, PartialEq)]
enum Left {
    Solved,
    Error,
    Open,
}

fn outcome<'db>(db: &'db dyn Db, sess: &InferenceSession<'db>, id: InferVarId) -> Left {
    match fixed(sess, id) {
        None => Left::Open,
        Some(t) if t == Type::new_error(db) => Left::Error,
        Some(_) => Left::Solved,
    }
}

/// Java's applicability inference takes no upper bound (JLS 18.5.1), and K2
/// fixes nothing early that only a declared bound speaks of.
#[test]
fn a_mode_decides_a_variable_by_what_its_bounds_come_from() {
    use Left::{Error, Open, Solved};
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let (_, _, [_, other]) = session::<2>(db);
    for (case, bound, expected) in [
        ("no bound", None, [Error, Open, Error, Open, Open, Open]),
        (
            "a declared upper bound",
            Some(Bound::upper(t, DECLARED)),
            [Solved, Open, Solved, Open, Open, Open],
        ),
        (
            "an upper bound of the call",
            Some(Bound::upper(t, CALL)),
            [Solved, Open, Solved, Solved, Solved, Solved],
        ),
        ("a lower bound", Some(Bound::lower(t, CALL)), [Solved; 6]),
        ("an equality", Some(Bound::equal(t, CALL)), [Solved; 6]),
        (
            "a bound by an open variable",
            Some(Bound::lower(array(db, other), CALL)),
            [Error, Open, Error, Open, Open, Open],
        ),
    ] {
        for (mode, expected) in MODES.into_iter().zip(expected) {
            let (mut sess, [a, b], _) = session(db);
            let policy = Scripted {
                order: vec![a],
                ..Scripted::default()
            };
            if let Some(bound) = bound {
                sess.push_bound(a, bound);
            }
            sess.solve(db, &policy, mode);
            assert_eq!(outcome(db, &sess, a), expected, "{case} in {mode:?}");
            let full = matches!(
                mode,
                CompletionMode::Full | CompletionMode::Kotlin(KotlinCompletionMode::Full)
            );
            let empty = if full { Error } else { Open };
            assert_eq!(outcome(db, &sess, b), empty, "{case} in {mode:?}");
            // Declared bounds are checked once everything is decided.
            assert_eq!(
                policy.solved_checks.get(),
                usize::from(full),
                "{case} in {mode:?}"
            );
            assert!(!sess.inconsistent, "{case} in {mode:?}");
        }
    }
}

#[test]
fn a_variable_left_open_is_decided_by_the_next_full_solve_alone() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    for left_by in [CompletionMode::Applicability, PARTIAL, UNTIL_FIRST_LAMBDA] {
        for (next, decided) in MODES
            .into_iter()
            .zip([true, false, true, false, false, false])
        {
            let (mut sess, [a], _) = session(db);
            let policy = Scripted::default();
            sess.solve(db, &policy, left_by);
            assert_eq!(fixed(&sess, a), None);
            sess.push_bound(a, Bound::lower(t, CALL));
            sess.solve(db, &policy, next);
            assert_eq!(
                fixed(&sess, a),
                decided.then_some(t),
                "{next:?} after {left_by:?}"
            );
        }
    }
}

/// A callback's result can still narrow a variable only the callback gives,
/// unless it is known from below, or a nested lambda needs its function type.
#[test]
fn a_callbacks_output_waits_for_the_callback_in_until_first_lambda() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let callback = function(db, t, t);
    let (_, _, [_, other]) = session::<2>(db);
    for (case, new, waits) in [
        ("an upper bound", vec![Bound::upper(t, CALL)], true),
        (
            "a function type above",
            vec![Bound::upper(callback, CALL)],
            false,
        ),
        ("a lower bound", vec![Bound::lower(t, CALL)], false),
        ("an equality", vec![Bound::equal(t, CALL)], false),
        (
            "an upper bound beside an open lower one",
            vec![Bound::lower(array(db, other), CALL), Bound::upper(t, CALL)],
            true,
        ),
    ] {
        for (mode, output, waits) in [
            (UNTIL_FIRST_LAMBDA, true, waits),
            (UNTIL_FIRST_LAMBDA, false, false),
            (
                CompletionMode::Kotlin(KotlinCompletionMode::PclaPostponedCall),
                true,
                false,
            ),
            (
                CompletionMode::Kotlin(KotlinCompletionMode::Full),
                true,
                false,
            ),
        ] {
            let (mut sess, [a, _], _) = session::<2>(db);
            let policy = Scripted {
                order: vec![a],
                subtypes: vec![(array(db, other), t)],
                ..Scripted::default()
            };
            if output {
                sess.mark_postponed_output(a);
            }
            for bound in &new {
                sess.push_bound(a, *bound);
            }
            sess.solve(db, &policy, mode);
            assert_eq!(
                fixed(&sess, a).is_none(),
                waits,
                "{case} in {mode:?}, output {output}"
            );
        }
    }
}

/// `next_to_fix` may offer a variable at a wider step set at once. An output
/// with upper bounds alone waits whichever step finds its solution.
#[test]
fn an_output_solved_from_its_upper_bounds_by_a_narrow_step_waits_too() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    for (bound, waits) in [
        (Bound::upper(t, CALL), true),
        (Bound::lower(t, CALL), false),
    ] {
        let (mut sess, [a], _) = session(db);
        let policy = Scripted {
            solved_by_any_step: true,
            ..Scripted::default()
        };
        sess.mark_postponed_output(a);
        sess.push_bound(a, bound);
        sess.solve(db, &policy, UNTIL_FIRST_LAMBDA);
        assert_eq!(fixed(&sess, a).is_none(), waits, "{bound:?}");
    }
}

/// K2's `isVariableRelatedToTopLevelType`: what the return type of a call
/// depends on is for the enclosing call to decide.
#[test]
fn a_partial_solve_leaves_what_the_return_type_reaches() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let (mut sess, [a, b, c, d], [ta, _, tc, _]) = session(db);
    for id in [a, b, c, d] {
        sess.push_bound(id, Bound::lower(t, CALL));
    }
    // `α` is in the return type, `β` bounds it, and `γ` is bounded by `β`.
    sess.set_return_type(array(db, ta));
    sess.push_bound(b, Bound::upper(array(db, ta), DECLARED));
    sess.push_bound(b, Bound::upper(array(db, tc), DECLARED));
    let policy = Scripted {
        subtypes: vec![(t, array(db, ta)), (t, array(db, tc)), (t, array(db, t))],
        ..Scripted::default()
    };
    sess.solve(db, &policy, PARTIAL);
    assert_eq!(
        [a, b, c, d].map(|id| fixed(&sess, id)),
        [None, None, None, Some(t)]
    );
    assert!(!sess.inconsistent, "{:?}", sess.failure);
    // The same bounds decide everything once the call stands alone.
    sess.solve(db, &policy, CompletionMode::Full);
    assert!(sess.vars().iter().all(|v| v.instantiation == Some(t)));
}

#[test]
fn a_partial_solve_reads_the_return_type_through_what_is_fixed() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let (mut sess, [a, b], [ta, tb]) = session(db);
    let policy = Scripted::default();
    sess.set_return_type(ta);
    sess.fix(db, &policy, a, array(db, tb));
    sess.push_bound(b, Bound::lower(t, CALL));
    sess.solve(db, &policy, PARTIAL);
    assert_eq!(fixed(&sess, b), None);
}

/// A postponed argument can tie a variable to the return type after the solve
/// began.
#[test]
fn a_partial_solve_reads_the_return_type_again_when_bounds_changed() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    for (case, known_input) in [("released", true), ("released for want of more", false)] {
        let (mut sess, [input, a, b], [_, ta, tb]) = session(db);
        let policy = Scripted::default();
        sess.set_return_type(ta);
        if known_input {
            sess.push_bound(input, Bound::lower(t, CALL));
            // `β` has a bound of the call, so it would be fixed next.
            sess.push_bound(b, Bound::lower(t, CALL));
        }
        sess.add_stuck(
            db,
            &policy,
            vec![input],
            vec![b],
            vec![below(tb, ta), below(t, tb)],
        );
        sess.solve(db, &policy, PARTIAL);
        assert_eq!(fixed(&sess, input), known_input.then_some(t), "{case}");
        assert_eq!([fixed(&sess, a), fixed(&sess, b)], [None; 2], "{case}");
        assert!(!sess.has_pending_work(), "{case}");
    }
}

/// K2's `hasUnprocessedConstraintsInForks`: a variable a fork point still
/// constrains isn't ready, as its own bounds could rule out every branch.
#[test]
fn a_partial_solve_leaves_what_a_fork_point_constrains() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t, u, x] = ["S", "T", "U", "X"].map(|n| class(db, n));
    let (mut sess, [a, b], [ta, tb]) = session(db);
    let policy = Scripted {
        forks: vec![(x, array(db, ta), vec![same(ta, t), same(ta, u)])],
        subtypes: vec![(s, t)],
        ..Scripted::default()
    };
    for c in [below(x, array(db, ta)), below(s, ta), below(s, tb)] {
        assert!(sess.add_constraint(db, &policy, c));
    }
    sess.solve(db, &policy, PARTIAL);
    assert_eq!([fixed(&sess, a), fixed(&sess, b)], [None, Some(s)]);
    assert!(!sess.inconsistent, "{:?}", sess.failure);
    assert!(sess.has_pending_work());
    sess.solve(
        db,
        &policy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert_eq!(fixed(&sess, a), Some(t));
    assert!(!sess.inconsistent);
}
