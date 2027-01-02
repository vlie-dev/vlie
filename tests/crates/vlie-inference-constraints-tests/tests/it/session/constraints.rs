// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a session takes one constraint: what the policy is asked, what is
//! queued, and what a contradiction is attributed to.

use vlie_inference_constraints::{Bound, BoundSource, Rel};
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, Type};

use crate::scripted::{CALL, Scripted, array, below, class, related, same, seen, session};

#[test]
fn a_type_related_to_itself_is_never_reduced() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, _, [a]) = session(db);
    let policy = Scripted::default();
    for t in [class(db, "T"), a, array(db, a)] {
        for rel in [
            Rel::Subtype,
            Rel::SubtypeUnchecked,
            Rel::Equal,
            Rel::Compatible,
        ] {
            assert!(sess.add_constraint(db, &policy, related(t, rel, t, CALL)));
        }
    }
    assert!(policy.take_reduced().is_empty());
    assert!(!sess.has_pending_work());
}

#[test]
fn what_a_constraint_reduces_to_is_queued_and_not_incorporated() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [a, b], [ta, tb]) = session(db);
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let policy = Scripted::default();
    let source = BoundSource::Argument(4);
    for (c, id, bound) in [
        (
            related(ta, Rel::Subtype, t, source),
            a,
            Bound::upper(t, source),
        ),
        (
            related(s, Rel::Compatible, ta, source),
            a,
            Bound::lower(s, source),
        ),
        (
            related(tb, Rel::Equal, s, source),
            b,
            Bound::equal(s, source),
        ),
    ] {
        assert!(sess.add_constraint(db, &policy, c));
        assert_eq!(policy.take_reduced(), [seen(c)]);
        assert_eq!(sess.pending_bounds().last(), Some((id, bound)));
    }
    assert!(sess.vars().iter().all(|v| v.bounds.is_empty()));
}

#[test]
fn the_first_constraint_that_fails_is_what_the_session_fails_for() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, _, _) = session::<0>(db);
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let policy = Scripted {
        subtypes: vec![(s, t)],
        ..Scripted::default()
    };
    assert!(sess.add_constraint(db, &policy, below(s, t)));
    assert!(!sess.inconsistent && sess.failure.is_none());

    let first = related(t, Rel::Subtype, s, BoundSource::Argument(1));
    assert!(!sess.add_constraint(db, &policy, first));
    assert!(sess.inconsistent);
    assert_eq!(sess.failure.map(seen), Some(seen(first)));

    let second = related(t, Rel::Equal, s, BoundSource::Argument(2));
    assert!(!sess.add_constraint(db, &policy, second));
    assert_eq!(sess.failure.map(seen), Some(seen(first)));
}

/// A chain of nested generic calls derives `α <: β` again and again. Once it
/// waits on both variables, asking the policy gives nothing new.
#[test]
fn a_bound_both_variables_know_is_not_reduced_again() {
    let db = TestDb::new();
    let db = db.db();
    for (rel, mirrored) in [
        (Rel::Subtype, false),
        (Rel::SubtypeUnchecked, false),
        (Rel::Compatible, false),
        (Rel::Equal, true),
    ] {
        let (mut sess, _, [a, b]) = session(db);
        let policy = Scripted::default();
        let c = related(a, rel, b, CALL);
        let asked = |sess: &mut _, c| {
            let _: &mut vlie_inference_constraints::InferenceSession<'_> = sess;
            assert!(sess.add_constraint(db, &policy, c));
            policy.take_reduced().len()
        };
        assert_eq!(asked(&mut sess, c), 1, "{rel:?} unknown");
        // Only `α` holds the bound until incorporation tells `β`.
        assert_eq!(asked(&mut sess, c), 1, "{rel:?} known on one side");
        sess.incorporate(db, &policy);
        policy.take_reduced();
        assert_eq!(asked(&mut sess, c), 0, "{rel:?} known on both sides");
        let converse = related(b, rel, a, CALL);
        assert_eq!(
            asked(&mut sess, converse),
            usize::from(!mirrored),
            "{rel:?} the other way round"
        );
    }
}

#[test]
fn a_known_bound_is_reduced_again_for_another_source_or_a_fixed_variable() {
    let db = TestDb::new();
    let db = db.db();
    let policy = Scripted::default();
    let t = class(db, "T");

    let (mut sess, [a, b], [ta, tb]) = session(db);
    let declared = related(ta, Rel::Subtype, tb, BoundSource::DeclaredBound);
    assert!(sess.add_constraint(db, &policy, declared));
    sess.incorporate(db, &policy);
    policy.take_reduced();
    let call = below(ta, tb);
    assert!(sess.add_constraint(db, &policy, call));
    assert_eq!(policy.take_reduced(), [seen(call)]);
    sess.incorporate(db, &policy);

    for id in [b, a] {
        let mut sess = sess.clone();
        sess.fix(db, &policy, id, t);
        policy.take_reduced();
        sess.add_constraint(db, &policy, call);
        assert_eq!(policy.take_reduced(), [seen(call)], "{id:?} fixed");
    }
}

/// `α!` is `α` to a session, but a bound that says `α!` isn't the bound that
/// says `α`, so the memo of one doesn't answer for the other.
#[test]
fn another_occurrence_of_a_known_variable_is_reduced() {
    let db = TestDb::new();
    let db = db.db();
    let policy = Scripted::default();
    let (mut sess, _, [a, b]) = session(db);
    assert!(sess.add_constraint(db, &policy, below(a, b)));
    sess.incorporate(db, &policy);
    policy.take_reduced();
    let platform = Type::new(db, b.kind(db).clone(), Nullability::Unknown);
    let c = below(a, platform);
    assert!(sess.add_constraint(db, &policy, c));
    assert_eq!(policy.take_reduced(), [seen(c)]);
}

#[test]
fn a_constraint_of_compound_types_says_what_their_parts_say() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [a], [ta]) = session(db);
    let t = class(db, "T");
    let policy = Scripted::default();
    assert!(sess.add_constraint(db, &policy, below(array(db, ta), array(db, t))));
    assert_eq!(
        sess.pending_bounds().collect::<Vec<_>>(),
        [(a, Bound::equal(t, CALL))]
    );
    sess.incorporate(db, &policy);
    assert!(!sess.add_constraint(db, &policy, same(array(db, t), t)));
}
