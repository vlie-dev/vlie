// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JLS 18.3.1's substitution: `α = U` with `U` proper, and a bound that
//! mentions `α`, imply the bound with `U` in its place.

use vlie_inference_constraints::{Bound, BoundKind, BoundSource, InferenceSession, Rel};
use vlie_salsa::{Db, TestDb};
use vlie_type_model::InferVarId;

use crate::scripted::{CALL, Scripted, array, bounds, class, function, nullable, seen, session};

const DERIVED: BoundSource = BoundSource::Incorporated;

fn incorporate_each<'db>(
    sess: &mut InferenceSession<'db>,
    db: &'db dyn Db,
    policy: &Scripted<'db>,
    new: &[(InferVarId, Bound<'db>)],
) {
    for &(id, bound) in new {
        sess.push_bound(id, bound);
        sess.incorporate(db, policy);
    }
}

#[test]
fn a_bound_that_names_a_known_variable_is_joined_by_what_it_stands_for() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let array_t = array(db, t);
    for kind in [BoundKind::Lower, BoundKind::Upper, BoundKind::Equal] {
        for equality_last in [false, true] {
            let case = (kind, equality_last);
            let (mut sess, [a, b], [ta, tb]) = session(db);
            let policy = Scripted::default();
            let open = Bound {
                kind,
                ty: array(db, ta),
                source: CALL,
            };
            let mut new = [(a, Bound::equal(t, CALL)), (b, open)];
            if equality_last {
                new.reverse();
            }
            incorporate_each(&mut sess, db, &policy, &new);
            let expected = match kind {
                BoundKind::Lower => (array_t, Rel::SubtypeUnchecked, tb, DERIVED),
                BoundKind::Upper => (tb, Rel::SubtypeUnchecked, array_t, DERIVED),
                BoundKind::Equal => (tb, Rel::Equal, array_t, DERIVED),
            };
            let reduced = policy.take_reduced();
            assert_eq!(reduced[0], expected, "{case:?}");
            // `α` isn't fixed, so the bound that names it stays.
            let proper = Bound {
                ty: array_t,
                source: DERIVED,
                ..open
            };
            assert_eq!(bounds(&sess, b), [open, proper], "{case:?}");
        }
    }
}

#[test]
fn a_substituted_declared_bound_says_what_the_call_added() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    for (declared_ty, equality, expected) in [
        (true, BoundSource::DeclaredBound, BoundSource::DeclaredBound),
        (true, CALL, BoundSource::IncorporatedFromDeclaredBound),
        // The bound `β <: α` only relates two variables.
        (false, CALL, DERIVED),
    ] {
        let (mut sess, [a, b], [ta, _]) = session(db);
        let policy = Scripted::default();
        let named = if declared_ty { array(db, ta) } else { ta };
        let proper = if declared_ty { array(db, t) } else { t };
        incorporate_each(
            &mut sess,
            db,
            &policy,
            &[
                (b, Bound::upper(named, BoundSource::DeclaredBound)),
                (a, Bound::equal(t, equality)),
            ],
        );
        let derived = bounds(&sess, b)
            .into_iter()
            .find(|bound| bound.ty == proper)
            .expect("the substituted bound");
        assert_eq!(
            derived,
            Bound::upper(proper, expected),
            "{equality:?}, compound {declared_ty}"
        );
    }
}

/// `γ :> (α) -> β` with both known is one constraint. Substituting one
/// variable after the other would make a bound of every subset of them.
#[test]
fn every_known_variable_of_a_bound_is_substituted_at_once() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let (mut sess, [a, b, c], [ta, tb, tc]) = session(db);
    let policy = Scripted::default();
    incorporate_each(
        &mut sess,
        db,
        &policy,
        &[
            (a, Bound::equal(s, CALL)),
            (b, Bound::equal(t, CALL)),
            (c, Bound::lower(function(db, ta, tb), CALL)),
        ],
    );
    let expected = (function(db, s, t), Rel::SubtypeUnchecked, tc, DERIVED);
    assert_eq!(policy.take_reduced(), [expected]);
    assert_eq!(bounds(&sess, c).len(), 2);
}

#[test]
fn a_bound_with_an_unknown_variable_left_takes_what_is_known() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let (mut sess, [a, b, c], [ta, tb, tc]) = session(db);
    let policy = Scripted::default();
    incorporate_each(
        &mut sess,
        db,
        &policy,
        &[
            (c, Bound::lower(function(db, ta, tb), CALL)),
            (a, Bound::equal(s, CALL)),
        ],
    );
    let half = function(db, s, tb);
    assert_eq!(
        policy.take_reduced(),
        [(half, Rel::SubtypeUnchecked, tc, DERIVED)]
    );
    // `β` takes its place in both bounds now, and both say the same.
    incorporate_each(&mut sess, db, &policy, &[(b, Bound::equal(t, CALL))]);
    let whole = (function(db, s, t), Rel::SubtypeUnchecked, tc, DERIVED);
    assert_eq!(policy.take_reduced(), [whole]);
}

