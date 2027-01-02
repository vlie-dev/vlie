// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fixing a variable: javac's `SubstBounds` over every bound that names it,
//! and whom the rewritten bounds are attributed to.

use vlie_inference_constraints::{Bound, BoundKind, BoundSource, CaptureOf, InferenceSession, Rel};
use vlie_salsa::{Db, DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_model::{InferVarId, Type, TypeArg};

use crate::scripted::{CALL, Scripted, array, bounds, class, fixed, function, nullable, session};

const DECLARED: BoundSource = BoundSource::DeclaredBound;
const FROM_DECLARED: BoundSource = BoundSource::IncorporatedFromDeclaredBound;
const DERIVED: BoundSource = BoundSource::Incorporated;

/// Every source that says something the call itself added.
const INFORMING: [BoundSource; 7] = [
    CALL,
    BoundSource::ExpectedType,
    BoundSource::Receiver,
    BoundSource::BuilderBody(3),
    BoundSource::Explicit,
    DERIVED,
    FROM_DECLARED,
];

fn hold<'db>(
    sess: &mut InferenceSession<'db>,
    db: &'db dyn Db,
    policy: &Scripted<'db>,
    new: &[(InferVarId, Bound<'db>)],
) {
    for &(id, bound) in new {
        sess.push_bound(id, bound);
    }
    sess.incorporate(db, policy);
    policy.take_reduced();
}

#[test]
fn a_fixed_variable_is_replaced_in_every_bound_that_names_it() {
    use BoundKind::{Equal, Lower, Upper};
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    for kind in [Lower, Upper, Equal] {
        let (mut sess, [a, b, c], [ta, tb, _]) = session(db);
        let policy = Scripted::default();
        let bound = |ty| Bound {
            kind,
            ty,
            source: BoundSource::Argument(1),
        };
        hold(
            &mut sess,
            db,
            &policy,
            &[(b, bound(array(db, ta))), (c, bound(function(db, ta, tb)))],
        );
        sess.fix(db, &policy, a, t);
        assert_eq!(fixed(&sess, a), Some(t), "{kind:?}");
        // The rewritten bound replaces the other one, or `α` would read as a
        // proper type beside its instantiation.
        assert_eq!(bounds(&sess, b), [bound(array(db, t))], "{kind:?}");
        let of_c = bounds(&sess, c);
        assert_eq!(of_c[0], bound(function(db, t, tb)), "{kind:?}");
        assert!(policy.fixations.take().len() == 1, "{kind:?}");
    }
}

#[test]
fn a_bound_that_does_not_name_the_fixed_variable_stays() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let (mut sess, [a, b], [_, tb]) = session(db);
    let policy = Scripted::default();
    let others = [
        Bound::upper(array(db, tb), CALL),
        Bound::upper(array(db, s), DECLARED),
    ];
    hold(&mut sess, db, &policy, &others.map(|bound| (b, bound)));
    let before = bounds(&sess, b);
    sess.fix(db, &policy, a, t);
    assert_eq!(bounds(&sess, b), before);
    assert_eq!(fixed(&sess, b), None);
    assert!(policy.take_reduced().is_empty());
}

#[test]
fn a_rewritten_bound_is_checked_against_the_others() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    for holds in [true, false] {
        let (mut sess, [a, b], [ta, _]) = session(db);
        let mut policy = Scripted {
            subtypes: vec![(s, array(db, ta))],
            ..Scripted::default()
        };
        hold(
            &mut sess,
            db,
            &policy,
            &[
                (b, Bound::lower(s, CALL)),
                (b, Bound::upper(array(db, ta), CALL)),
            ],
        );
        assert!(!sess.inconsistent);
        if holds {
            policy.subtypes.push((s, array(db, t)));
        }
        sess.fix(db, &policy, a, t);
        assert_eq!(
            policy.take_reduced(),
            [(s, Rel::SubtypeUnchecked, array(db, t), DERIVED)]
        );
        assert_eq!(sess.inconsistent, !holds);
        assert!(!sess.has_pending_work());
    }
}

/// The type parameter a declared bound names carries what the call said of it
/// into the bound, as crossing the two bounds would (REQ-5849).
#[test]
fn a_rewritten_declared_bound_says_whether_the_call_informed_it() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let cases = INFORMING
        .map(|source| (Some(source), true))
        .into_iter()
        .chain([(Some(DECLARED), false), (None, false)]);
    for (source, informed) in cases {
        let (mut sess, [a, b, c, d], [ta, ..]) = session(db);
        let policy = Scripted::default();
        sess.nullable_occurrences = true;
        let argument = BoundSource::Argument(5);
        hold(
            &mut sess,
            db,
            &policy,
            &[
                (b, Bound::upper(array(db, ta), DECLARED)),
                (c, Bound::upper(nullable(db, ta), DECLARED)),
                (d, Bound::upper(array(db, ta), argument)),
            ],
        );
        if let Some(source) = source {
            hold(
                &mut sess,
                db,
                &policy,
                &[(a, Bound::lower(array(db, t), source))],
            );
        }
        sess.fix(db, &policy, a, t);
        let [compound, variable, equality] = if informed {
            [FROM_DECLARED, DERIVED, DERIVED]
        } else {
            [DECLARED; 3]
        };
        assert_eq!(
            bounds(&sess, b),
            [Bound::upper(array(db, t), compound)],
            "{source:?}"
        );
        assert_eq!(
            bounds(&sess, c),
            [Bound::upper(nullable(db, t), variable)],
            "{source:?}"
        );
        assert_eq!(
            bounds(&sess, d),
            [Bound::upper(array(db, t), argument)],
            "{source:?}"
        );
        assert_eq!(
            policy.fixations.take(),
            [(a, Bound::equal(t, equality))],
            "{source:?}"
        );
    }
}

