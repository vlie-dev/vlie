// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reduction of a constraint that names a variable itself, a null type, a
//! primitive or a function type (JLS 18.2.1, 18.2.2).

use vlie_inference_constraints::BoundKind::{Equal, Lower, Upper};
use vlie_inference_constraints::{Bound, BoundSource, Constraint, InferencePolicy, Reduced, Rel};
use vlie_inference_constraints_java::JavaPolicy;
use vlie_salsa::{Db, TestDb};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

use super::{
    RELATIONS, Reduction, array, class, function, of, of_kind, platform, reduce, session,
    workspace, zoo,
};

#[test]
fn a_variable_takes_the_bound_its_side_and_the_relation_name() {
    let db = zoo();
    let db = db.db();
    let (sess, [a], [var]) = session(db);
    let dog = class(db, "Dog");
    for (rel, on_the_left, on_the_right) in [
        (Rel::Subtype, Upper, Lower),
        (Rel::SubtypeUnchecked, Upper, Lower),
        (Rel::Compatible, Upper, Lower),
        (Rel::Equal, Equal, Equal),
    ] {
        assert_eq!(
            reduce(db, &sess, var, rel, dog),
            Reduction::to(&[(a, on_the_left, dog)]),
            "α {rel:?} Dog"
        );
        assert_eq!(
            reduce(db, &sess, dog, rel, var),
            Reduction::to(&[(a, on_the_right, dog)]),
            "Dog {rel:?} α"
        );
    }
}

#[test]
fn a_constraint_between_two_variables_bounds_the_left_one() {
    let db = zoo();
    let db = db.db();
    let (sess, [a, _], [left, right]) = session(db);
    assert_eq!(
        reduce(db, &sess, left, Rel::Subtype, right),
        Reduction::to(&[(a, Upper, right)])
    );
}

#[test]
fn a_bound_carries_the_source_of_its_constraint_with_and_without_the_unchecked_flag() {
    let db = zoo();
    let db = db.db();
    let (sess, [a], [var]) = session(db);
    let dog = class(db, "Dog");
    for source in [BoundSource::ExpectedType, BoundSource::Argument(3)] {
        let constraint = Constraint {
            lhs: of(db, "Box", &[dog]),
            rhs: of(db, "Box", &[var]),
            rel: Rel::Subtype,
            source,
        };
        let (mut plain, mut flagged) = (Reduced::default(), Reduced::default());
        assert!(JavaPolicy.reduce(db, &sess, constraint, &mut plain));
        assert!(JavaPolicy.reduce_with(db, &sess, constraint, &mut flagged, &mut false));
        assert_eq!(plain.bounds, [(a, Bound::equal(dog, source))]);
        assert_eq!(flagged.bounds, plain.bounds);
    }
}

#[test]
fn an_error_type_on_either_side_says_nothing() {
    let db = zoo();
    let db = db.db();
    let (sess, _, [var]) = session(db);
    let error = Type::new_error(db);
    let int = Type::new_primitive(db, PrimitiveType::Int);
    for other in [var, class(db, "Dog"), int, of(db, "Box", &[var])] {
        for rel in RELATIONS {
            for (lhs, rhs) in [(error, other), (other, error)] {
                assert_eq!(
                    reduce(db, &sess, lhs, rel, rhs),
                    Reduction::to(&[]),
                    "{rel:?} {other:?}"
                );
            }
        }
    }
}

#[test]
fn a_type_meets_itself_under_every_relation_without_a_bound() {
    let db = zoo();
    let db = db.db();
    let (sess, _, [var]) = session(db);
    let same = [
        var,
        of(db, "Box", &[var]),
        function(db, &[var], var),
        Type::java_null_type(db),
    ];
    for t in same {
        for rel in RELATIONS {
            assert_eq!(
                reduce(db, &sess, t, rel, t),
                Reduction::to(&[]),
                "{rel:?} {t:?}"
            );
        }
    }
}

#[test]
fn the_null_type_bounds_no_variable_but_a_body_that_never_completes_does() {
    let db = zoo();
    let db = db.db();
    let (sess, [a], [var]) = session(db);
    let literal = Type::new(db, TypeKind::Never, Nullability::Nullable);
    for null in [Type::java_null_type(db), literal] {
        for rhs in [var, of(db, "Box", &[var])] {
            assert_eq!(
                reduce(db, &sess, null, Rel::Compatible, rhs),
                Reduction::to(&[])
            );
        }
    }
    let never = Type::new(db, TypeKind::Never, Nullability::NotNull);
    assert_eq!(
        reduce(db, &sess, never, Rel::Compatible, var),
        Reduction::to(&[(a, Lower, never)])
    );
}

#[test]
fn a_proper_null_converts_to_a_reference_type_and_to_no_primitive() {
    let db = zoo();
    let db = db.db();
    let (sess, [], []) = session(db);
    let null = Type::java_null_type(db);
    let int = Type::new_primitive(db, PrimitiveType::Int);
    for (target, holds) in [
        (class(db, "Dog"), true),
        (array(db, int), true),
        (int, false),
    ] {
        let reduction = reduce(db, &sess, null, Rel::Compatible, target);
        assert_eq!(reduction.holds, holds, "null → {target:?}");
        assert_eq!(reduction.bounds, []);
    }
}

/// JLS 5.1.7.
const WRAPPERS: [(PrimitiveType, &str); 8] = [
    (PrimitiveType::Boolean, "Boolean"),
    (PrimitiveType::Byte, "Byte"),
    (PrimitiveType::Short, "Short"),
    (PrimitiveType::Int, "Integer"),
    (PrimitiveType::Long, "Long"),
    (PrimitiveType::Float, "Float"),
    (PrimitiveType::Double, "Double"),
    (PrimitiveType::Char, "Character"),
];

