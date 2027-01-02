// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unchecked conversion (JLS 5.1.9) in reduction and in incorporation.

use vlie_inference_constraints::{
    Bound, BoundKind, BoundSource, Constraint, InferencePolicy, Reduced, Rel,
};
use vlie_inference_constraints_java::JavaPolicy;
use vlie_type_model::{CaptureSite, TypeArg};

use super::{
    Reduction, SOURCE, array, capture, class, function, generic, intersection, of, reduce, session,
    type_variable, workspace, zoo,
};

const PERMITTING: [Rel; 2] = [Rel::Compatible, Rel::SubtypeUnchecked];
const STRICT: [Rel; 2] = [Rel::Subtype, Rel::Equal];

#[test]
fn a_raw_type_converts_to_a_parameterization_unchecked_and_bounds_nothing() {
    // `RawBox` names `Crate` raw in its clause; a raw `DogBox` has erased
    // supertypes, though its clause says `Box<Dog>` (JLS 4.8).
    let db = zoo();
    let db = db.db();
    let (sess, _, [var]) = session(db);
    let (open, proper) = (of(db, "Box", &[var]), of(db, "Box", &[class(db, "Cat")]));
    for name in ["Box", "Crate", "RawBox", "DogBox"] {
        let raw = class(db, name);
        for target in [open, proper] {
            for (lhs, rhs) in [
                (raw, target),
                (array(db, raw), array(db, target)),
                (array(db, array(db, raw)), array(db, array(db, target))),
            ] {
                for rel in PERMITTING {
                    assert_eq!(
                        reduce(db, &sess, lhs, rel, rhs),
                        Reduction::by_unchecked_conversion(),
                        "{name} {rel:?}"
                    );
                }
                for rel in STRICT {
                    assert!(
                        reduce(db, &sess, lhs, rel, rhs).is_false(),
                        "{name} {rel:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_type_that_is_bounded_by_a_raw_type_converts_as_that_type() {
    let db =
        workspace("class Dog {} interface Runner {} class Box<T> {} class Owner<R extends Box> {}");
    let db = db.db();
    let (sess, _, [var]) = session(db);
    let raw = class(db, "Box");
    for from in [
        type_variable(db, "Owner", 0),
        capture(db, raw, CaptureSite::Argument(0)),
        intersection(db, &[class(db, "Runner"), raw]),
    ] {
        for to in [of(db, "Box", &[var]), of(db, "Box", &[class(db, "Dog")])] {
            for rel in PERMITTING {
                assert_eq!(
                    reduce(db, &sess, from, rel, to),
                    Reduction::by_unchecked_conversion(),
                    "{from:?} {rel:?} {to:?}"
                );
            }
            assert!(reduce(db, &sess, from, Rel::Subtype, to).is_false());
        }
    }
}

#[test]
fn a_raw_type_is_not_converted_to_a_part_of_an_intersection() {
    // Only a parameterized class or an array of one is a target of unchecked
    // conversion (JLS 18.2.2).
    let db = workspace(
        "interface Runner {} class Box<T> {} class RawRunner extends Box implements Runner {}",
    );
    let db = db.db();
    let (sess, _, [var]) = session(db);
    let both = intersection(db, &[of(db, "Box", &[var]), class(db, "Runner")]);
    for rel in PERMITTING {
        assert!(
            reduce(db, &sess, class(db, "RawRunner"), rel, both).is_false(),
            "{rel:?}"
        );
    }
}

#[test]
fn a_raw_type_argument_is_not_converted() {
    // `Box<Box>` is no `Box<Box<α>>`, nor a `Box<? extends Box<α>>`.
    let db = zoo();
    let db = db.db();
    let (sess, _, [var]) = session(db);
    let target = of(db, "Box", &[var]);
    for (raw, target) in [
        (class(db, "Box"), target),
        (class(db, "RawBox"), target),
        (array(db, class(db, "Box")), array(db, target)),
    ] {
        for argument in [TypeArg::Invariant(target), TypeArg::Covariant(target)] {
            for rel in PERMITTING {
                assert!(
                    reduce(
                        db,
                        &sess,
                        of(db, "Box", &[raw]),
                        rel,
                        generic(db, "Box", std::slice::from_ref(&argument))
                    )
                    .is_false(),
                    "{rel:?} {argument:?}"
                );
            }
        }
    }
}

#[test]
fn a_reifiable_target_and_a_parameterized_source_convert_checked() {
    let db = zoo();
    let db = db.db();
    let (sess, [a], [var]) = session(db);
    let dog = class(db, "Dog");
    let raw = class(db, "Box");
    let any = generic(db, "Box", &[TypeArg::Star]);
    for (lhs, rhs) in [
        (raw, any),
        (array(db, raw), array(db, any)),
        (class(db, "RawBox"), any),
        (of(db, "Box", &[var]), raw),
        (of(db, "Crate", &[dog]), raw),
    ] {
        for rel in PERMITTING {
            assert_eq!(
                reduce(db, &sess, lhs, rel, rhs),
                Reduction::to(&[]),
                "{lhs:?} {rel:?} {rhs:?}"
            );
        }
    }
    assert_eq!(
        reduce(
            db,
            &sess,
            of(db, "Crate", &[dog]),
            Rel::Compatible,
            of(db, "Box", &[var])
        ),
        Reduction::to(&[(a, BoundKind::Equal, dog)])
    );
    assert_eq!(
        reduce(db, &sess, of(db, "Box", &[var]), Rel::Subtype, raw),
        Reduction::to(&[])
    );
    assert!(reduce(db, &sess, of(db, "Box", &[var]), Rel::Equal, raw).is_false());
}

#[test]
fn the_unchecked_flag_once_set_stays_set() {
    let db = zoo();
    let db = db.db();
    let (sess, _, [var]) = session(db);
    let raw = class(db, "Box");
    let any = generic(db, "Box", &[TypeArg::Star]);
    let dog = class(db, "Dog");
    for (lhs, rhs) in [(raw, any), (dog, var), (raw, of(db, "Box", &[dog]))] {
        let mut unchecked = true;
        let constraint = Constraint {
            lhs,
            rhs,
            rel: Rel::Compatible,
            source: SOURCE,
        };
        let mut out = Reduced::default();
        assert!(JavaPolicy.reduce_with(db, &sess, constraint, &mut out, &mut unchecked));
        assert!(unchecked, "{rhs:?}");
    }
}

#[test]
fn a_callback_converts_its_raw_result_only_when_compatible() {
    let db = zoo();
    let db = db.db();
    let (sess, _, [var]) = session(db);
    let raw = function(db, &[], class(db, "Box"));
    for (target, unchecked) in [
        (of(db, "Box", &[class(db, "Dog")]), true),
        (of(db, "Box", &[var]), true),
        (generic(db, "Box", &[TypeArg::Star]), false),
    ] {
        for rel in PERMITTING {
            let reduction = reduce(db, &sess, raw, rel, function(db, &[], target));
            assert!(reduction.holds, "{rel:?} {target:?}");
            assert_eq!(reduction.unchecked, unchecked, "{rel:?} {target:?}");
            assert_eq!(reduction.bounds, []);
        }
        for rel in STRICT {
            assert!(
                reduce(db, &sess, raw, rel, function(db, &[], target)).is_false(),
                "{rel:?} {target:?}"
            );
        }
    }
}

#[test]
fn incorporation_converts_a_raw_instantiation_to_its_declared_bound() {
    // `<T, W extends Box<T>>` with `W = Box`.
    let db = zoo();
    let db = db.db();
    let (mut sess, [_, w], [t, _]) = session(db);
    let declared = Bound::upper(of(db, "Box", &[t]), BoundSource::DeclaredBound);
    sess.push_bound(w, declared);
    sess.push_bound(w, Bound::equal(class(db, "Box"), SOURCE));
    sess.incorporate(db, &JavaPolicy);
    assert!(!sess.inconsistent);
    assert!(sess.unchecked_conversion());

    // `W = Box<Box>` beside `W extends Box<? extends Box<T>>` would need the
    // conversion within an argument.
    let (mut sess, [_, w], [t, _]) = session(db);
    let nested = generic(db, "Box", &[TypeArg::Covariant(of(db, "Box", &[t]))]);
    sess.push_bound(w, Bound::upper(nested, BoundSource::DeclaredBound));
    sess.push_bound(w, Bound::equal(of(db, "Box", &[class(db, "Box")]), SOURCE));
    sess.incorporate(db, &JavaPolicy);
    assert!(sess.inconsistent);
}
