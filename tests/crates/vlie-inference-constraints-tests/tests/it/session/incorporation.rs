// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What two bounds of one variable imply (JLS 18.3.1, K2's
//! `directWithVariable`), and whom the result is attributed to.

use rustc_hash::FxHashSet;
use vlie_inference_constraints::{Bound, BoundKind, BoundSource, InferenceSession, Rel};
use vlie_salsa::TestDb;
use vlie_type_model::{InferVarId, Type};

use crate::scripted::{
    CALL, Scripted, array, below, bounds, class, nullable, related, same, seen, session,
};

const DECLARED: BoundSource = BoundSource::DeclaredBound;
const FROM_DECLARED: BoundSource = BoundSource::IncorporatedFromDeclaredBound;
const DERIVED: BoundSource = BoundSource::Incorporated;

/// Incorporates each bound before the next one comes.
fn incorporate_each<'db>(
    sess: &mut InferenceSession<'db>,
    db: &'db dyn vlie_salsa::Db,
    policy: &Scripted<'db>,
    new: &[(InferVarId, Bound<'db>)],
) {
    for &(id, bound) in new {
        sess.push_bound(id, bound);
        sess.incorporate(db, policy);
    }
}

#[test]
fn two_bounds_of_a_variable_relate_their_types() {
    use BoundKind::{Equal, Lower, Upper};
    const SUBTYPE: Rel = Rel::SubtypeUnchecked;
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    // The bound of `S` is known when the one of `T` comes.
    for (of_s, of_t, implied) in [
        (Equal, Equal, Some((t, Rel::Equal, s))),
        (Equal, Upper, Some((s, SUBTYPE, t))),
        (Upper, Equal, Some((t, SUBTYPE, s))),
        (Equal, Lower, Some((t, SUBTYPE, s))),
        (Lower, Equal, Some((s, SUBTYPE, t))),
        (Lower, Upper, Some((s, SUBTYPE, t))),
        (Upper, Lower, Some((t, SUBTYPE, s))),
        (Lower, Lower, None),
        (Upper, Upper, None),
    ] {
        let (mut sess, [a], _) = session(db);
        let policy = Scripted::default();
        let bound = |kind, ty| Bound {
            kind,
            ty,
            source: CALL,
        };
        incorporate_each(
            &mut sess,
            db,
            &policy,
            &[(a, bound(of_s, s)), (a, bound(of_t, t))],
        );
        let case = (of_s, of_t);
        let expected: Vec<_> = implied
            .map(|(lhs, rel, rhs)| (lhs, rel, rhs, DERIVED))
            .into_iter()
            .collect();
        assert_eq!(policy.take_reduced(), expected, "{case:?}");
        // `S` and `T` are unrelated, so whatever is implied fails.
        assert_eq!(sess.inconsistent, implied.is_some(), "{case:?}");
        assert_eq!(bounds(&sess, a).len(), 2, "{case:?}");
    }
}

#[test]
fn a_bound_met_by_what_is_known_changes_nothing_else() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let (mut sess, [a], _) = session(db);
    let policy = Scripted {
        subtypes: vec![(s, t)],
        ..Scripted::default()
    };
    let (lower, upper) = (Bound::lower(s, CALL), Bound::upper(t, CALL));
    incorporate_each(&mut sess, db, &policy, &[(a, lower), (a, upper)]);
    assert!(!sess.inconsistent && sess.failure.is_none());
    assert_eq!(bounds(&sess, a), [lower, upper]);
}

