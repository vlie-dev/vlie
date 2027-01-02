// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The bounds of a variable, and the constraints two of them imply (JLS
//! 18.3.1, 18.3.2), as a policy is asked to reduce them.

use vlie_inference_constraints::Rel::{Equal, SubtypeUnchecked};
use vlie_inference_constraints::{
    Bound, BoundKind, BoundSource, CaptureOf, InferenceSession, VarBounds,
};
use vlie_salsa::{Db, DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_model::{InferVarId, Nullability, Type, TypeArg, TypeKind};

use crate::scripted::{CALL, Scripted, Seen, bounds, class, nullable, seen, session};

/// The source of the second of two bounds.
const LATER: BoundSource = BoundSource::ExpectedType;

/// A way to bound a variable.
type Side<'db> = fn(Type<'db>, BoundSource) -> Bound<'db>;

/// What the two bounds `first` and `second` of one variable make the policy
/// reduce, and whether the variable's bounds stay consistent, `S <: T` being
/// all the policy knows of `S` and `T`.
fn implied<'db>(
    db: &'db dyn Db,
    first: Bound<'db>,
    second: Bound<'db>,
    subtypes: &[(Type<'db>, Type<'db>)],
) -> (Vec<Seen<'db>>, bool) {
    let (mut sess, [id], _) = session(db);
    let policy = Scripted {
        subtypes: subtypes.to_vec(),
        ..Scripted::default()
    };
    sess.push_bound(id, first);
    sess.incorporate(db, &policy);
    assert_eq!(policy.take_reduced(), [], "one bound implies nothing");
    sess.push_bound(id, second);
    sess.incorporate(db, &policy);
    (policy.take_reduced(), !sess.inconsistent)
}

#[test]
fn each_way_to_bound_a_variable_has_its_kind() {
    let db = TestDb::new();
    let db = db.db();
    let ty = class(db, "S");
    for (bound, kind) in [
        (Bound::lower(ty, LATER), BoundKind::Lower),
        (Bound::upper(ty, LATER), BoundKind::Upper),
        (Bound::equal(ty, LATER), BoundKind::Equal),
    ] {
        let source = LATER;
        assert_eq!(bound, Bound { kind, ty, source });
    }
}

#[test]
fn a_source_says_whether_a_body_or_a_declared_bound_gave_it() {
    for (source, builder_body, declared) in [
        (BoundSource::DeclaredBound, false, true),
        (BoundSource::IncorporatedFromDeclaredBound, false, true),
        (BoundSource::BuilderBody(4), true, false),
        (BoundSource::Argument(0), false, false),
        (BoundSource::ExpectedType, false, false),
        (BoundSource::Receiver, true, false),
        (BoundSource::Explicit, false, false),
        (BoundSource::Incorporated, false, false),
    ] {
        assert_eq!(source.is_builder_body(), builder_body, "{source:?}");
        assert_eq!(source.is_from_declared_bound(), declared, "{source:?}");
    }
}

#[test]
fn bounds_are_kept_by_side_in_the_order_they_came() {
    let db = TestDb::new();
    let db = db.db();
    let [a, b, c, d] = ["A", "B", "C", "D"].map(|name| class(db, name));
    let (mut sess, [id], _) = session(db);
    let policy = Scripted {
        subtypes: [a, b].map(|lower| (lower, c)).into(),
        ..Scripted::default()
    };
    assert!(sess.var(id).expect("the variable").bounds.is_empty());
    let upper = Bound::upper(c, CALL);
    let [first, last] = [a, b].map(|ty| Bound::lower(ty, CALL));
    for bound in [upper, first, last] {
        sess.push_bound(id, bound);
        sess.incorporate(db, &policy);
    }
    let held = &sess.var(id).expect("the variable").bounds;
    assert_eq!(held.lower, [first, last]);
    assert_eq!(held.upper, [upper]);
    assert_eq!(held.equal, []);
    assert_eq!(bounds(&sess, id), [first, last, upper]);
    for (case, sides) in [
        ("lower", [vec![first], vec![], vec![]]),
        ("upper", [vec![], vec![upper], vec![]]),
        ("equal", [vec![], vec![], vec![Bound::equal(d, CALL)]]),
    ] {
        let [lower, upper, equal] = sides;
        let bounds = VarBounds {
            lower,
            upper,
            equal,
        };
        assert!(!bounds.is_empty(), "{case}");
        assert_eq!(bounds.all().count(), 1, "{case}");
    }
}

