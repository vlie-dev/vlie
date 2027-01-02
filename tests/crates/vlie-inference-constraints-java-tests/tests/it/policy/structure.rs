// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reduction of constraints whose types mention a variable within them
//! (JLS 18.2.3, 18.2.4), and the choices Java makes in it.

use vlie_inference_constraints::BoundKind::{Equal, Lower, Upper};
use vlie_inference_constraints::Rel;
use vlie_type_model::{CaptureSite, PrimitiveType, Type, TypeArg};

use super::{
    RELATIONS, Reduction, array, capture, class, generic, inner_of, intersection, of, platform,
    reduce, session, type_variable, workspace, zoo,
};

#[test]
fn a_type_argument_bounds_the_variable_by_the_wildcard_it_meets() {
    let db = zoo();
    let db = db.db();
    let (sess, [a], [var]) = session(db);
    let dog = class(db, "Dog");
    let boxed = |argument| generic(db, "Box", &[argument]);
    for (argument, parameter, kind) in [
        (TypeArg::Invariant(dog), TypeArg::Invariant(var), Equal),
        (TypeArg::Invariant(dog), TypeArg::Covariant(var), Lower),
        (TypeArg::Covariant(dog), TypeArg::Covariant(var), Lower),
        (TypeArg::Invariant(dog), TypeArg::Contravariant(var), Upper),
        (
            TypeArg::Contravariant(dog),
            TypeArg::Contravariant(var),
            Upper,
        ),
        (TypeArg::Invariant(var), TypeArg::Invariant(dog), Equal),
        (TypeArg::Invariant(var), TypeArg::Covariant(dog), Upper),
        (TypeArg::Invariant(var), TypeArg::Contravariant(dog), Lower),
    ] {
        let label = format!("{argument:?} within {parameter:?}");
        for rel in [Rel::Subtype, Rel::SubtypeUnchecked, Rel::Compatible] {
            assert_eq!(
                reduce(
                    db,
                    &sess,
                    boxed(argument.clone()),
                    rel,
                    boxed(parameter.clone())
                ),
                Reduction::to(&[(a, kind, dog)]),
                "{label} under {rel:?}"
            );
        }
    }
    assert_eq!(
        reduce(
            db,
            &sess,
            boxed(TypeArg::Invariant(var)),
            Rel::Subtype,
            boxed(TypeArg::Star)
        ),
        Reduction::to(&[])
    );
}

#[test]
fn equal_arguments_are_both_types_or_one_kind_of_wildcard() {
    // JLS 18.2.4; `?` is `? extends Object` (JLS 4.5.1).
    let db = zoo();
    let db = db.db();
    let (sess, [a], [var]) = session(db);
    let dog = class(db, "Dog");
    let boxed = |argument| generic(db, "Box", &[argument]);
    let object = class(db, "Object").with_nullability_stripped(db);
    for (left, right, expected) in [
        (TypeArg::Invariant(dog), TypeArg::Invariant(var), Some(dog)),
        (TypeArg::Covariant(dog), TypeArg::Covariant(var), Some(dog)),
        (
            TypeArg::Contravariant(dog),
            TypeArg::Contravariant(var),
            Some(dog),
        ),
        (TypeArg::Star, TypeArg::Covariant(var), Some(object)),
        (TypeArg::Star, TypeArg::Invariant(var), None),
        (TypeArg::Star, TypeArg::Contravariant(var), None),
        (TypeArg::Covariant(dog), TypeArg::Invariant(var), None),
        (TypeArg::Covariant(dog), TypeArg::Contravariant(var), None),
    ] {
        for (lhs, rhs) in [(left.clone(), right.clone()), (right, left)] {
            let (lhs, rhs) = (boxed(lhs), boxed(rhs));
            let reduction = reduce(db, &sess, lhs, Rel::Equal, rhs);
            match expected {
                Some(t) => assert_eq!(
                    reduction,
                    Reduction::to(&[(a, Equal, t)]),
                    "{lhs:?} = {rhs:?}"
                ),
                None => assert!(reduction.is_false(), "{lhs:?} = {rhs:?}"),
            }
        }
    }
}

#[test]
fn a_kotlin_class_has_no_declared_variance_in_java() {
    let mut db = vlie_salsa::TestDb::new();
    db.add_java(super::JAVA_LANG);
    db.add_kotlin("class Dog\nclass Producer<out T>\nclass Consumer<in T>");
    db.seal_workspace();
    let db = db.db();
    let (sess, [a], [var]) = session(db);
    let dog = class(db, "Dog");
    for name in ["Producer", "Consumer"] {
        assert_eq!(
            reduce(
                db,
                &sess,
                of(db, name, &[dog]),
                Rel::Subtype,
                of(db, name, &[var])
            ),
            Reduction::to(&[(a, Equal, dog)]),
            "{name}"
        );
    }
}

