// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JLS 18.4's second method: a variable whose bounds give no instantiation, or
//! one the bound set contradicts, becomes a fresh type variable, and a cycle
//! of variables bounded by each other becomes one for each at once.

use vlie_inference_constraints::{
    Bound, BoundKind, BoundSource, CompletionMode, InferenceSession, KotlinCompletionMode, Rel,
    StepSet,
};
use vlie_salsa::{Db, TestDb};
use vlie_type_model::{InferVarId, Type};

use crate::scripted::{
    CALL, Scripted, array, bounds, class, fixed, function, nullable, seen, session,
};

const DERIVED: BoundSource = BoundSource::Incorporated;

/// `S <: α` and `X <: β <: (α) -> α`, where the policy says for which
/// instantiations of `α` the second chain holds.
fn checked_by_another<'db>(
    db: &'db dyn Db,
) -> (InferenceSession<'db>, [InferVarId; 2], [Type<'db>; 3]) {
    let (mut sess, [a, b], [ta, _]) = session(db);
    let [s, x] = ["S", "X"].map(|n| class(db, n));
    let open = function(db, ta, ta);
    sess.push_bound(a, Bound::lower(s, CALL));
    sess.push_bound(b, Bound::lower(x, CALL));
    sess.push_bound(b, Bound::upper(open, CALL));
    (sess, [a, b], [s, x, open])
}

#[test]
fn a_contradicted_instantiation_is_retried_as_the_fresh_type_variable() {
    let db = TestDb::new();
    let db = db.db();
    let fresh = class(db, "Fresh");
    let of = |t| function(db, t, t);
    for (case, holding, expected, consistent) in [
        ("the first attempt holds", vec!["S", "Fresh"], "S", true),
        ("only the retry holds", vec!["Fresh"], "Fresh", true),
        ("neither holds", vec![], "S", false),
    ] {
        let (mut sess, [a, _], [s, x, open]) = checked_by_another(db);
        let mut subtypes = vec![(x, open)];
        subtypes.extend(holding.iter().map(|n| (x, of(class(db, n)))));
        let policy = Scripted {
            subtypes,
            fresh: vec![(a, fresh)],
            order: vec![a],
            ..Scripted::default()
        };
        sess.solve(db, &policy, CompletionMode::Full);
        assert_eq!(fixed(&sess, a), Some(class(db, expected)), "{case}");
        assert_eq!(sess.inconsistent, !consistent, "{case}");
        // What is reported is the first attempt's contradiction.
        let failure = (!consistent).then_some((x, Rel::SubtypeUnchecked, of(s), DERIVED));
        assert_eq!(sess.failure.map(seen), failure, "{case}");
    }
}

#[test]
fn an_instantiation_is_fixed_once_when_a_retry_could_change_nothing() {
    let db = TestDb::new();
    let db = db.db();
    let fresh = class(db, "Fresh");
    for (case, offered, inconsistent, attempts) in [
        ("no fresh type variable", None, false, 1),
        ("the same type", Some("S"), false, 1),
        ("already inconsistent", Some("Fresh"), true, 1),
        ("another type", Some("Fresh"), false, 2),
    ] {
        let (mut sess, [a, _], [s, x, open]) = checked_by_another(db);
        let policy = Scripted {
            subtypes: vec![(x, open)],
            fresh: offered.iter().map(|n| (a, class(db, n))).collect(),
            order: vec![a],
            ..Scripted::default()
        };
        sess.incorporate(db, &policy);
        sess.inconsistent = inconsistent;
        sess.solve(db, &policy, CompletionMode::Full);
        let of_a = policy.fixations.take();
        let tried: Vec<_> = of_a
            .iter()
            .filter(|(id, _)| *id == a)
            .map(|(_, b)| b.ty)
            .collect();
        assert_eq!(tried, [s, fresh][..attempts], "{case}");
        assert_eq!(fixed(&sess, a), Some(s), "{case}");
    }
}

#[test]
fn bounds_that_give_no_instantiation_give_a_fresh_type_variable() {
    let db = TestDb::new();
    let db = db.db();
    let fresh = class(db, "Fresh");
    for mode in [
        CompletionMode::Full,
        CompletionMode::Applicability,
        CompletionMode::Kotlin(KotlinCompletionMode::PclaPostponedCall),
    ] {
        for (holds, offered) in [(true, true), (false, true), (true, false)] {
            let case = (mode, holds, offered);
            let (mut sess, [a, _], [_, x, open]) = checked_by_another(db);
            let mut subtypes = vec![(x, open)];
            if holds {
                subtypes.push((x, function(db, fresh, fresh)));
            }
            let policy = Scripted {
                subtypes,
                fresh: if offered { vec![(a, fresh)] } else { vec![] },
                order: vec![a],
                unresolvable: vec![a],
                ..Scripted::default()
            };
            sess.solve(db, &policy, mode);
            let retried = holds && offered;
            let expected = if retried {
                Some(fresh)
            } else if mode == CompletionMode::Full {
                Some(Type::new_error(db))
            } else {
                None
            };
            assert_eq!(fixed(&sess, a), expected, "{case:?}");
            assert_eq!(sess.inconsistent, !retried, "{case:?}");
            // No constraint failed: the bounds have no solution together.
            assert!(sess.failure.is_none(), "{case:?}");
        }
    }
}