/// An F-bound `α <: α[]` with `α = T` asks `T <: T[]` of `T` itself.
#[test]
fn a_bound_that_names_its_own_variable_is_substituted_on_both_sides() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let array_t = array(db, t);
    for (kind, expected) in [
        (
            BoundKind::Upper,
            (t, Rel::SubtypeUnchecked, array_t, DERIVED),
        ),
        (
            BoundKind::Lower,
            (array_t, Rel::SubtypeUnchecked, t, DERIVED),
        ),
        (BoundKind::Equal, (t, Rel::Equal, array_t, DERIVED)),
    ] {
        let (mut sess, [a], [ta]) = session(db);
        let policy = Scripted {
            subtypes: vec![
                (t, array_t),
                (array_t, t),
                (t, array(db, ta)),
                (array(db, ta), t),
            ],
            // `T = α[]` is the pair of two equalities, which is not what this
            // is about.
            unchecked: vec![(t, array(db, ta))],
            ..Scripted::default()
        };
        let own = Bound {
            kind,
            ty: array(db, ta),
            source: CALL,
        };
        incorporate_each(
            &mut sess,
            db,
            &policy,
            &[(a, own), (a, Bound::equal(t, CALL))],
        );
        assert!(policy.take_reduced().contains(&expected), "{kind:?}");
    }
}

#[test]
fn the_newest_equality_is_substituted_beside_an_older_one() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let (mut sess, [a, b], [ta, _]) = session(db);
    let policy = Scripted {
        // `T = S` holds, as two spellings of one type do.
        unchecked: vec![(t, s)],
        ..Scripted::default()
    };
    incorporate_each(
        &mut sess,
        db,
        &policy,
        &[
            (b, Bound::upper(array(db, ta), CALL)),
            (a, Bound::equal(s, CALL)),
            (a, Bound::equal(t, CALL)),
        ],
    );
    assert!(!sess.inconsistent);
    let uppers: Vec<_> = bounds(&sess, b).iter().map(|b| b.ty).collect();
    assert_eq!(uppers, [array(db, ta), array(db, s), array(db, t)]);
}

#[test]
fn an_equality_with_an_open_type_is_substituted_once_it_is_proper() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let (mut sess, [a, b, c], [ta, tb, _]) = session(db);
    let policy = Scripted::default();
    let open = Bound::upper(array(db, ta), CALL);
    incorporate_each(
        &mut sess,
        db,
        &policy,
        &[(a, Bound::equal(array(db, tb), CALL)), (c, open)],
    );
    assert!(policy.take_reduced().is_empty());
    assert_eq!(bounds(&sess, c), [open]);
    incorporate_each(&mut sess, db, &policy, &[(b, Bound::equal(t, CALL))]);
    assert_eq!(
        bounds(&sess, c),
        [open, Bound::upper(array(db, array(db, t)), DERIVED)]
    );
}

#[test]
fn the_bounds_of_a_fixed_variable_are_not_rewritten() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let (mut sess, [a, b], [ta, _]) = session(db);
    let policy = Scripted::default();
    let held = Bound::lower(array(db, ta), CALL);
    incorporate_each(&mut sess, db, &policy, &[(b, held)]);
    sess.fix(db, &policy, b, t);
    incorporate_each(&mut sess, db, &policy, &[(a, Bound::equal(s, CALL))]);
    assert!(policy.take_reduced().is_empty());
    assert_eq!(bounds(&sess, b), [held]);
}

/// What a fixed variable stands for is its instantiation, whatever equality
/// led to it, so a bound that names one is proper as it is.
#[test]
fn a_fixed_variable_has_no_equality_to_substitute() {
    let db = TestDb::new();
    let db = db.db();
    let s = class(db, "S");
    let (mut sess, [a, b], [ta, _]) = session(db);
    let policy = Scripted::default();
    incorporate_each(&mut sess, db, &policy, &[(a, Bound::equal(s, CALL))]);
    sess.fix(db, &policy, a, s);
    let late = Bound::upper(array(db, ta), CALL);
    incorporate_each(&mut sess, db, &policy, &[(b, late)]);
    assert!(policy.take_reduced().is_empty());
    assert_eq!(bounds(&sess, b), [late]);
}

#[test]
fn a_contradicted_substitution_stops_the_others() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let (mut sess, [a, b], [ta, _]) = session(db);
    let policy = Scripted {
        subtypes: vec![(t, array(db, ta))],
        ..Scripted::default()
    };
    let open = Bound::upper(array(db, ta), CALL);
    incorporate_each(
        &mut sess,
        db,
        &policy,
        &[(a, open), (b, open), (a, Bound::equal(t, CALL))],
    );
    let failed = (t, Rel::SubtypeUnchecked, array(db, t), DERIVED);
    assert_eq!(sess.failure.map(seen), Some(failed));
    assert_eq!(policy.take_reduced().last(), Some(&failed));
    assert_eq!(bounds(&sess, b), [open]);
}

#[test]
fn a_nullable_occurrence_takes_the_solution_made_nullable() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let (mut sess, [a, b], [ta, _]) = session(db);
    sess.nullable_occurrences = true;
    let policy = Scripted::default();
    let open = Bound::lower(nullable(db, ta), CALL);
    incorporate_each(
        &mut sess,
        db,
        &policy,
        &[(b, open), (a, Bound::equal(t, CALL))],
    );
    assert_eq!(
        bounds(&sess, b),
        [open, Bound::lower(nullable(db, t), DERIVED)]
    );
}
