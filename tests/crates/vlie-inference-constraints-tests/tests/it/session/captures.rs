// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The variables of a capture bound (JLS 18.3.2): what a proper bound on one
//! implies, and how a wildcard that rules it out is reported.

use vlie_inference_constraints::{Bound, BoundKind, BoundSource, CaptureOf, InferenceSession, Rel};
use vlie_salsa::{Db, DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_model::{InferVarId, Nullability, Type, TypeArg, TypeKind};

use crate::scripted::{CALL, Scripted, array, bounds, class, seen, session};

/// Makes `id` the variable of the argument `wildcard` of `p.Box`.
fn capture<'db>(
    sess: &mut InferenceSession<'db>,
    db: &'db dyn Db,
    id: InferVarId,
    wildcard: TypeArg<'db>,
    declared: Option<Type<'db>>,
) {
    let owner = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &["Box"]));
    sess.mark_captured(
        id,
        CaptureOf {
            owner,
            index: 0,
            wildcard,
            declared,
            group: None,
        },
    );
}

#[test]
fn a_bound_a_wildcard_rules_out_fails_the_capture() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t, u] = ["S", "T", "U"].map(|n| class(db, n));
    let source = BoundSource::Argument(3);
    for (wildcard, kind) in [
        (TypeArg::Covariant(u), BoundKind::Equal),
        (TypeArg::Covariant(u), BoundKind::Lower),
        (TypeArg::Star, BoundKind::Lower),
        (TypeArg::Contravariant(u), BoundKind::Equal),
    ] {
        let (mut sess, [a], [ta]) = session(db);
        let policy = Scripted {
            subtypes: vec![(u, s)],
            ..Scripted::default()
        };
        capture(&mut sess, db, a, wildcard.clone(), None);
        sess.push_bound(a, Bound::upper(s, CALL));
        sess.incorporate(db, &policy);
        assert!(!sess.inconsistent, "{wildcard:?}");
        policy.take_reduced();
        sess.push_bound(
            a,
            Bound {
                kind,
                ty: t,
                source,
            },
        );
        sess.incorporate(db, &policy);
        let case = (&wildcard, kind);
        assert!(sess.inconsistent && sess.capture_failed, "{case:?}");
        assert_eq!(
            sess.failure.map(seen),
            Some((ta, Rel::Equal, t, source)),
            "{case:?}"
        );
        // The bound isn't crossed with `α <: S` any more.
        assert!(policy.take_reduced().is_empty(), "{case:?}");
    }
}

#[test]
fn a_bound_a_wildcard_allows_constrains_what_it_captures() {
    let db = TestDb::new();
    let db = db.db();
    let [t, u, declared] = ["T", "U", "Declared"].map(|n| class(db, n));
    let object = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("java.lang", &["Object"]),
    );
    let object = Type::new(
        db,
        TypeKind::Applied {
            base: object,
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let source = BoundSource::Argument(3);
    for (wildcard, bound_of, kind, expected) in [
        // `? extends U` of an unbounded parameter lies below whatever `U` does.
        (
            TypeArg::Covariant(u),
            Some(object),
            BoundKind::Upper,
            (u, t),
        ),
        // `? super U` lies above whatever `U` does.
        (TypeArg::Contravariant(u), None, BoundKind::Lower, (t, u)),
        (
            TypeArg::Star,
            Some(declared),
            BoundKind::Upper,
            (declared, t),
        ),
    ] {
        for holds in [true, false] {
            let (mut sess, [a], _) = session(db);
            let policy = Scripted {
                subtypes: if holds { vec![expected] } else { vec![] },
                ..Scripted::default()
            };
            capture(&mut sess, db, a, wildcard.clone(), bound_of);
            let bound = Bound {
                kind,
                ty: t,
                source,
            };
            sess.push_bound(a, bound);
            sess.incorporate(db, &policy);
            let constraint = (expected.0, Rel::SubtypeUnchecked, expected.1, source);
            assert_eq!(policy.take_reduced(), [constraint], "{wildcard:?}");
            assert_eq!(sess.inconsistent, !holds, "{wildcard:?}");
            // The constraint is about the capture's own bounds, so the
            // capture is what fails with it.
            assert_eq!(sess.capture_failed, !holds, "{wildcard:?}");
            let failure = (!holds).then_some(constraint);
            assert_eq!(sess.failure.map(seen), failure, "{wildcard:?}");
            assert_eq!(bounds(&sess, a), [bound], "{wildcard:?}");
        }
    }
}

#[test]
fn a_bound_a_wildcard_says_nothing_of_is_an_ordinary_one() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let (mut sess, [a], _) = session(db);
    let policy = Scripted::default();
    // JLS 18.1.3: a type argument that is no wildcard makes no capture bound.
    capture(&mut sess, db, a, TypeArg::Invariant(s), None);
    sess.push_bound(a, Bound::lower(s, CALL));
    sess.incorporate(db, &policy);
    sess.push_bound(a, Bound::upper(t, CALL));
    sess.incorporate(db, &policy);
    assert_eq!(
        policy.take_reduced(),
        [(s, Rel::SubtypeUnchecked, t, BoundSource::Incorporated)]
    );
    assert!(!sess.capture_failed);
}

#[test]
fn a_bound_that_is_not_proper_waits_for_its_variable() {
    let db = TestDb::new();
    let db = db.db();
    let [t, u] = ["T", "U"].map(|n| class(db, n));
    let (mut sess, [a, b], [_, tb]) = session(db);
    let policy = Scripted::default();
    capture(&mut sess, db, a, TypeArg::Covariant(u), None);
    sess.push_bound(a, Bound::equal(array(db, tb), CALL));
    sess.incorporate(db, &policy);
    assert!(!sess.inconsistent && !sess.capture_failed);
    sess.push_bound(b, Bound::equal(t, CALL));
    sess.incorporate(db, &policy);
    assert!(sess.inconsistent && sess.capture_failed);
}