#[test]
fn a_retry_that_does_not_settle_is_no_solution() {
    let db = TestDb::new();
    let db = db.db();
    let fresh = class(db, "Fresh");
    let (mut sess, [a, _], [_, x, open]) = checked_by_another(db);
    let policy = Scripted {
        subtypes: vec![(x, open)],
        endless: vec![(x, function(db, fresh, fresh))],
        fresh: vec![(a, fresh)],
        order: vec![a],
        unresolvable: vec![a],
        ..Scripted::default()
    };
    sess.solve(db, &policy, CompletionMode::Full);
    assert_eq!(fixed(&sess, a), Some(Type::new_error(db)));
    assert!(sess.inconsistent && !sess.unsettled);
}

/// `α <: (α) -> β` and `β <: β[]`, a cycle nothing but its own bounds decides,
/// and the instantiations the policy has for it.
struct Cycle<'db> {
    sess: InferenceSession<'db>,
    ids: [InferVarId; 3],
    types: [Type<'db>; 3],
    fresh: [Type<'db>; 2],
    policy: Scripted<'db>,
}

fn cycle<'db>(db: &'db dyn Db) -> Cycle<'db> {
    let (mut sess, ids, types) = session::<3>(db);
    let [a, b, _] = ids;
    let [ta, tb, _] = types;
    let fresh = ["FreshA", "FreshB"].map(|n| class(db, n));
    sess.push_bound(
        a,
        Bound::upper(function(db, ta, tb), BoundSource::DeclaredBound),
    );
    sess.push_bound(b, Bound::upper(array(db, tb), BoundSource::DeclaredBound));
    let policy = Scripted {
        cycles: vec![(a, vec![(a, fresh[0]), (b, fresh[1])])],
        order: vec![a],
        ..Scripted::default()
    };
    Cycle {
        sess,
        ids,
        types,
        fresh,
        policy,
    }
}

#[test]
fn a_cycle_is_fixed_at_once_when_no_narrower_step_solves_it() {
    let db = TestDb::new();
    let db = db.db();
    let Cycle {
        mut sess,
        ids: [a, b, _],
        fresh,
        policy,
        ..
    } = cycle(db);
    let own = [bounds_after(&mut sess, db, &policy, a), bounds(&sess, b)];
    sess.solve(db, &policy, CompletionMode::Full);
    assert_eq!([fixed(&sess, a), fixed(&sess, b)], fresh.map(Some));
    assert!(!sess.inconsistent);
    // The bounds the fresh variables are made from are not rewritten, as a
    // fresh variable isn't its own argument.
    assert_eq!([bounds(&sess, a), bounds(&sess, b)], own);
    let steps: Vec<_> = policy.resolved.take();
    assert_eq!(steps[..2], [(a, StepSet::Eq), (a, StepSet::EqLower)]);
    assert!(steps[2..].iter().all(|(id, _)| *id != a && *id != b));
}

fn bounds_after<'db>(
    sess: &mut InferenceSession<'db>,
    db: &'db dyn Db,
    policy: &Scripted<'db>,
    id: InferVarId,
) -> Vec<Bound<'db>> {
    sess.incorporate(db, policy);
    bounds(sess, id)
}

/// Java's applicability inference leaves a variable with upper bounds alone to
/// the enclosing call (JLS 18.5.1), and so the cycle.
#[test]
fn a_cycle_is_left_open_where_upper_bounds_are() {
    let db = TestDb::new();
    let db = db.db();
    let Cycle {
        mut sess,
        ids: [a, b, _],
        fresh,
        policy,
        ..
    } = cycle(db);
    sess.solve(db, &policy, CompletionMode::Applicability);
    assert_eq!([fixed(&sess, a), fixed(&sess, b)], [None, None]);
    sess.solve(db, &policy, CompletionMode::Full);
    assert_eq!([fixed(&sess, a), fixed(&sess, b)], fresh.map(Some));
}

