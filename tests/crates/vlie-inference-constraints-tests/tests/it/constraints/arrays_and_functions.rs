// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Array types, function types, and types that don't decompose (JLS 4.10.3,
//! 18.2.1, 18.2.3).

use vlie_inference_constraints::Rel::{self, Compatible, Equal, Subtype, SubtypeUnchecked};
use vlie_salsa::Db;
use vlie_type_model::{PrimitiveType, Type, TypeKind};

use super::{
    JAVA, KOTLIN, LANGUAGES, array, function, int, non_null, open_variable, plain, step,
    step_refusing, with, workspace,
};

const RELATIONS: [Rel; 4] = [Subtype, SubtypeUnchecked, Compatible, Equal];

#[test]
fn arrays_of_references_relate_their_elements() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let string = plain(db, "java.lang.String");
    for (language, options) in LANGUAGES {
        for rel in RELATIONS {
            let c = (array(db, string), rel, array(db, alpha));
            let element = (string, rel, alpha);
            let reduced = step(db, &sess, options, c);
            assert_eq!(reduced, (true, vec![element]), "{language}, {rel:?}");
            let reduced = step_refusing(db, &sess, options, c, &[element]);
            assert_eq!(reduced, (false, vec![element]), "{language}, {rel:?}");
        }
    }
}

#[test]
fn an_array_of_primitives_relates_to_itself_alone() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let long = Type::new_primitive(db, PrimitiveType::Long);
    for (language, options) in LANGUAGES {
        for (l, r, holds) in [
            (int(db), int(db), true),
            (int(db), long, false),
            (int(db), alpha, false),
            (alpha, int(db), false),
        ] {
            for rel in [Subtype, Equal] {
                let reduced = step(db, &sess, options, (array(db, l), rel, array(db, r)));
                assert_eq!(reduced, (holds, vec![]), "{language}: {l:?} {rel:?} {r:?}");
            }
        }
    }
}

#[test]
fn an_array_has_three_classes_above_it() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let elements = array(db, alpha);
    for (language, options) in LANGUAGES {
        for (class, holds) in [
            ("java.lang.Object", true),
            ("java.lang.Cloneable", true),
            ("java.io.Serializable", true),
            ("java.lang.String", false),
            ("java.lang.Runnable", false),
        ] {
            let above = plain(db, class);
            let reduced = step(db, &sess, options, (elements, Subtype, above));
            assert_eq!(reduced, (holds, vec![]), "{language}: {class}");
            let reduced = step(db, &sess, options, (elements, Equal, above));
            assert_eq!(reduced, (false, vec![]), "{language}: {class}");
        }
        let generic = with(db, "java.util.List", alpha);
        let reduced = step(db, &sess, options, (elements, Subtype, generic));
        assert_eq!(reduced, (false, vec![]), "{language}");
    }
}

#[test]
fn nothing_but_an_array_is_below_an_array() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let (elements, callable) = (array(db, alpha), function(db, &[], alpha));
    for (language, options) in LANGUAGES {
        for (lhs, rhs) in [
            (plain(db, "java.lang.Object"), elements),
            (with(db, "java.util.List", alpha), elements),
            (callable, elements),
            (elements, callable),
        ] {
            for rel in [Subtype, Equal] {
                let reduced = step(db, &sess, options, (lhs, rel, rhs));
                assert_eq!(
                    reduced,
                    (false, vec![]),
                    "{language}: {lhs:?} {rel:?} {rhs:?}"
                );
            }
        }
    }
}

#[test]
fn a_function_takes_more_and_gives_less_than_its_supertype() {
    // `(A, B) -> C <: (α, α) -> α`: inputs the other way round, then the
    // result, each by the relation of the whole.
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let [a, b, c] = ["k.Animal", "k.Cat", "java.lang.String"].map(|name| plain(db, name));
    let (sub, sup) = (
        function(db, &[a, b], c),
        function(db, &[alpha, alpha], alpha),
    );
    for (language, options) in LANGUAGES {
        for rel in RELATIONS {
            let parts = [(alpha, rel, a), (alpha, rel, b), (c, rel, alpha)];
            let reduced = step(db, &sess, options, (sub, rel, sup));
            assert_eq!(reduced, (true, parts.to_vec()), "{language}, {rel:?}");
            for (i, part) in parts.iter().enumerate() {
                let reduced = step_refusing(db, &sess, options, (sub, rel, sup), &[*part]);
                let expected = parts[..=i].to_vec();
                assert_eq!(reduced, (false, expected), "{language}, {rel:?}, part {i}");
            }
        }
    }
}

fn function_kind<'db>(
    db: &'db dyn Db,
    receiver: Option<Type<'db>>,
    params: &[Type<'db>],
    ret: Type<'db>,
    suspend: bool,
) -> Type<'db> {
    let kind = TypeKind::Function {
        receiver,
        params: params.into(),
        ret,
        suspend,
    };
    non_null(db, kind)
}