#[test]
fn a_subclass_reduces_against_its_parameterization_of_the_parameter_class() {
    // `Crate<Dog> <: Box<α>` takes `Crate<Dog>`'s own supertype `Box<Dog>`.
    let db = zoo();
    let db = db.db();
    let (sess, [a], [var]) = session(db);
    let dog = platform(db, class(db, "Dog"));
    let boxed = of(db, "Box", &[var]);
    for lhs in [
        of(db, "Crate", &[dog]),
        of(db, "DogBox", &[class(db, "Cat")]),
    ] {
        assert_eq!(
            reduce(db, &sess, lhs, Rel::Subtype, boxed),
            Reduction::to(&[(a, Equal, dog)])
        );
        assert!(reduce(db, &sess, lhs, Rel::Equal, boxed).is_false());
    }
    for rel in RELATIONS {
        let unrelated = of(db, "Pair", &[dog, dog]);
        assert!(
            reduce(db, &sess, unrelated, rel, boxed).is_false(),
            "{rel:?}"
        );
        assert!(reduce(db, &sess, dog, rel, boxed).is_false(), "{rel:?}");
    }
}

#[test]
fn every_type_argument_and_the_enclosing_type_are_related() {
    let db = zoo();
    let db = db.db();
    let (sess, [a, b], [first, second]) = session(db);
    let (dog, cat) = (class(db, "Dog"), class(db, "Cat"));
    assert_eq!(
        reduce(
            db,
            &sess,
            of(db, "Pair", &[dog, cat]),
            Rel::Subtype,
            of(db, "Pair", &[first, second])
        ),
        Reduction::to(&[(a, Equal, dog), (b, Equal, cat)])
    );
    assert!(
        reduce(
            db,
            &sess,
            of(db, "Pair", &[dog, cat]),
            Rel::Subtype,
            of(db, "Pair", &[first, dog])
        )
        .is_false()
    );
    assert_eq!(
        reduce(
            db,
            &sess,
            inner_of(db, TypeArg::Invariant(dog)),
            Rel::Subtype,
            inner_of(db, TypeArg::Invariant(first))
        ),
        Reduction::to(&[(a, Equal, dog)])
    );
}

#[test]
fn arrays_are_covariant_in_a_reference_element_alone() {
    let db = zoo();
    let db = db.db();
    let (sess, [a], [var]) = session(db);
    let dog = class(db, "Dog");
    let (dogs, vars) = (array(db, dog), array(db, var));
    for (rel, kind) in [
        (Rel::Subtype, Lower),
        (Rel::SubtypeUnchecked, Lower),
        (Rel::Compatible, Lower),
        (Rel::Equal, Equal),
    ] {
        assert_eq!(
            reduce(db, &sess, dogs, rel, vars),
            Reduction::to(&[(a, kind, dog)]),
            "{rel:?}"
        );
        let ints = array(db, Type::new_primitive(db, PrimitiveType::Int));
        assert!(reduce(db, &sess, ints, rel, vars).is_false(), "{rel:?}");
        assert!(reduce(db, &sess, dog, rel, vars).is_false(), "{rel:?}");
    }
    assert_eq!(
        reduce(db, &sess, vars, Rel::Subtype, class(db, "Object")),
        Reduction::to(&[])
    );
    assert!(reduce(db, &sess, vars, Rel::Subtype, dog).is_false());
}

#[test]
fn a_type_variable_reduces_through_the_bound_that_reaches_the_class() {
    let db = workspace(
        "class Dog {} class Box<T> {}
         class Owner<Free, Boxed extends Box<Dog>, Nested extends Boxed> {}",
    );
    let db = db.db();
    let (sess, [a], [var]) = session(db);
    let (dog, boxed) = (platform(db, class(db, "Dog")), of(db, "Box", &[var]));
    for (index, name) in [(1, "Boxed"), (2, "Nested")] {
        let lhs = type_variable(db, "Owner", index);
        assert_eq!(
            reduce(db, &sess, lhs, Rel::Subtype, boxed),
            Reduction::to(&[(a, Equal, dog)]),
            "{name}"
        );
        assert!(
            reduce(db, &sess, lhs, Rel::Equal, boxed).is_false(),
            "{name} equals no class"
        );
        assert!(
            reduce(db, &sess, boxed, Rel::Subtype, lhs).is_false(),
            "no class is below {name}"
        );
    }
    let free = type_variable(db, "Owner", 0);
    assert!(reduce(db, &sess, free, Rel::Subtype, boxed).is_false());
}

#[test]
fn a_capture_and_an_intersection_reduce_through_what_bounds_them() {
    let db = zoo();
    let db = db.db();
    let (sess, [a], [var]) = session(db);
    let dog = class(db, "Dog");
    let (dogs, vars) = (of(db, "Box", &[dog]), of(db, "Box", &[var]));
    let runner = class(db, "Runner");
    let found = Reduction::to(&[(a, Equal, dog)]);
    let captured = capture(db, dogs, CaptureSite::Argument(0));
    assert_eq!(reduce(db, &sess, captured, Rel::Subtype, vars), found);
    let part = intersection(db, &[runner, of(db, "Crate", &[dog])]);
    assert_eq!(reduce(db, &sess, part, Rel::Subtype, vars), found);
    let none = intersection(db, &[runner, class(db, "Swimmer")]);
    assert!(reduce(db, &sess, none, Rel::Subtype, vars).is_false());
    // Above, every part must be met (JLS 18.2.3).
    let (of_runner, of_object) = (
        intersection(db, &[vars, runner]),
        intersection(db, &[vars, class(db, "Object")]),
    );
    assert!(reduce(db, &sess, dogs, Rel::Subtype, of_runner).is_false());
    assert_eq!(reduce(db, &sess, dogs, Rel::Subtype, of_object), found);
}