/// A variable pinned to the poison type says nothing of the ones it bounds.
#[test]
fn a_variable_fixed_to_error_leaves_no_bound_of_it_behind() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let error = Type::new_error(db);
    let (mut sess, [a, b, c], [ta, ..]) = session(db);
    sess.nullable_occurrences = true;
    let policy = Scripted::default();
    hold(
        &mut sess,
        db,
        &policy,
        &[
            (a, Bound::lower(array(db, s), CALL)),
            (b, Bound::upper(nullable(db, ta), DECLARED)),
            (c, Bound::upper(array(db, ta), DECLARED)),
            (b, Bound::upper(t, DECLARED)),
        ],
    );
    sess.fix(db, &policy, a, error);
    assert_eq!(bounds(&sess, b), [Bound::upper(t, DECLARED)]);
    // What the call said of `α` is not what it is fixed to.
    assert_eq!(bounds(&sess, c), [Bound::upper(array(db, error), DECLARED)]);
    assert_eq!(
        policy.fixations.take(),
        [(a, Bound::equal(error, DECLARED))]
    );
    assert!(policy.take_reduced().is_empty());
}

#[test]
fn a_bound_rewritten_to_one_already_held_is_held_once_for_each_attribution() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    for (held, rewritten, both) in [
        (CALL, BoundSource::Argument(1), false),
        (DECLARED, CALL, true),
        (FROM_DECLARED, CALL, true),
        (CALL, FROM_DECLARED, true),
    ] {
        let (mut sess, [a, b], [ta, _]) = session(db);
        let policy = Scripted::default();
        let held = Bound::lower(array(db, t), held);
        hold(
            &mut sess,
            db,
            &policy,
            &[(b, held), (b, Bound::lower(array(db, ta), rewritten))],
        );
        sess.fix(db, &policy, a, t);
        let mut expected = vec![held];
        if both {
            expected.push(Bound {
                source: rewritten,
                ..held
            });
        }
        assert_eq!(bounds(&sess, b), expected, "{held:?}, {rewritten:?}");
    }
}

#[test]
fn bounds_rewritten_to_one_type_are_held_once() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let (mut sess, [a, b], [ta, _]) = session(db);
    let policy = Scripted::default();
    let both = function(db, t, t);
    hold(
        &mut sess,
        db,
        &policy,
        &[
            (b, Bound::lower(function(db, ta, ta), CALL)),
            (b, Bound::lower(function(db, ta, t), CALL)),
            (b, Bound::lower(function(db, t, ta), CALL)),
        ],
    );
    sess.fix(db, &policy, a, t);
    assert_eq!(bounds(&sess, b), [Bound::lower(both, CALL)]);
}

#[test]
fn a_bound_is_rewritten_once_for_each_variable_it_names() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let (mut sess, [a, b, c], [ta, tb, _]) = session(db);
    let policy = Scripted::default();
    hold(
        &mut sess,
        db,
        &policy,
        &[(c, Bound::lower(function(db, ta, tb), CALL))],
    );
    sess.fix(db, &policy, a, s);
    assert_eq!(bounds(&sess, c), [Bound::lower(function(db, s, tb), CALL)]);
    sess.fix(db, &policy, b, t);
    assert_eq!(bounds(&sess, c), [Bound::lower(function(db, s, t), CALL)]);
}