#[test]
fn a_receiver_is_the_first_input() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let [a, b, c] = ["k.Animal", "k.Cat", "java.lang.String"].map(|name| plain(db, name));
    let extension = function_kind(db, Some(a), &[b], c, false);
    let plain_function = function(db, &[alpha, alpha], alpha);
    let open_extension = function_kind(db, Some(alpha), &[alpha], alpha, false);
    let parts = vec![
        (alpha, Subtype, a),
        (alpha, Subtype, b),
        (c, Subtype, alpha),
    ];
    for sup in [plain_function, open_extension] {
        let reduced = step(db, &sess, KOTLIN, (extension, Subtype, sup));
        assert_eq!(reduced, (true, parts.clone()), "{sup:?}");
    }
    let sub = function(db, &[a, b], c);
    let reduced = step(db, &sess, KOTLIN, (sub, Subtype, open_extension));
    assert_eq!(reduced, (true, parts));
}

#[test]
fn functions_of_different_shapes_are_unrelated() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let one = function(db, &[alpha], alpha);
    let none = function(db, &[], alpha);
    let receiver_and_one = function_kind(db, Some(alpha), &[alpha], alpha, false);
    let suspending = function_kind(db, None, &[alpha], alpha, true);
    for (language, options) in LANGUAGES {
        for other in [none, receiver_and_one, suspending] {
            for (lhs, rhs) in [(one, other), (other, one)] {
                for rel in [Compatible, Equal] {
                    let reduced = step(db, &sess, options, (lhs, rel, rhs));
                    assert_eq!(
                        reduced,
                        (false, vec![]),
                        "{language}: {lhs:?} {rel:?} {rhs:?}"
                    );
                }
            }
        }
    }
    let other = function_kind(db, None, &[], alpha, true);
    let reduced = step(db, &sess, KOTLIN, (suspending, Subtype, suspending));
    assert!(reduced.0, "two suspending functions relate");
    assert!(!step(db, &sess, KOTLIN, (suspending, Subtype, other)).0);
}

#[test]
fn a_unit_result_takes_every_body_unless_the_functions_are_equal() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let unit = Type::new_unit(db);
    let (sub, sup) = (function(db, &[], alpha), function(db, &[], unit));
    for (language, options) in LANGUAGES {
        for (rel, expected) in [
            (Subtype, vec![]),
            (SubtypeUnchecked, vec![]),
            (Compatible, vec![]),
            (Equal, vec![(alpha, Equal, unit)]),
        ] {
            let reduced = step(db, &sess, options, (sub, rel, sup));
            assert_eq!(reduced, (true, expected), "{language}, {rel:?}");
        }
        // A lambda whose body gives `Unit` is no function to a `String`.
        let reduced = step(db, &sess, options, (sup, Subtype, sub));
        assert_eq!(reduced, (true, vec![(unit, Subtype, alpha)]), "{language}");
    }
}

#[test]
fn a_returned_lambda_bounds_no_open_result_in_java() {
    // `() -> () -> "x"` against `() -> α`: the inner lambda is a poly
    // expression without a target (JLS 15.12.2.2).
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let string = plain(db, "java.lang.String");
    let inner = function(db, &[], string);
    let result = |t| function(db, &[], t);
    for (case, options, l, rel, r, expected) in [
        ("open result", JAVA, inner, Compatible, alpha, vec![]),
        (
            "open result, Kotlin",
            KOTLIN,
            inner,
            Compatible,
            alpha,
            vec![inner],
        ),
        ("equality", JAVA, inner, Equal, alpha, vec![inner]),
        ("no lambda", JAVA, alpha, Compatible, alpha, vec![alpha]),
        (
            "ground result",
            JAVA,
            inner,
            Compatible,
            string,
            vec![inner],
        ),
    ] {
        let reduced = step(db, &sess, options, (result(l), rel, result(r)));
        let expected = expected.into_iter().map(|t| (t, rel, r)).collect();
        assert_eq!(reduced, (true, expected), "{case}");
    }
}

#[test]
fn types_that_do_not_decompose_wait_for_their_variables() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let boxed = with(db, "p.Box", alpha);
    let callable = function(db, &[], alpha);
    for (language, options) in LANGUAGES {
        for (lhs, rhs) in [
            (int(db), boxed),
            (boxed, int(db)),
            (callable, boxed),
            (boxed, callable),
            (Type::new_unit(db), array(db, alpha)),
        ] {
            for rel in [Subtype, Equal] {
                let reduced = step(db, &sess, options, (lhs, rel, rhs));
                assert_eq!(
                    reduced,
                    (true, vec![]),
                    "{language}: {lhs:?} {rel:?} {rhs:?}"
                );
            }
        }
    }
}
