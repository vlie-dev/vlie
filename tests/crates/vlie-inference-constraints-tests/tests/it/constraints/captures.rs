// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A captured type variable on either side of a subtype constraint (JLS
//! 4.10.2, 5.1.10, 18.2.3).

use vlie_inference_constraints::Rel::{Equal, Subtype};
use vlie_type_model::{CaptureSite, Type, TypeKind};

use super::{
    LANGUAGES, array, capture, class, non_null, open_variable, param, plain, step, step_refusing,
    with, workspace,
};

#[test]
fn a_capture_is_below_what_its_upper_bound_is_below() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let bound = with(db, "p.Box", plain(db, "java.lang.String"));
    let one = capture(db, 0, bound, None);
    let two = capture(db, 1, one, None);
    for (language, options) in LANGUAGES {
        for target in [
            with(db, "p.Box", alpha),
            array(db, alpha),
            param(db, "p.Box", 0),
        ] {
            for (case, captured) in [("a capture", one), ("a capture of a capture", two)] {
                let (c, derived) = ((captured, Subtype, target), (bound, Subtype, target));
                let reduced = step(db, &sess, options, c);
                assert_eq!(reduced, (true, vec![derived]), "{language}: {case}");
                let reduced = step_refusing(db, &sess, options, c, &[derived]);
                assert_eq!(reduced, (false, vec![derived]), "{language}: {case}");
            }
        }
    }
}

#[test]
fn the_null_of_a_capture_goes_to_its_upper_bound() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let bound = with(db, "p.Box", plain(db, "java.lang.String"));
    let target = with(db, "p.Box", alpha);
    let inner = capture(db, 0, bound, None);
    for (case, captured, expected) in [
        ("none has null", capture(db, 1, inner, None), bound),
        (
            "the outer one",
            capture(db, 1, inner, None).or_null(db),
            bound.or_null(db),
        ),
        (
            "the inner one",
            capture(db, 1, inner.or_null(db), None),
            bound.or_null(db),
        ),
    ] {
        for (language, options) in LANGUAGES {
            let reduced = step(db, &sess, options, (captured, Subtype, target));
            let derived = vec![(expected, Subtype, target)];
            assert_eq!(reduced, (true, derived), "{language}: {case}");
        }
    }
}

#[test]
fn a_type_is_below_a_capture_through_its_lower_bound() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let object = plain(db, "java.lang.Object");
    let (lhs, lower) = (with(db, "p.Box", alpha), with(db, "p.Box", object));
    let bounded = capture(db, 0, object, Some(lower));
    for (language, options) in LANGUAGES {
        for (rhs, expected) in [(bounded, lower), (bounded.or_null(db), lower.or_null(db))] {
            let (c, derived) = ((lhs, Subtype, rhs), (lhs, Subtype, expected));
            let reduced = step(db, &sess, options, c);
            assert_eq!(reduced, (true, vec![derived]), "{language}: {rhs:?}");
            let reduced = step_refusing(db, &sess, options, c, &[derived]);
            assert_eq!(reduced, (false, vec![derived]), "{language}: {rhs:?}");
        }
        let unbounded = capture(db, 0, object, None);
        let reduced = step(db, &sess, options, (lhs, Subtype, unbounded));
        assert_eq!(reduced, (false, vec![]), "{language}: nothing is below it");
    }
}

#[test]
fn a_capture_is_below_itself_and_each_capture_above_it() {
    // `CAP#1 extends CAP#2`, as `<T, U extends T>` captures: javac's
    // `isSubtype` meets `CAP#2` on the way up.
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, _) = open_variable(db);
    let object = plain(db, "java.lang.Object");
    let top = capture(db, 0, object, None);
    let middle = capture(db, 1, top, None);
    let bottom = capture(db, 2, middle, None);
    for (language, options) in LANGUAGES {
        for (lhs, rhs, holds) in [
            (top, top, true),
            (middle, top, true),
            (bottom, top, true),
            (bottom, middle, true),
            (top, middle, false),
            (middle, bottom, false),
            // `null` is no value of a capture that hasn't it.
            (top, top.or_null(db), true),
            (top.or_null(db), top.or_null(db), true),
            (top.or_null(db), top, false),
            (middle.or_null(db), top, false),
        ] {
            let reduced = step(db, &sess, options, (lhs, Subtype, rhs));
            assert_eq!(reduced, (holds, vec![]), "{language}: {lhs:?} <: {rhs:?}");
        }
    }
}

#[test]
fn a_capture_meets_the_lower_bound_of_another_as_itself() {
    // `CAP#1 <: CAP#2 super CAP#1`: what `CAP#1` extends would be too much.
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, _) = open_variable(db);
    let object = plain(db, "java.lang.Object");
    let one = capture(db, 0, object, None);
    let two = capture(db, 1, object, Some(one));
    for (language, options) in LANGUAGES {
        let reduced = step(db, &sess, options, (one, Subtype, two));
        assert_eq!(reduced, (true, vec![(one, Subtype, one)]), "{language}");
    }
}

#[test]
fn two_captures_wait_for_an_equality() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let one = capture(db, 0, with(db, "p.Box", alpha), None);
    let two = capture(db, 1, with(db, "p.Box", alpha), None);
    for (language, options) in LANGUAGES {
        let reduced = step(db, &sess, options, (one, Equal, two));
        assert_eq!(reduced, (true, vec![]), "{language}");
    }
}

#[test]
fn a_capture_bounded_by_itself_contradicts_nothing() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let owner = class(db, "p.Box");
    let kind = TypeKind::Captured {
        owner,
        index: 0,
        upper: Type::capture_self_placeholder(db, owner, 0),
        lower: None,
        site: CaptureSite::Receiver,
        siblings: Box::default(),
    };
    let circular = non_null(db, kind);
    for (language, options) in LANGUAGES {
        let c = (circular, Subtype, with(db, "p.Box", alpha));
        assert_eq!(step(db, &sess, options, c), (true, vec![]), "{language}");
    }
}
