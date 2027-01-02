// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Containment of one type argument in another (JLS 18.2.3, 18.2.4), and the
//! declaration-site variance and star projections of Kotlin.

use vlie_inference_constraints::InferenceSession;
use vlie_inference_constraints::Rel::{self, Equal, Subtype};
use vlie_inference_constraints::constraints::ReductionOptions;
use vlie_salsa::Db;
use vlie_type_model::TypeArg::{self, Contravariant, Covariant, Invariant, Star};
use vlie_type_model::{Nullability, Type};

use super::{
    Derived, JAVA, KOTLIN, LANGUAGES, any_nullable, of, open_variable, plain, step, with, workspace,
};

/// What `name<l> rel name<r>` reduces to.
fn contain<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    options: ReductionOptions,
    name: &str,
    (l, rel, r): (&TypeArg<'db>, Rel, &TypeArg<'db>),
) -> (bool, Vec<Derived<'db>>) {
    let side = |arg: &TypeArg<'db>| of(db, name, std::slice::from_ref(arg));
    step(db, sess, options, (side(l), rel, side(r)))
}

/// `S`, ground, and the open variable `α` in each form of a type argument.
fn forms<'db>(t: Type<'db>) -> [TypeArg<'db>; 3] {
    [Invariant(t), Covariant(t), Contravariant(t)]
}

#[test]
fn a_type_or_wildcard_is_contained_by_a_wildcard_through_its_bound() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let s = plain(db, "java.lang.String");
    let [invariant, covariant, contravariant] = forms(s);
    let [_, out_alpha, in_alpha] = forms(alpha);
    for (language, options) in LANGUAGES {
        for (l, r, expected) in [
            // `? extends α` contains `S` and `? extends S` when `S <: α`.
            (&invariant, &out_alpha, (s, Subtype, alpha)),
            (&covariant, &out_alpha, (s, Subtype, alpha)),
            // `? super α` contains `S` and `? super S` when `α <: S`.
            (&invariant, &in_alpha, (alpha, Subtype, s)),
            (&contravariant, &in_alpha, (alpha, Subtype, s)),
        ] {
            let reduced = contain(db, &sess, options, "p.Box", (l, Subtype, r));
            assert_eq!(
                reduced,
                (true, vec![expected]),
                "{language}: {l:?} in {r:?}"
            );
        }
    }
}

#[test]
fn an_argument_that_is_a_type_contains_that_type_alone() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let s = plain(db, "java.lang.String");
    for (language, options) in LANGUAGES {
        for rel in [Subtype, Equal] {
            let c = (&Invariant(s), rel, &Invariant(alpha));
            let reduced = contain(db, &sess, options, "p.Box", c);
            assert_eq!(
                reduced,
                (true, vec![(s, Equal, alpha)]),
                "{language}, {rel:?}"
            );
        }
    }
}

#[test]
fn equality_relates_two_wildcards_of_one_form_by_their_bounds() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let s = plain(db, "java.lang.String");
    for (language, options) in LANGUAGES {
        for (l, r) in [
            (Covariant(s), Covariant(alpha)),
            (Contravariant(s), Contravariant(alpha)),
        ] {
            let reduced = contain(db, &sess, options, "p.Box", (&l, Equal, &r));
            assert_eq!(
                reduced,
                (true, vec![(s, Equal, alpha)]),
                "{language}: {l:?}"
            );
        }
    }
}

#[test]
fn equality_of_two_different_forms_is_false_in_java_and_open_in_kotlin() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let s = plain(db, "java.lang.String");
    for (i, l) in forms(s).iter().enumerate() {
        for (j, r) in forms(alpha).iter().enumerate() {
            if i == j {
                continue;
            }
            for (options, holds) in [(JAVA, false), (KOTLIN, true)] {
                let reduced = contain(db, &sess, options, "p.Box", (l, Equal, r));
                assert_eq!(reduced, (holds, vec![]), "{options:?}: {l:?} = {r:?}");
            }
        }
    }
}

#[test]
fn an_unbounded_wildcard_equals_only_itself_and_one_bounded_by_object() {
    // JLS 4.5.1: `?` is `? extends Object`.
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let object = plain(db, "java.lang.Object").with_top_nullability(db, Nullability::Unknown);
    let out_alpha = Covariant(alpha);
    let by_object = (true, vec![(alpha, Equal, object)]);
    for (l, r, expected) in [
        (&Star, &Star, (true, vec![])),
        (&Star, &out_alpha, by_object.clone()),
        (&out_alpha, &Star, by_object),
        (&Star, &Invariant(alpha), (false, vec![])),
        (&Invariant(alpha), &Star, (false, vec![])),
        (&Star, &Contravariant(alpha), (false, vec![])),
        (&Contravariant(alpha), &Star, (false, vec![])),
    ] {
        let reduced = contain(db, &sess, JAVA, "p.Box", (l, Equal, r));
        assert_eq!(reduced, expected, "{l:?} = {r:?}");
    }
}

