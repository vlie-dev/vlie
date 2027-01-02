// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Two class types: one class, the two names of a mapped class, or a class
//! and a supertype of another (JLS 18.2.3, 18.2.4).

use vlie_inference_constraints::Rel::{Equal, Subtype};
use vlie_type_model::{Type, TypeArg, TypeKind};

use super::{
    JAVA, KOTLIN, LANGUAGES, applied, class, non_null, of, open_variable, param, plain, step,
    step_refusing, with, workspace,
};

#[test]
fn a_subclass_reduces_by_its_supertype_of_the_other_class() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let tag = plain(db, "p.Tag");
    let target = with(db, "p.Box", alpha);
    for (language, options) in LANGUAGES {
        for (case, sub) in [
            ("its own argument passed on", with(db, "p.Sub", tag)),
            ("an argument its header names", plain(db, "p.Leaf")),
        ] {
            let (holds, derived) = step(db, &sess, options, (sub, Subtype, target));
            assert!(holds, "{case}, {language}");
            let [(lhs, Subtype, rhs)] = derived[..] else {
                panic!("{case}, {language}: {derived:?}");
            };
            assert_eq!(rhs, target, "{case}, {language}");
            assert_eq!(
                *lhs.kind(db),
                applied(class(db, "p.Box"), &args_of(db, lhs), None),
                "{case}, {language}",
            );
            let [TypeArg::Invariant(argument)] = args_of(db, lhs)[..] else {
                panic!("{case}, {language}: {lhs:?}");
            };
            assert_eq!(argument.kind(db), tag.kind(db), "{case}, {language}",);
        }
    }
}

fn args_of<'db>(db: &'db dyn vlie_salsa::Db, t: Type<'db>) -> Box<[TypeArg<'db>]> {
    match t.kind(db) {
        TypeKind::Applied { args, .. } => args.clone(),
        other => panic!("a class type, not {other:?}"),
    }
}

#[test]
fn a_subclass_reaches_a_mapped_class_under_either_name() {
    // A Kotlin class has the Kotlin `Collection` alone among its supertypes,
    // which the Java one maps to; a Java class has both.
    let source = "package k\nclass Tags : kotlin.collections.List<p.Tag>";
    let db = workspace(&[], &[source]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let kotlin = plain(db, "k.Tags");
    let java = with(db, "java.util.ArrayList", plain(db, "p.Tag"));
    let (kotlin_name, java_name) = ("kotlin.collections.Collection", "java.util.Collection");
    for (sub, name, through) in [
        (kotlin, kotlin_name, kotlin_name),
        (kotlin, java_name, kotlin_name),
        (java, kotlin_name, kotlin_name),
        (java, java_name, java_name),
    ] {
        let target = with(db, name, alpha);
        let (holds, derived) = step(db, &sess, KOTLIN, (sub, Subtype, target));
        assert!(holds, "{sub:?} below {name}");
        let [(lhs, Subtype, rhs)] = derived[..] else {
            panic!("{sub:?} below {name}: {derived:?}");
        };
        assert_eq!(rhs, target, "{sub:?} below {name}");
        let TypeKind::Applied { base, args, .. } = lhs.kind(db) else {
            panic!("{sub:?} below {name}: {lhs:?}");
        };
        let through = class(db, through);
        assert_eq!(
            base.fqn_ref(db),
            through.fqn_ref(db),
            "{sub:?} below {name}"
        );
        let argument = args[0].inner().expect("the list's own argument");
        assert_eq!(
            argument.kind(db),
            plain(db, "p.Tag").kind(db),
            "{sub:?} below {name}"
        );
    }
}

#[test]
fn a_class_without_a_supertype_of_the_other_class_is_no_subtype() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let target = with(db, "p.Box", alpha);
    let unrelated = with(db, "java.util.List", plain(db, "java.lang.String"));
    for (language, options) in LANGUAGES {
        let reduced = step(db, &sess, options, (unrelated, Subtype, target));
        assert_eq!(reduced, (false, vec![]), "{language}");
    }
}

#[test]
fn two_different_classes_are_not_equal() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let string = plain(db, "java.lang.String");
    let (sub, sup) = (with(db, "p.Sub", string), with(db, "p.Box", alpha));
    for (language, options) in LANGUAGES {
        for (lhs, rhs) in [(sub, sup), (sup, sub)] {
            let reduced = step(db, &sess, options, (lhs, Equal, rhs));
            assert_eq!(reduced, (false, vec![]), "{language}");
        }
    }
}

#[test]
fn a_parameterized_class_is_a_subtype_of_its_raw_class_alone() {
    // JLS 4.10.2: `Box<α> <: Box`; the way back is an unchecked conversion,
    // which the policy decides, and the two are never equal.
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let (raw, boxed) = (plain(db, "p.Box"), with(db, "p.Box", alpha));
    for (language, options) in LANGUAGES {
        for (lhs, rel, rhs, holds) in [
            (boxed, Subtype, raw, true),
            (raw, Subtype, boxed, false),
            (boxed, Equal, raw, false),
            (raw, Equal, boxed, false),
        ] {
            let reduced = step(db, &sess, options, (lhs, rel, rhs));
            assert_eq!(reduced, (holds, vec![]), "{language}, {rel:?}");
        }
    }
}