/// REQ-5849: a conflict through a declared bound that is a class is that
/// bound's, and one through a declared bound that is another variable is the
/// call's.
#[test]
fn an_implied_constraint_carries_what_its_bounds_come_from() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let (_, _, [_, other]) = session::<2>(db);
    let question = nullable(db, other);
    for (upper, upper_source, lower_source, expected) in [
        (t, DECLARED, DECLARED, DECLARED),
        (t, DECLARED, CALL, FROM_DECLARED),
        (t, CALL, DECLARED, FROM_DECLARED),
        (t, DECLARED, FROM_DECLARED, FROM_DECLARED),
        (t, FROM_DECLARED, CALL, FROM_DECLARED),
        (t, FROM_DECLARED, DERIVED, FROM_DECLARED),
        (t, CALL, CALL, DERIVED),
        (t, BoundSource::Explicit, BoundSource::ExpectedType, DERIVED),
        (other, DECLARED, DECLARED, DECLARED),
        (other, DECLARED, CALL, DERIVED),
        (question, DECLARED, CALL, DERIVED),
        (other, FROM_DECLARED, CALL, FROM_DECLARED),
        // The class below is the declared bound here, whatever is above.
        (other, CALL, DECLARED, FROM_DECLARED),
    ] {
        let (mut sess, [a, _], _) = session(db);
        sess.nullable_occurrences = true;
        let policy = Scripted {
            subtypes: vec![(s, t), (s, question)],
            ..Scripted::default()
        };
        sess.push_bound(a, Bound::upper(upper, upper_source));
        sess.incorporate(db, &policy);
        policy.take_reduced();
        sess.push_bound(a, Bound::lower(s, lower_source));
        sess.incorporate(db, &policy);
        assert_eq!(
            policy.take_reduced(),
            [(s, Rel::SubtypeUnchecked, upper, expected)],
            "{:?} {upper_source:?} above {lower_source:?}",
            upper.kind(db)
        );
    }
}

#[test]
fn only_a_contradicted_declared_bound_is_violated() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    for (upper_source, derived, violated) in [
        (DECLARED, FROM_DECLARED, true),
        (FROM_DECLARED, FROM_DECLARED, true),
        (BoundSource::Argument(1), DERIVED, false),
    ] {
        let (mut sess, [_, a], _) = session(db);
        let policy = Scripted::default();
        incorporate_each(
            &mut sess,
            db,
            &policy,
            &[
                (a, Bound::upper(t, upper_source)),
                (a, Bound::lower(s, CALL)),
            ],
        );
        assert!(sess.inconsistent, "{upper_source:?}");
        assert_eq!(
            sess.failure.map(seen),
            Some((s, Rel::SubtypeUnchecked, t, derived)),
            "{upper_source:?}"
        );
        let expected = if violated { vec![a] } else { vec![] };
        assert_eq!(sess.declared_bound_violations, expected, "{upper_source:?}");
        assert!(!sess.capture_failed, "{upper_source:?}");
    }
}

#[test]
fn a_contradiction_stops_the_bounds_still_to_be_crossed() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t, u] = ["S", "T", "U"].map(|n| class(db, n));
    let (mut sess, [a, b], _) = session(db);
    let policy = Scripted::default();
    incorporate_each(
        &mut sess,
        db,
        &policy,
        &[(a, Bound::upper(t, CALL)), (a, Bound::upper(u, CALL))],
    );
    let waiting = (b, Bound::lower(s, CALL));
    sess.push_bound(waiting.0, waiting.1);
    sess.push_bound(a, Bound::lower(s, CALL));
    sess.incorporate(db, &policy);
    assert_eq!(
        policy.take_reduced(),
        [(s, Rel::SubtypeUnchecked, t, DERIVED)],
        "`S <: U` isn't asked once `S <: T` failed"
    );
    // The bounds of the other variable stay where they are.
    assert_eq!(sess.pending_bounds().collect::<Vec<_>>(), [waiting]);
    sess.incorporate(db, &policy);
    assert!(policy.take_reduced().is_empty());
    assert!(bounds(&sess, b).is_empty());
}

#[test]
fn a_bound_between_two_variables_is_held_by_both() {
    use BoundKind::{Equal, Lower, Upper};
    let db = TestDb::new();
    let db = db.db();
    for (kind, mirrored) in [(Lower, Upper), (Upper, Lower), (Equal, Equal)] {
        for source in [DECLARED, BoundSource::Argument(2)] {
            let (mut sess, [a, b], [ta, tb]) = session(db);
            let bound = Bound {
                kind,
                ty: tb,
                source,
            };
            incorporate_each(&mut sess, db, &Scripted::default(), &[(a, bound)]);
            assert_eq!(bounds(&sess, a), [bound], "{kind:?}");
            let other = Bound {
                kind: mirrored,
                ty: ta,
                source,
            };
            assert_eq!(bounds(&sess, b), [other], "{kind:?}");
        }
    }
}