/// JLS 18.3.2 relates a capture variable to types, and javac's captured
/// variable takes no bound from another variable, so only `β` holds `β <: α`.
#[test]
fn a_capture_variable_takes_no_bound_from_another_variable() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [a, b], [ta, tb]) = session(db);
    let policy = Scripted::default();
    capture(&mut sess, db, a, TypeArg::Star, None);
    let bound = Bound::upper(ta, CALL);
    sess.push_bound(b, bound);
    sess.incorporate(db, &policy);
    assert_eq!(bounds(&sess, b), [bound]);
    assert!(bounds(&sess, a).is_empty());

    // The other way round `β` holds it, as it is no capture variable.
    sess.push_bound(a, Bound::upper(tb, CALL));
    sess.incorporate(db, &policy);
    assert!(bounds(&sess, b).contains(&Bound::lower(ta, CALL)));
}

#[test]
fn a_capture_owned_glb_rejection_is_a_capture_failure_in_either_order() {
    let db = TestDb::new();
    let db = db.db();
    let [dog, cat] = ["Dog", "Cat"].map(|name| class(db, name));
    for reverse in [false, true] {
        let (mut sess, [id], _) = session(db);
        capture(&mut sess, db, id, TypeArg::Star, Some(dog));
        let policy = Scripted {
            subtypes: vec![(dog, cat)],
            incompatible: vec![(dog, cat)],
            ..Scripted::default()
        };
        let mut bounds = [
            Bound::upper(dog, BoundSource::DeclaredBound),
            Bound::upper(cat, BoundSource::ExpectedType),
        ];
        if reverse {
            bounds.reverse();
        }
        for bound in bounds {
            sess.push_bound(id, bound);
        }
        sess.incorporate(db, &policy);
        assert!(sess.inconsistent && sess.capture_failed);
    }
}

#[test]
fn a_wildcard_fixed_to_object_uses_its_declared_capture_bound() {
    let db = TestDb::new();
    let db = db.db();
    let object = Type::new(
        db,
        TypeKind::Applied {
            base: TypeId::new(
                db,
                DeclOrigin::Error,
                FqName::from_segments("java.lang", &["Object"]),
            ),
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let [dog, cat, animal] = ["Dog", "Cat", "Animal"].map(|name| class(db, name));
    for (target, holds) in [(cat, false), (animal, true)] {
        for fix_first in [true, false] {
            let (mut sess, [a, b], [ta, _]) = session(db);
            let policy = Scripted {
                subtypes: vec![(dog, animal)],
                ..Scripted::default()
            };
            capture(&mut sess, db, b, TypeArg::Covariant(ta), Some(dog));
            if fix_first {
                sess.fix(db, &policy, a, object);
            }
            let bound = Bound::upper(target, BoundSource::ExpectedType);
            sess.push_bound(b, bound);
            sess.incorporate(db, &policy);
            if !fix_first {
                assert!(!sess.inconsistent);
                sess.fix(db, &policy, a, object);
            }
            assert_eq!(
                sess.inconsistent, !holds,
                "fix first: {fix_first}, {target:?}"
            );
            assert_eq!(sess.capture_failed, !holds);
            assert_eq!(
                sess.failure.map(seen),
                (!holds).then_some((dog, Rel::SubtypeUnchecked, target, bound.source))
            );
            assert_eq!(bounds(&sess, b), [bound]);
        }
    }
}

#[test]
fn a_declared_capture_bound_follows_chained_fixations() {
    let db = TestDb::new();
    let db = db.db();
    let object = Type::new(
        db,
        TypeKind::Applied {
            base: TypeId::new(
                db,
                DeclOrigin::Error,
                FqName::from_segments("java.lang", &["Object"]),
            ),
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let [dog, cat] = ["Dog", "Cat"].map(|name| class(db, name));
    let (mut sess, [a, b, c], [ta, tb, _]) = session(db);
    let policy = Scripted::default();
    capture(&mut sess, db, c, TypeArg::Covariant(dog), Some(ta));
    let bound = Bound::upper(cat, BoundSource::ExpectedType);
    sess.push_bound(c, bound);
    sess.incorporate(db, &policy);
    sess.fix(db, &policy, a, tb);
    assert!(!sess.inconsistent && !sess.capture_failed);
    sess.fix(db, &policy, b, object);
    assert!(sess.inconsistent && sess.capture_failed);
    assert_eq!(
        sess.failure.map(seen),
        Some((dog, Rel::SubtypeUnchecked, cat, bound.source))
    );
    assert_eq!(bounds(&sess, c), [bound]);
}

#[test]
fn a_capture_target_reduces_against_its_substituted_declared_variable() {
    let db = TestDb::new();
    let db = db.db();
    let number = class(db, "Number");
    let (mut sess, [a, b], [ta, _]) = session(db);
    let policy = Scripted::default();
    capture(&mut sess, db, b, TypeArg::Star, Some(ta));
    sess.push_bound(b, Bound::upper(ta, BoundSource::DeclaredBound));
    sess.push_bound(b, Bound::upper(number, BoundSource::ExpectedType));
    sess.incorporate(db, &policy);
    assert!(!sess.inconsistent);
    assert!(bounds(&sess, a).contains(&Bound::upper(number, BoundSource::ExpectedType)));
    assert!(sess.var(a).unwrap().bounds.lower.is_empty());
}