#[test]
fn bounds_on_two_sides_imply_the_relation_of_their_types() {
    // JLS 18.3.1, whichever of the two came first.
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|name| class(db, name));
    let (lower, upper, equal): (Side, Side, Side) = (Bound::lower, Bound::upper, Bound::equal);
    let below = (s, SubtypeUnchecked, t, BoundSource::Incorporated);
    for (case, first, second) in [
        ("S <: α, α <: T", lower(s, CALL), upper(t, LATER)),
        ("α <: T, S <: α", upper(t, CALL), lower(s, LATER)),
        ("α = S, α <: T", equal(s, CALL), upper(t, LATER)),
        ("α <: T, α = S", upper(t, CALL), equal(s, LATER)),
        ("α = T, S <: α", equal(t, CALL), lower(s, LATER)),
        ("S <: α, α = T", lower(s, CALL), equal(t, LATER)),
    ] {
        let reduced = implied(db, first, second, &[(s, t)]);
        assert_eq!(reduced, (vec![below], true), "{case}");
        let reduced = implied(db, first, second, &[(t, s)]);
        assert_eq!(reduced, (vec![below], false), "{case}, T below S");
    }
}

#[test]
fn two_equalities_imply_an_equality() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|name| class(db, name));
    let both_ways = [(s, t), (t, s)];
    let (reduced, consistent) = implied(
        db,
        Bound::equal(s, CALL),
        Bound::equal(t, LATER),
        &both_ways,
    );
    assert_eq!(reduced, [(t, Equal, s, BoundSource::Incorporated)]);
    assert!(!consistent, "S and T are two types");
}

#[test]
fn bounds_on_one_side_imply_nothing() {
    // Two lower bounds meet in their lub and two upper ones in their glb,
    // when the variable is resolved.
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|name| class(db, name));
    for (case, first, second) in [
        ("lower", Bound::lower(s, CALL), Bound::lower(t, LATER)),
        ("upper", Bound::upper(s, CALL), Bound::upper(t, LATER)),
    ] {
        assert_eq!(implied(db, first, second, &[]), (vec![], true), "{case}");
    }
}

/// The first type argument `wildcard` of `p.Box`, whose type parameter has
/// the bound `declared`.
fn capture_of<'db>(
    db: &'db dyn Db,
    wildcard: TypeArg<'db>,
    declared: Option<Type<'db>>,
) -> CaptureOf<'db> {
    CaptureOf {
        owner: TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &["Box"])),
        index: 0,
        wildcard,
        declared,
        group: None,
    }
}

/// `java.lang.Object`.
fn object(db: &dyn Db) -> Type<'_> {
    let base = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("java.lang", &["Object"]),
    );
    let kind = TypeKind::Applied {
        base,
        args: Box::default(),
        outer: None,
    };
    Type::new(db, kind, Nullability::NotNull)
}

/// A session whose one variable is the capture `capture` and has `bound`, the
/// variable, and what the policy reduced, `subtypes` being all it knows.
fn captured<'db>(
    db: &'db dyn Db,
    capture: CaptureOf<'db>,
    bound: Bound<'db>,
    subtypes: &[(Type<'db>, Type<'db>)],
) -> (InferenceSession<'db>, InferVarId, Vec<Seen<'db>>) {
    let (mut sess, [id], _) = session(db);
    sess.mark_captured(id, capture);
    sess.push_bound(id, bound);
    let policy = Scripted {
        subtypes: subtypes.to_vec(),
        ..Scripted::default()
    };
    sess.incorporate(db, &policy);
    let reduced = policy.take_reduced();
    (sess, id, reduced)
}

/// The wildcards `?`, `? extends t` and `? super t`.
fn wildcards<'db>(t: Type<'db>) -> [TypeArg<'db>; 3] {
    [
        TypeArg::Star,
        TypeArg::Covariant(t),
        TypeArg::Contravariant(t),
    ]
}

#[test]
fn no_type_equals_a_capture() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|name| class(db, name));
    for wildcard in wildcards(s) {
        for ty in [s, t, Type::null_type(db)] {
            let bound = Bound::equal(ty, CALL);
            let capture = capture_of(db, wildcard.clone(), None);
            let (sess, id, reduced) = captured(db, capture, bound, &[]);
            assert!(
                sess.inconsistent && sess.capture_failed,
                "{wildcard:?} = {ty:?}"
            );
            let expected = (sess.var_type(db, id), Equal, ty, CALL);
            assert_eq!(
                sess.failure.map(seen),
                Some(expected),
                "{wildcard:?} = {ty:?}"
            );
            assert_eq!(reduced, [], "{wildcard:?} = {ty:?}");
        }
    }
}

#[test]
fn only_what_is_below_a_super_wildcard_is_below_its_capture() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|name| class(db, name));
    let bound = Bound::lower(s, CALL);
    for wildcard in [TypeArg::Star, TypeArg::Covariant(t)] {
        let capture = capture_of(db, wildcard.clone(), Some(t));
        let (sess, _, reduced) = captured(db, capture, bound, &[(s, t)]);
        assert!(sess.inconsistent && sess.capture_failed, "{wildcard:?}");
        assert_eq!(reduced, [], "{wildcard:?}");
    }
    for (subtypes, holds) in [(vec![(s, t)], true), (vec![], false)] {
        let capture = capture_of(db, TypeArg::Contravariant(t), None);
        let (sess, _, reduced) = captured(db, capture, bound, &subtypes);
        assert_eq!(reduced, [(s, SubtypeUnchecked, t, CALL)]);
        assert_eq!(sess.inconsistent, !holds);
        assert_eq!(sess.capture_failed, !holds);
    }
}