#[test]
fn a_variable_inside_another_type_holds_no_bound_of_it() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [a, b], [_, tb]) = session(db);
    let bound = Bound::upper(array(db, tb), CALL);
    incorporate_each(&mut sess, db, &Scripted::default(), &[(a, bound)]);
    assert_eq!(bounds(&sess, a), [bound]);
    assert!(bounds(&sess, b).is_empty());
}

#[test]
fn a_fixed_variable_takes_no_bound_from_another_one() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [a, b], [_, tb]) = session(db);
    let policy = Scripted::default();
    sess.fix(db, &policy, b, class(db, "T"));
    let bound = Bound::upper(tb, CALL);
    incorporate_each(&mut sess, db, &policy, &[(a, bound)]);
    assert_eq!(bounds(&sess, a), [bound]);
    assert!(bounds(&sess, b).is_empty());
}

/// `S <: α <: β <: T` relates `S` to `T` through both variables.
#[test]
fn bounds_reach_through_a_chain_of_variables() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    for (holds, subtypes) in [(true, vec![(s, t)]), (false, vec![])] {
        let (mut sess, [a, b], [ta, tb]) = session(db);
        let policy = Scripted {
            subtypes,
            ..Scripted::default()
        };
        for c in [below(s, ta), below(ta, tb), below(tb, t)] {
            assert!(sess.add_constraint(db, &policy, c));
        }
        sess.incorporate(db, &policy);
        assert_eq!(sess.inconsistent, !holds);
        if holds {
            let of = |id, kind| -> FxHashSet<Type<'_>> {
                let held = bounds(&sess, id);
                held.iter()
                    .filter(|b| b.kind == kind)
                    .map(|b| b.ty)
                    .collect()
            };
            let set = |types: &[_]| types.iter().copied().collect::<FxHashSet<_>>();
            assert_eq!(of(a, BoundKind::Lower), set(&[s]));
            assert_eq!(of(a, BoundKind::Upper), set(&[tb, t]));
            assert_eq!(of(b, BoundKind::Lower), set(&[ta, s]));
            assert_eq!(of(b, BoundKind::Upper), set(&[t]));
        }
    }
}

fn permutations<T: Copy>(items: &[T]) -> Vec<Vec<T>> {
    if items.is_empty() {
        return vec![Vec::new()];
    }
    (0..items.len())
        .flat_map(|i| {
            let mut rest = items.to_vec();
            let first = rest.remove(i);
            permutations(&rest).into_iter().map(move |mut tail| {
                tail.insert(0, first);
                tail
            })
        })
        .collect()
}

/// The closure is a property of the bound set (JLS 18.3), not of the order
/// the call's arguments were read in.
#[test]
fn bounds_imply_the_same_closure_in_any_order() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t, u] = ["S", "T", "U"].map(|n| class(db, n));
    let (_, _, [a, b, c]) = session::<3>(db);
    let initial = [
        below(s, a),
        below(a, b),
        same(b, array(db, c)),
        same(c, t),
        below(b, u),
    ];
    let array_t = array(db, t);
    let mut closures = Vec::new();
    for order in permutations(&initial) {
        let (mut sess, ids, _) = session::<3>(db);
        let policy = Scripted {
            subtypes: vec![
                (s, array_t),
                (array_t, u),
                (s, u),
                (array(db, c), u),
                (s, array(db, c)),
            ],
            ..Scripted::default()
        };
        for constraint in order {
            assert!(sess.add_constraint(db, &policy, constraint));
            sess.incorporate(db, &policy);
        }
        assert!(!sess.inconsistent, "{:?}", sess.failure);
        let closure: FxHashSet<_> = ids
            .into_iter()
            .flat_map(|id| {
                bounds(&sess, id)
                    .into_iter()
                    .map(move |b| (id, b.kind, b.ty))
            })
            .collect();
        closures.push(closure);
    }
    assert_eq!(closures.len(), 120);
    assert!(closures.iter().all(|other| *other == closures[0]));
    let a_id = InferVarId::new(0);
    assert!(closures[0].contains(&(a_id, BoundKind::Upper, array_t)));
}