#[test]
fn a_primitive_meets_a_variable_as_its_wrapper_class() {
    // `‹int → α›` is `‹Integer → α›`, and `‹α → int›` is `‹α = Integer›`.
    let db = zoo();
    let db = db.db();
    let (sess, [a], [var]) = session(db);
    for (primitive, wrapper) in WRAPPERS {
        let (primitive, wrapper) = (Type::new_primitive(db, primitive), class(db, wrapper));
        assert_eq!(
            reduce(db, &sess, primitive, Rel::Compatible, var),
            Reduction::to(&[(a, Lower, wrapper)])
        );
        assert_eq!(
            reduce(db, &sess, var, Rel::Compatible, primitive),
            Reduction::to(&[(a, Equal, wrapper)])
        );
    }
}

#[test]
fn a_boxed_argument_reaches_a_parameterized_supertype_of_its_wrapper() {
    let db = zoo();
    let db = db.db();
    let (sess, [a], [var]) = session(db);
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let comparable = of(db, "Comparable", &[var]);
    assert_eq!(
        reduce(db, &sess, int, Rel::Compatible, comparable),
        Reduction::to(&[(a, Equal, platform(db, class(db, "Integer")))])
    );
    let boxed = of(db, "Box", &[var]);
    assert!(reduce(db, &sess, int, Rel::Compatible, boxed).is_false());
    assert!(reduce(db, &sess, boxed, Rel::Compatible, int).is_false());
}

#[test]
fn a_function_type_bounds_a_variable_only_from_above() {
    // A lambda against a bare variable has no target yet (JLS 18.2.1).
    let db = zoo();
    let db = db.db();
    let (sess, [a], [var]) = session(db);
    let lambda = function(db, &[class(db, "Dog")], class(db, "Cat"));
    for rel in RELATIONS {
        assert_eq!(
            reduce(db, &sess, lambda, rel, var),
            Reduction::to(&[]),
            "{rel:?}"
        );
    }
    assert_eq!(
        reduce(db, &sess, var, Rel::Subtype, lambda),
        Reduction::to(&[(a, Upper, lambda)])
    );
}

#[test]
fn function_types_relate_inputs_backwards_and_results_forwards() {
    let db = zoo();
    let db = db.db();
    let (sess, [a, b], [input, result]) = session(db);
    let (dog, cat) = (class(db, "Dog"), class(db, "Cat"));
    let lambda = function(db, &[input], dog);
    let target = function(db, &[cat], result);
    for rel in [Rel::Compatible, Rel::SubtypeUnchecked, Rel::Subtype] {
        assert_eq!(
            reduce(db, &sess, lambda, rel, target),
            Reduction::to(&[(a, Lower, cat), (b, Lower, dog)]),
            "{rel:?}"
        );
    }
    assert_eq!(
        reduce(db, &sess, lambda, Rel::Equal, target),
        Reduction::to(&[(a, Equal, cat), (b, Equal, dog)])
    );
}

#[test]
fn a_compatible_function_boxes_its_primitive_result() {
    let db = zoo();
    let db = db.db();
    let (sess, [a], [var]) = session(db);
    let int = Type::new_primitive(db, PrimitiveType::Int);
    assert_eq!(
        reduce(
            db,
            &sess,
            function(db, &[], int),
            Rel::Compatible,
            function(db, &[], var)
        ),
        Reduction::to(&[(a, Lower, class(db, "Integer"))])
    );
}

#[test]
fn a_returned_function_bounds_nothing() {
    // The returned lambda is a poly expression with no target yet
    // (JLS 15.12.2.2), and a `void` target says nothing of the body's type.
    let db = workspace("class Dog {} interface Maker<T> { T make(); }");
    let db = db.db();
    let (sess, _, [var]) = session(db);
    let dog = class(db, "Dog");
    let supplier = function(db, &[], function(db, &[], dog));
    for result in [var, of(db, "Maker", &[var]), function(db, &[], var)] {
        assert_eq!(
            reduce(
                db,
                &sess,
                supplier,
                Rel::Compatible,
                function(db, &[], result)
            ),
            Reduction::to(&[])
        );
    }
    let void = function(db, &[dog], Type::new_unit(db));
    let body = function(db, &[dog], var);
    assert_eq!(
        reduce(db, &sess, body, Rel::Compatible, void),
        Reduction::to(&[])
    );
}

/// The function type of a Kotlin function with a receiver.
fn extension<'db>(db: &'db dyn Db, receiver: Type<'db>, ret: Type<'db>) -> Type<'db> {
    of_kind(
        db,
        TypeKind::Function {
            receiver: Some(receiver),
            params: Box::new([]),
            ret,
            suspend: false,
        },
    )
}

#[test]
fn function_types_of_different_arity_never_meet() {
    let db: TestDb = zoo();
    let db = db.db();
    let (sess, [a], [var]) = session(db);
    let dog = class(db, "Dog");
    for rel in RELATIONS {
        for ret in [dog, var] {
            let (none, one) = (function(db, &[], ret), function(db, &[dog], dog));
            assert!(
                reduce(db, &sess, none, rel, one).is_false(),
                "{rel:?} () -> {ret:?}"
            );
        }
    }
    // A receiver is the first input.
    assert_eq!(
        reduce(
            db,
            &sess,
            extension(db, var, dog),
            Rel::Compatible,
            function(db, &[dog], dog)
        ),
        Reduction::to(&[(a, Lower, dog)])
    );
}