#[test]
fn a_missing_object_leaves_an_unbounded_wildcard_equal_to_any_upper_bound() {
    let mut db = vlie_salsa::TestDb::new();
    db.add_java("package p; public class Box<T> {}");
    db.seal_workspace();
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let c = (&Star, Equal, &Covariant(alpha));
    assert_eq!(contain(db, &sess, JAVA, "p.Box", c), (true, vec![]));
}

#[test]
fn a_star_projection_is_equal_to_any_argument_in_kotlin() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    for other in forms(alpha) {
        for (l, r) in [(&Star, &other), (&other, &Star)] {
            let reduced = contain(db, &sess, KOTLIN, "k.Cell", (l, Equal, r));
            assert_eq!(reduced, (true, vec![]), "{l:?} = {r:?}");
        }
    }
}

#[test]
fn an_unbounded_wildcard_contains_every_argument() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (mut sess, alpha) = open_variable(db);
    for capture_star_arguments in [false, true] {
        sess.capture_star_arguments = capture_star_arguments;
        for (language, options) in LANGUAGES {
            for l in forms(alpha).into_iter().chain([Star]) {
                let reduced = contain(db, &sess, options, "p.Box", (&l, Subtype, &Star));
                assert_eq!(reduced, (true, vec![]), "{language}: {l:?}");
            }
        }
    }
}

#[test]
fn a_wildcard_bounds_an_open_argument_by_its_upper_bound() {
    // `List<? extends S> <: List<α>` in a derived bound reads the capture's
    // upper bound; a `? super S` and a `?` have none to read.
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let s = plain(db, "java.lang.String");
    for (language, options) in LANGUAGES {
        for (l, expected) in [
            (Covariant(s), vec![(s, Equal, alpha)]),
            (Contravariant(s), vec![]),
            (Star, vec![]),
        ] {
            let reduced = contain(
                db,
                &sess,
                options,
                "p.Box",
                (&l, Subtype, &Invariant(alpha)),
            );
            assert_eq!(reduced, (true, expected), "{language}: {l:?}");
        }
    }
}

#[test]
fn opposite_wildcards_bound_nothing() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let s = plain(db, "java.lang.String");
    for (language, options) in LANGUAGES {
        for (l, r) in [
            (Covariant(s), Contravariant(alpha)),
            (Contravariant(s), Covariant(alpha)),
            (Star, Contravariant(alpha)),
        ] {
            let reduced = contain(db, &sess, options, "p.Box", (&l, Subtype, &r));
            assert_eq!(reduced, (true, vec![]), "{language}: {l:?} in {r:?}");
        }
    }
}

#[test]
fn a_ground_wildcard_is_no_type_argument_while_deciding_applicability() {
    // `Box<?>` is no `Box<α>` before capture; a wildcard whose own bound is
    // open still passes its bound on.
    let db = workspace(&[], &[]);
    let db = db.db();
    let (mut sess, alpha) = open_variable(db);
    sess.capture_star_arguments = true;
    let other = sess.new_var(vlie_type_model::InferVarFlavour::Invocation);
    let beta = sess.var_type(db, other);
    let s = plain(db, "java.lang.String");
    for (l, expected) in [
        (Star, (false, vec![])),
        (Covariant(s), (false, vec![])),
        (Contravariant(s), (false, vec![])),
        (Contravariant(beta), (false, vec![])),
        (Covariant(beta), (true, vec![(beta, Equal, alpha)])),
    ] {
        let c = (&l, Subtype, &Invariant(alpha));
        assert_eq!(contain(db, &sess, JAVA, "p.Box", c), expected, "{l:?}");
        let (holds, _) = contain(db, &sess, KOTLIN, "p.Box", c);
        assert!(holds, "Kotlin: {l:?}");
    }
}