#[test]
fn a_bound_that_is_the_variable_itself_is_dropped() {
    let db = TestDb::new();
    let db = db.db();
    for kind in [BoundKind::Lower, BoundKind::Upper, BoundKind::Equal] {
        for nullable_occurrences in [false, true] {
            let (mut sess, [a], [ta]) = session(db);
            sess.nullable_occurrences = nullable_occurrences;
            let question = Bound {
                kind,
                ty: nullable(db, ta),
                source: CALL,
            };
            let own = Bound { ty: ta, ..question };
            incorporate_each(
                &mut sess,
                db,
                &Scripted::default(),
                &[(a, own), (a, question)],
            );
            // `α <: α?` says nothing in Java, and is a bound of its own where
            // `α?` is another type.
            let expected = if nullable_occurrences {
                vec![question]
            } else {
                vec![]
            };
            assert_eq!(bounds(&sess, a), expected, "{kind:?}");
        }
    }
}

/// The poison type must not cascade: no bound is recorded for it, so nothing
/// is checked against it.
#[test]
fn an_error_bound_is_dropped_and_one_that_holds_an_error_is_kept() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let error = Type::new_error(db);
    for kind in [BoundKind::Lower, BoundKind::Upper, BoundKind::Equal] {
        let (mut sess, [a], _) = session(db);
        let policy = Scripted::default();
        let bare = Bound {
            kind,
            ty: error,
            source: CALL,
        };
        incorporate_each(
            &mut sess,
            db,
            &policy,
            &[(a, Bound::equal(t, CALL)), (a, bare)],
        );
        assert_eq!(bounds(&sess, a), [Bound::equal(t, CALL)], "{kind:?}");
        assert!(policy.take_reduced().is_empty(), "{kind:?}");

        let (mut sess, [a], _) = session(db);
        let holding = Bound {
            ty: array(db, error),
            ..bare
        };
        incorporate_each(&mut sess, db, &policy, &[(a, holding)]);
        assert_eq!(bounds(&sess, a), [holding], "{kind:?}");
    }
}

#[test]
fn a_bound_of_a_variable_the_session_does_not_hold_is_dropped() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [a], _) = session(db);
    let bound = Bound::lower(class(db, "T"), CALL);
    sess.push_bound(a, bound);
    sess.push_bound(InferVarId::new(9), bound);
    sess.incorporate(db, &Scripted::default());
    assert!(!sess.has_pending_work());
    assert_eq!(sess.var_count(), 1);
    assert_eq!(bounds(&sess, a), [bound]);
}

#[test]
fn a_session_without_an_answer_incorporates_nothing() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    for (inconsistent, unsettled) in [(true, false), (false, true)] {
        let (mut sess, [a], _) = session(db);
        sess.inconsistent = inconsistent;
        sess.unsettled = unsettled;
        sess.push_bound(a, Bound::lower(t, CALL));
        sess.incorporate(db, &Scripted::default());
        assert!(bounds(&sess, a).is_empty());
        assert_eq!(sess.pending_bounds().count(), 1);
    }
}

/// javac's `CheckUpperBounds`: two upper bounds with no greatest lower bound
/// leave the variable no instantiation.
#[test]
fn upper_bounds_without_a_greatest_lower_bound_contradict() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t, u] = ["S", "T", "U"].map(|n| class(db, n));
    for (source, violated) in [
        (DECLARED, true),
        (FROM_DECLARED, true),
        (BoundSource::Argument(1), false),
    ] {
        let (mut sess, [a], [ta]) = session(db);
        let policy = Scripted {
            incompatible: vec![(s, t)],
            ..Scripted::default()
        };
        incorporate_each(
            &mut sess,
            db,
            &policy,
            &[(a, Bound::upper(u, CALL)), (a, Bound::upper(s, CALL))],
        );
        assert!(!sess.inconsistent);
        incorporate_each(&mut sess, db, &policy, &[(a, Bound::upper(t, source))]);
        assert!(sess.inconsistent);
        assert_eq!(sess.failure.map(seen), Some((ta, Rel::Subtype, t, source)));
        let expected = if violated { vec![a] } else { vec![] };
        assert_eq!(sess.declared_bound_violations, expected, "{source:?}");
    }
}