/// A variable fixed to a fresh type variable bounded by `α <: α[]` keeps that
/// bound: with the fresh type in it, it would ask the type to be its own
/// argument, which the upward projection of its uses never is (JLS 4.10.5).
#[test]
fn a_fresh_type_variable_keeps_the_bound_it_was_made_from() {
    let db = TestDb::new();
    let db = db.db();
    let [s, fresh, other] = ["S", "Fresh", "Other"].map(|n| class(db, n));
    let owner = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &["Box"]));
    let capture = CaptureOf {
        owner,
        index: 0,
        wildcard: TypeArg::Star,
        declared: None,
        group: None,
    };
    let (_, _, [ta, _]) = session::<2>(db);
    let own = array(db, ta);
    for (case, extra, captured, ty, kept) in [
        ("upper bounds alone", None, false, fresh, true),
        ("another type", None, false, other, false),
        (
            "a lower bound",
            Some(Bound::lower(s, CALL)),
            false,
            fresh,
            false,
        ),
        (
            "an equality",
            Some(Bound::equal(s, CALL)),
            false,
            fresh,
            false,
        ),
        ("a capture variable", None, true, fresh, false),
    ] {
        let (mut sess, [a, b], _) = session(db);
        let policy = Scripted {
            fresh: vec![(a, fresh)],
            subtypes: vec![
                (s, own),
                (s, array(db, s)),
                (s, array(db, ty)),
                (fresh, own),
            ],
            ..Scripted::default()
        };
        if captured {
            sess.mark_captured(a, capture.clone());
        }
        hold(
            &mut sess,
            db,
            &policy,
            &[(a, Bound::upper(own, CALL)), (b, Bound::upper(own, CALL))],
        );
        if let Some(extra) = extra {
            hold(&mut sess, db, &policy, &[(a, extra)]);
        }
        sess.fix(db, &policy, a, ty);
        assert!(!sess.inconsistent, "{case}: {:?}", sess.failure);
        let uppers = |id| -> Vec<Type<'_>> {
            let var = sess.var(id).expect("registered");
            var.bounds.upper.iter().map(|b| b.ty).collect()
        };
        assert_eq!(uppers(a).contains(&own), kept, "{case}");
        assert_eq!(uppers(a).contains(&array(db, ty)), !kept, "{case}");
        // A bound of another variable is rewritten all the same.
        assert!(!uppers(b).contains(&own), "{case}");
        assert!(uppers(b).contains(&array(db, ty)), "{case}");
    }
}

/// `β?` isn't `β`, so `α <: β?` leaves no bound on `β` until `α` is known.
#[test]
fn a_nullable_bound_reaches_its_variable_when_the_other_one_is_fixed() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let (_, _, [_, tb]) = session::<2>(db);
    let question = nullable(db, tb);
    for (above, source, informed, expected_source) in [
        (true, CALL, false, CALL),
        (false, CALL, false, CALL),
        (true, DECLARED, false, DECLARED),
        (true, DECLARED, true, DERIVED),
        (false, DECLARED, true, DERIVED),
    ] {
        let (mut sess, [a, _], _) = session::<2>(db);
        sess.nullable_occurrences = true;
        let policy = Scripted {
            subtypes: vec![(t, question), (question, t), (array(db, t), question)],
            ..Scripted::default()
        };
        let bound = if above {
            Bound::upper(question, source)
        } else {
            Bound::lower(question, source)
        };
        hold(&mut sess, db, &policy, &[(a, bound)]);
        if informed {
            // An upper bound informs as well, and crosses with neither.
            let call = if above {
                Bound::upper(t, CALL)
            } else {
                Bound::lower(t, CALL)
            };
            hold(&mut sess, db, &policy, &[(a, call)]);
        }
        sess.fix(db, &policy, a, t);
        let (lhs, rhs) = if above { (t, question) } else { (question, t) };
        assert_eq!(
            policy.take_reduced(),
            [(lhs, Rel::SubtypeUnchecked, rhs, expected_source)],
            "above {above}, {source:?}, informed {informed}"
        );
    }
}

#[test]
fn a_bound_by_its_own_nullable_form_holds_of_the_instantiation() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let (mut sess, [a], [ta]) = session(db);
    sess.nullable_occurrences = true;
    let policy = Scripted {
        subtypes: vec![(t, nullable(db, t))],
        ..Scripted::default()
    };
    hold(
        &mut sess,
        db,
        &policy,
        &[(a, Bound::upper(nullable(db, ta), DECLARED))],
    );
    sess.fix(db, &policy, a, t);
    assert_eq!(
        policy.take_reduced(),
        [(t, Rel::SubtypeUnchecked, nullable(db, t), DECLARED)]
    );
    assert_eq!(bounds(&sess, a), [Bound::upper(nullable(db, t), DECLARED)]);
}

/// K2 incorporates a fixation as an equality before it substitutes it, so
/// `β[] <: α` and `α := T[]` give `β = T`.
#[test]
fn a_policy_reads_a_fixation_while_the_variable_is_still_open() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    for incorporates_fixations in [true, false] {
        let (mut sess, [a, b], [_, tb]) = session(db);
        let policy = Scripted {
            incorporates_fixations,
            ..Scripted::default()
        };
        hold(
            &mut sess,
            db,
            &policy,
            &[(a, Bound::lower(array(db, tb), CALL))],
        );
        sess.fix(db, &policy, a, array(db, t));
        let expected = if incorporates_fixations {
            vec![Bound::equal(t, DERIVED)]
        } else {
            vec![]
        };
        assert_eq!(bounds(&sess, b), expected);
    }
}

#[test]
fn fixing_a_variable_the_session_does_not_hold_changes_nothing() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let (mut sess, [a], _) = session(db);
    let policy = Scripted::default();
    let held = Bound::lower(t, CALL);
    hold(&mut sess, db, &policy, &[(a, held)]);
    sess.fix(db, &policy, InferVarId::new(9), t);
    assert_eq!(sess.var_count(), 1);
    assert_eq!(fixed(&sess, a), None);
    assert_eq!(bounds(&sess, a), [held]);
}