#[test]
fn an_uncaptured_wildcard_is_contained_by_no_type_in_java() {
    // JLS 18.5.4 compares two methods' parameters without capture.
    let db = workspace(&[], &[]);
    let db = db.db();
    let (mut sess, alpha) = open_variable(db);
    sess.uncaptured_wildcards = true;
    let s = plain(db, "java.lang.String");
    for l in [Star, Covariant(s), Contravariant(s), Covariant(alpha)] {
        for rel in [Subtype, Equal] {
            let c = (&l, rel, &Invariant(alpha));
            let reduced = contain(db, &sess, JAVA, "p.Box", c);
            assert_eq!(reduced, (false, vec![]), "{l:?}, {rel:?}");
            let (holds, _) = contain(db, &sess, KOTLIN, "p.Box", c);
            assert!(holds, "Kotlin: {l:?}, {rel:?}");
        }
        let c = (&l, Subtype, &Star);
        let reduced = contain(db, &sess, JAVA, "p.Box", c);
        assert_eq!(reduced, (true, vec![]), "{l:?} in a wildcard");
    }
}

#[test]
fn a_star_is_contained_by_an_upper_bound_its_declared_bound_reaches() {
    let db = workspace(
        &["package q; public class Numbers<N extends Number> {}"],
        &[],
    );
    let db = db.db();
    let (mut sess, alpha) = open_variable(db);
    sess.capture_star_arguments = true;
    for (language, options) in LANGUAGES {
        for (name, upper, holds) in [
            ("q.Numbers", plain(db, "java.lang.Number"), true),
            ("q.Numbers", with(db, "p.Box", alpha), false),
            ("p.Box", with(db, "p.Box", alpha), false),
        ] {
            let c = (&Star, Subtype, &Covariant(upper));
            let reduced = contain(db, &sess, options, name, c);
            assert_eq!(reduced, (holds, vec![]), "{language}: {name}");
        }
    }
}

#[test]
fn a_star_projection_passes_its_upper_bound_on_in_kotlin() {
    let db = workspace(&[], &["package q\nclass Numbers<N : k.Animal>"]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    for (name, upper) in [
        ("k.Cell", any_nullable(db)),
        ("q.Numbers", plain(db, "k.Animal")),
    ] {
        let c = (&Star, Subtype, &Covariant(alpha));
        let reduced = contain(db, &sess, KOTLIN, name, c);
        assert_eq!(reduced, (true, vec![(upper, Subtype, alpha)]), "{name}");
        let reduced = contain(db, &sess, JAVA, name, c);
        assert_eq!(reduced, (true, vec![]), "{name} in Java");
    }
}

#[test]
fn a_bare_argument_takes_its_declared_variance_under_subtyping_in_kotlin() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let cat = plain(db, "k.Cat");
    for (name, rel, kotlin) in [
        ("k.Producer", Subtype, (cat, Subtype, alpha)),
        ("k.Consumer", Subtype, (alpha, Subtype, cat)),
        ("k.Cell", Subtype, (cat, Equal, alpha)),
        ("k.Producer", Equal, (cat, Equal, alpha)),
        ("k.Consumer", Equal, (cat, Equal, alpha)),
    ] {
        let c = (&Invariant(cat), rel, &Invariant(alpha));
        let reduced = contain(db, &sess, KOTLIN, name, c);
        assert_eq!(reduced, (true, vec![kotlin]), "{name}, {rel:?}");
        let reduced = contain(db, &sess, JAVA, name, c);
        assert_eq!(
            reduced,
            (true, vec![(cat, Equal, alpha)]),
            "{name} in Java, {rel:?}"
        );
    }
}

#[test]
fn a_star_at_a_declared_out_position_meets_a_bare_argument() {
    // `Producer<*> <: Producer<α>` is `Any? <: α`, as `List<*>` passed for
    // an `Iterable<α>`.
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let c = (&Star, Subtype, &Invariant(alpha));
    for (name, expected) in [
        ("k.Producer", vec![(any_nullable(db), Subtype, alpha)]),
        ("k.Consumer", vec![]),
        ("k.Cell", vec![]),
    ] {
        let reduced = contain(db, &sess, KOTLIN, name, c);
        assert_eq!(reduced, (true, expected), "{name}");
    }
}

#[test]
fn an_argument_beyond_the_declared_parameters_is_invariant() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let cat = plain(db, "k.Cat");
    let two = |t| of(db, "k.Producer", &[Invariant(t), Invariant(t)]);
    let reduced = step(db, &sess, KOTLIN, (two(cat), Subtype, two(alpha)));
    assert_eq!(
        reduced,
        (true, vec![(cat, Subtype, alpha), (cat, Equal, alpha)])
    );
}