#[test]
fn a_member_of_a_cycle_keeps_to_its_bounds_outside_it() {
    let db = TestDb::new();
    let db = db.db();
    let source = BoundSource::Argument(2);
    let known = class(db, "Known");
    for (kind, holds) in [
        (BoundKind::Upper, true),
        (BoundKind::Upper, false),
        (BoundKind::Lower, true),
        (BoundKind::Lower, false),
        (BoundKind::Equal, false),
    ] {
        let Cycle {
            mut sess,
            ids: [a, b, d],
            types: [_, tb, td],
            fresh: [fresh_a, fresh_b],
            mut policy,
        } = cycle(db);
        // `δ` is fixed before the bound comes, so the bound names `δ` and the
        // check reads `Known` in it.
        sess.fix(db, &policy, d, known);
        let limit = function(db, td, td);
        sess.push_bound(
            b,
            Bound {
                kind,
                ty: limit,
                source,
            },
        );
        // What the two bounds of `β` say of each other holds.
        let known_limit = function(db, known, known);
        policy.unchecked = [tb, limit, known_limit]
            .map(|of_b| (limit, array(db, of_b)))
            .to_vec();
        let (lhs, rel, rhs) = match kind {
            BoundKind::Upper => (fresh_b, Rel::Subtype, known_limit),
            BoundKind::Lower => (known_limit, Rel::Subtype, fresh_b),
            BoundKind::Equal => (fresh_b, Rel::Equal, known_limit),
        };
        if holds {
            policy.subtypes.push((lhs, rhs));
        }
        sess.solve(db, &policy, CompletionMode::Full);
        assert!(
            policy.take_reduced().contains(&(lhs, rel, rhs, source)),
            "{kind:?}, holds {holds}"
        );
        // An attempt that failed leaves nothing behind: `α` has no proper
        // bound of its own, and nothing is contradicted.
        let expected = if holds {
            [fresh_a, fresh_b]
        } else {
            [Type::new_error(db), limit]
        };
        assert_eq!(
            [fixed(&sess, a), fixed(&sess, b)],
            expected.map(Some),
            "{kind:?}"
        );
        assert!(!sess.inconsistent, "{kind:?}: {:?}", sess.failure);
    }
}

#[test]
fn a_fixed_cycle_is_replaced_in_the_bounds_of_other_variables() {
    let db = TestDb::new();
    let db = db.db();
    for (informed, compound_source, variable_source) in [
        (true, BoundSource::IncorporatedFromDeclaredBound, DERIVED),
        (
            false,
            BoundSource::DeclaredBound,
            BoundSource::DeclaredBound,
        ),
    ] {
        let Cycle {
            mut sess,
            ids: [a, b, d],
            types: [_, tb, _],
            fresh: [fresh_a, fresh_b],
            policy,
        } = cycle(db);
        sess.nullable_occurrences = true;
        if informed {
            sess.push_bound(b, Bound::upper(array(db, array(db, tb)), CALL));
        }
        let declared = BoundSource::DeclaredBound;
        sess.push_bound(d, Bound::upper(function(db, tb, tb), declared));
        sess.push_bound(d, Bound::upper(nullable(db, tb), declared));
        sess.solve(db, &policy, CompletionMode::Full);
        assert_eq!(
            [fixed(&sess, a), fixed(&sess, b)],
            [Some(fresh_a), Some(fresh_b)]
        );
        let mut held = bounds(&sess, d);
        held.sort_by_key(|b| b.ty == nullable(db, fresh_b));
        assert_eq!(
            held,
            [
                Bound::upper(function(db, fresh_b, fresh_b), compound_source),
                Bound::upper(nullable(db, fresh_b), variable_source),
            ],
            "informed {informed}"
        );
    }
}

#[test]
fn a_cycle_another_variable_contradicts_is_not_fixed() {
    let db = TestDb::new();
    let db = db.db();
    let x = class(db, "X");
    for unsettled in [false, true] {
        let Cycle {
            mut sess,
            ids: [a, b, d],
            types: [_, tb, _],
            fresh: [_, fresh_b],
            mut policy,
        } = cycle(db);
        policy.subtypes.push((x, array(db, tb)));
        let error = array(db, Type::new_error(db));
        policy.subtypes.push((x, error));
        if unsettled {
            policy.endless.push((x, array(db, fresh_b)));
        }
        sess.push_bound(d, Bound::lower(x, CALL));
        sess.push_bound(d, Bound::upper(array(db, tb), CALL));
        sess.solve(db, &policy, CompletionMode::Full);
        let asked = policy.take_reduced();
        assert!(asked.contains(&(x, Rel::SubtypeUnchecked, array(db, fresh_b), DERIVED)));
        let pinned = Some(Type::new_error(db));
        assert_eq!([fixed(&sess, a), fixed(&sess, b)], [pinned; 2]);
        assert!(!sess.inconsistent && !sess.unsettled, "{unsettled}");
    }
}

#[test]
fn a_cycle_pinned_to_error_informs_no_other_variable() {
    let db = TestDb::new();
    let db = db.db();
    let Cycle {
        mut sess,
        ids: [a, b, d],
        types: [_, tb, _],
        mut policy,
        ..
    } = cycle(db);
    let error = Type::new_error(db);
    policy.cycles = vec![(a, vec![(a, error), (b, error)])];
    let declared = BoundSource::DeclaredBound;
    sess.push_bound(b, Bound::upper(array(db, array(db, tb)), CALL));
    sess.push_bound(d, Bound::upper(function(db, tb, tb), declared));
    sess.solve(db, &policy, CompletionMode::Full);
    assert_eq!(
        bounds(&sess, d),
        [Bound::upper(function(db, error, error), declared)]
    );
}

#[test]
fn an_inconsistent_system_is_not_searched_for_a_cycle() {
    let db = TestDb::new();
    let db = db.db();
    let Cycle {
        mut sess,
        ids: [a, ..],
        policy,
        ..
    } = cycle(db);
    sess.inconsistent = true;
    sess.solve(db, &policy, CompletionMode::Full);
    assert_eq!(fixed(&sess, a), Some(Type::new_error(db)));
}