#[test]
fn the_null_type_is_below_every_capture() {
    // JLS 18.3.2 excepts it; Kotlin's `Nothing` is a type like any other.
    let db = TestDb::new();
    let db = db.db();
    let s = class(db, "S");
    let nothing = Type::new_never(db, Nullability::NotNull);
    for wildcard in [TypeArg::Star, TypeArg::Covariant(s)] {
        for (ty, holds) in [
            (Type::null_type(db), true),
            (Type::java_null_type(db), true),
            (nothing, false),
            (nullable(db, s), false),
        ] {
            let capture = capture_of(db, wildcard.clone(), None);
            let (sess, id, reduced) = captured(db, capture, Bound::lower(ty, CALL), &[]);
            assert_eq!(sess.inconsistent, !holds, "{ty:?} below {wildcard:?}");
            assert_eq!(reduced, [], "{ty:?} below {wildcard:?}");
            assert_eq!(bounds(&sess, id), [Bound::lower(ty, CALL)]);
        }
    }
    let capture = capture_of(db, TypeArg::Contravariant(s), None);
    let bound = Bound::lower(Type::null_type(db), CALL);
    assert_eq!(captured(db, capture, bound, &[]).2, []);
}

#[test]
fn an_upper_bound_of_a_capture_is_above_the_bound_that_decides_it() {
    // JLS 18.3.2: `B` the declared bound and `T` the wildcard's, `α <: R`
    // implies `T <: R` when `B` is `Object`, `B <: R` when `T` is, and
    // nothing when neither is. A declared bound that isn't known may be what
    // reaches `R`.
    let db = TestDb::new();
    let db = db.db();
    let [b, t, r] = ["B", "T", "R"].map(|name| class(db, name));
    let object = object(db);
    let [star, extends, above] = wildcards(t);
    let extends_object = TypeArg::Covariant(object);
    for (wildcard, declared, expected) in [
        (&star, Some(b), Some(b)),
        (&star, Some(object), Some(object)),
        (&star, None, None),
        (&above, Some(b), Some(b)),
        (&above, Some(object), Some(object)),
        (&above, None, None),
        (&extends_object, Some(b), Some(b)),
        (&extends_object, Some(object), Some(object)),
        (&extends_object, None, None),
        (&extends, Some(object), Some(t)),
        (&extends, Some(b), None),
        (&extends, None, None),
    ] {
        let bound = Bound::upper(r, CALL);
        let case = format!("{wildcard:?} of {declared:?}");
        for holds in [true, false] {
            let known = expected.filter(|_| holds).map(|s| (s, r));
            let subtypes: Vec<_> = known.into_iter().collect();
            let capture = capture_of(db, wildcard.clone(), declared);
            let (sess, _, reduced) = captured(db, capture, bound, &subtypes);
            let implied: Vec<_> = expected
                .map(|s| (s, SubtypeUnchecked, r, CALL))
                .into_iter()
                .collect();
            assert_eq!(reduced, implied, "{case}");
            assert_eq!(sess.inconsistent, expected.is_some() && !holds, "{case}");
            assert_eq!(sess.capture_failed, sess.inconsistent, "{case}");
        }
    }
}

#[test]
fn a_bound_with_an_open_variable_says_nothing_of_a_capture_yet() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [id, _], [_, beta]) = session(db);
    sess.mark_captured(id, capture_of(db, TypeArg::Star, None));
    let policy = Scripted::default();
    sess.push_bound(id, Bound::equal(beta, CALL));
    sess.incorporate(db, &policy);
    assert!(!sess.inconsistent);
    assert_eq!(policy.take_reduced(), []);
}

#[test]
fn an_error_bound_says_nothing_of_a_capture() {
    let db = TestDb::new();
    let db = db.db();
    let error = Type::new_error(db);
    for wildcard in wildcards(class(db, "T")) {
        for side in [Bound::lower, Bound::upper, Bound::equal] as [Side; 3] {
            let capture = capture_of(db, wildcard.clone(), Some(object(db)));
            let (sess, id, reduced) = captured(db, capture, side(error, CALL), &[]);
            assert!(!sess.inconsistent, "{wildcard:?}");
            assert_eq!(reduced, [], "{wildcard:?}");
            assert_eq!(bounds(&sess, id), [], "{wildcard:?}");
        }
    }
}

#[test]
fn an_argument_that_is_a_type_captures_nothing() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|name| class(db, name));
    for side in [Bound::lower, Bound::upper, Bound::equal] as [Side; 3] {
        let capture = capture_of(db, TypeArg::Invariant(t), Some(object(db)));
        let (sess, _, reduced) = captured(db, capture, side(s, CALL), &[]);
        assert!(!sess.inconsistent);
        assert_eq!(reduced, []);
    }
}