#[test]
fn only_proper_upper_bounds_need_a_greatest_lower_bound() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let (_, _, [_, tb]) = session::<2>(db);
    let open = array(db, tb);
    for (first, second) in [
        (Bound::lower(s, CALL), Bound::upper(t, CALL)),
        (Bound::equal(s, CALL), Bound::upper(t, CALL)),
        (Bound::upper(s, CALL), Bound::lower(t, CALL)),
        (Bound::upper(open, CALL), Bound::upper(t, CALL)),
        (Bound::upper(t, CALL), Bound::upper(open, CALL)),
    ] {
        let (mut sess, [a, _], _) = session::<2>(db);
        let policy = Scripted {
            incompatible: vec![(s, t), (open, t)],
            subtypes: vec![(s, t), (t, s)],
            ..Scripted::default()
        };
        incorporate_each(&mut sess, db, &policy, &[(a, first), (a, second)]);
        assert!(!sess.inconsistent, "{first:?} then {second:?}");
    }
}

/// JLS 18.3.1: `α <: List<β>` and `α <: Collection<T>` imply `β = T`, here
/// for two bounds the policy relates.
#[test]
fn two_upper_bounds_imply_the_equalities_the_policy_reads_in_them() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t, x, y] = ["S", "T", "X", "Y"].map(|n| class(db, n));
    for (source, expected) in [(DECLARED, FROM_DECLARED), (CALL, DERIVED)] {
        let (mut sess, [a, b], [_, tb]) = session(db);
        let policy = Scripted {
            implied: vec![(s, t, vec![(tb, x)])],
            ..Scripted::default()
        };
        incorporate_each(
            &mut sess,
            db,
            &policy,
            &[(a, Bound::upper(s, source)), (a, Bound::upper(t, CALL))],
        );
        assert_eq!(policy.take_reduced(), [(tb, Rel::Equal, x, expected)]);
        assert_eq!(bounds(&sess, b), [Bound::equal(x, expected)]);
        assert!(!sess.inconsistent);

        let (mut sess, [a, _], [_, tb]) = session(db);
        let policy = Scripted {
            implied: vec![(s, t, vec![(x, y), (tb, x)])],
            ..Scripted::default()
        };
        incorporate_each(
            &mut sess,
            db,
            &policy,
            &[(a, Bound::upper(s, source)), (a, Bound::upper(t, CALL))],
        );
        // `X = Y` fails, so `β = X` after it isn't asked.
        let failed = (x, Rel::Equal, y, expected);
        assert_eq!(policy.take_reduced(), [failed]);
        assert_eq!(sess.failure.map(seen), Some(failed));
        let violated = if source == DECLARED { vec![a] } else { vec![] };
        assert_eq!(sess.declared_bound_violations, violated);
    }
}

#[test]
fn an_unchecked_conversion_found_by_incorporation_is_the_current_invocations() {
    let db = TestDb::new();
    let db = db.db();
    let [raw, list] = ["Raw", "List"].map(|n| class(db, n));
    let (mut sess, _, [ta]) = session(db);
    let policy = Scripted {
        unchecked: vec![(raw, list)],
        ..Scripted::default()
    };
    sess.current_owner = 1;
    for c in [below(raw, ta), related(ta, Rel::Subtype, list, DECLARED)] {
        assert!(sess.add_constraint(db, &policy, c));
    }
    assert!(!sess.is_unchecked(1));
    sess.current_owner = 2;
    sess.incorporate(db, &policy);
    assert!(!sess.inconsistent);
    assert!(sess.is_unchecked(2));
    assert!(!sess.is_unchecked(1));
}