#[test]
fn a_raw_class_is_below_its_all_star_parameterization_in_kotlin() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let star = TypeArg::Star;
    let raw = plain(db, "p.Pair");
    let stars = of(db, "p.Pair", &[star.clone(), star.clone()]);
    let one_star = of(db, "p.Pair", &[star, TypeArg::Invariant(alpha)]);
    for (case, options, rel, rhs, holds) in [
        ("all stars, Kotlin", KOTLIN, Subtype, stars, true),
        ("one star, Kotlin", KOTLIN, Subtype, one_star, false),
        ("all stars, Java", JAVA, Subtype, stars, false),
        ("equality, Kotlin", KOTLIN, Equal, stars, false),
    ] {
        let reduced = step(db, &sess, options, (raw, rel, rhs));
        assert_eq!(reduced, (holds, vec![]), "{case}");
    }
}

#[test]
fn arguments_reduce_position_by_position_until_one_fails() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let (string, number) = (plain(db, "java.lang.String"), plain(db, "java.lang.Number"));
    let pair = |a, b| {
        of(
            db,
            "p.Pair",
            &[TypeArg::Invariant(a), TypeArg::Invariant(b)],
        )
    };
    let (lhs, rhs) = (pair(string, number), pair(alpha, alpha));
    let (first, second) = ((string, Equal, alpha), (number, Equal, alpha));
    for (language, options) in LANGUAGES {
        for rel in [Subtype, Equal] {
            let c = (lhs, rel, rhs);
            let reduced = step(db, &sess, options, c);
            assert_eq!(reduced, (true, vec![first, second]), "{language}, {rel:?}");
            let reduced = step_refusing(db, &sess, options, c, &[first]);
            assert_eq!(reduced, (false, vec![first]), "{language}, {rel:?}");
            let reduced = step_refusing(db, &sess, options, c, &[second]);
            assert_eq!(reduced, (false, vec![first, second]), "{language}, {rel:?}");
        }
    }
}

#[test]
fn an_inner_class_relates_its_enclosing_type_when_both_have_one() {
    // `Outer<String>.Inner<Number> <: Outer<α>.Inner<α>` relates `Number`
    // and `α`, and then the two parameterizations of `Outer`.
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let (string, number) = (plain(db, "java.lang.String"), plain(db, "java.lang.Number"));
    let inner = |outer, arg| {
        let base = class(db, "p.Box");
        non_null(db, applied(base, &[TypeArg::Invariant(arg)], outer))
    };
    let (closed, open) = (with(db, "p.Sub", string), with(db, "p.Sub", alpha));
    let arguments = (number, Equal, alpha);
    for rel in [Subtype, Equal] {
        let enclosing = (closed, rel, open);
        for (case, lhs, rhs, expected) in [
            ("both", Some(closed), Some(open), vec![arguments, enclosing]),
            ("left", Some(closed), None, vec![arguments]),
            ("right", None, Some(open), vec![arguments]),
        ] {
            let c = (inner(lhs, number), rel, inner(rhs, alpha));
            assert_eq!(
                step(db, &sess, JAVA, c),
                (true, expected),
                "{case}, {rel:?}"
            );
        }
        let c = (inner(Some(closed), number), rel, inner(Some(open), alpha));
        let reduced = step_refusing(db, &sess, JAVA, c, &[enclosing]);
        assert_eq!(reduced, (false, vec![arguments, enclosing]), "{rel:?}");
        let reduced = step_refusing(db, &sess, JAVA, c, &[arguments]);
        assert_eq!(reduced, (false, vec![arguments]), "{rel:?}");
    }
}

#[test]
fn the_two_names_of_a_mapped_class_relate_their_arguments() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let string = plain(db, "java.lang.String");
    let java = |t| with(db, "java.util.List", t);
    let kotlin = |t| with(db, "kotlin.collections.List", t);
    let mutable = |t| with(db, "kotlin.collections.MutableList", t);
    for (case, options, lhs, rel, rhs, expected) in [
        // `List<out E>` governs when it is the supertype, and the subtype's
        // own declaration when the supertype is the Java class.
        (
            "Java below Kotlin",
            KOTLIN,
            java(string),
            Subtype,
            kotlin(alpha),
            Subtype,
        ),
        (
            "Kotlin below Java",
            KOTLIN,
            kotlin(string),
            Subtype,
            java(alpha),
            Subtype,
        ),
        (
            "mutable below Java",
            KOTLIN,
            mutable(string),
            Subtype,
            java(alpha),
            Equal,
        ),
        (
            "Java below mutable",
            KOTLIN,
            java(string),
            Subtype,
            mutable(alpha),
            Equal,
        ),
        (
            "no declared variance",
            JAVA,
            java(string),
            Subtype,
            kotlin(alpha),
            Equal,
        ),
        (
            "equality",
            KOTLIN,
            java(string),
            Equal,
            kotlin(alpha),
            Equal,
        ),
    ] {
        let reduced = step(db, &sess, options, (lhs, rel, rhs));
        assert_eq!(reduced, (true, vec![(string, expected, alpha)]), "{case}");
    }
}

#[test]
fn a_raw_mapped_class_is_compared_by_name() {
    // The arguments don't line up, so the classes alone decide.
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let raw = plain(db, "java.util.List");
    let target = with(db, "kotlin.collections.List", alpha);
    let (holds, derived) = step(db, &sess, KOTLIN, (raw, Equal, target));
    assert!(holds);
    assert_eq!(derived, []);
}

#[test]
fn a_type_variable_of_the_class_is_an_argument_like_any_other() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let t = param(db, "p.Box", 0);
    let c = (with(db, "p.Box", t), Subtype, with(db, "p.Box", alpha));
    assert_eq!(step(db, &sess, JAVA, c), (true, vec![(t, Equal, alpha)]));
}
