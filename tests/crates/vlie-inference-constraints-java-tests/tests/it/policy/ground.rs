// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Constraints between proper types (JLS 18.2.2-18.2.4, 4.10, 5.3).

use vlie_inference_constraints::{InferenceSession, Rel};
use vlie_salsa::Db;
use vlie_type_model::{CaptureSite, Nullability, PrimitiveType, Type, TypeArg};

use super::{
    RELATIONS, Reduction, array, capture, class, function, generic, intersection, of, reduce,
    type_variable, unreadable_variable, view, workspace, zoo,
};

/// Each relation between proper types, strict ones first.
fn relations_that_hold<'db>(db: &'db dyn Db, lhs: Type<'db>, rhs: Type<'db>) -> Vec<Rel> {
    let sess = InferenceSession::new(view(db));
    RELATIONS
        .into_iter()
        .filter(|rel| {
            let reduction = reduce(db, &sess, lhs, *rel, rhs);
            assert!(!reduction.unchecked, "{lhs:?} {rel:?} {rhs:?}");
            assert_eq!(reduction.bounds, [], "a proper pair bounds nothing");
            reduction.holds
        })
        .collect()
}

const ALL_BUT_EQUAL: [Rel; 3] = [Rel::Subtype, Rel::SubtypeUnchecked, Rel::Compatible];

#[test]
fn a_subclass_meets_its_superclass_and_no_other_class() {
    let db = zoo();
    let db = db.db();
    let (animal, dog, cat) = (class(db, "Animal"), class(db, "Dog"), class(db, "Cat"));
    assert_eq!(relations_that_hold(db, dog, animal), ALL_BUT_EQUAL);
    assert_eq!(relations_that_hold(db, animal, dog), []);
    assert_eq!(relations_that_hold(db, dog, cat), []);
    assert_eq!(
        relations_that_hold(
            db,
            of(db, "Crate", &[dog]),
            generic(db, "Box", &[TypeArg::Covariant(animal)])
        ),
        ALL_BUT_EQUAL
    );
}

#[test]
fn nullness_at_no_depth_keeps_two_java_types_apart() {
    let db = zoo();
    let db = db.db();
    let dog = class(db, "Dog");
    let spelled = [
        Nullability::NotNull,
        Nullability::Unknown,
        Nullability::Nullable,
    ]
    .map(|n| Type::new(db, dog.kind(db).clone(), n));
    for a in spelled {
        for b in spelled {
            for (lhs, rhs) in [
                (a, b),
                (array(db, a), array(db, b)),
                (of(db, "Box", &[a]), of(db, "Box", &[b])),
                (
                    of(db, "Box", &[array(db, a)]),
                    of(db, "Box", &[array(db, b)]),
                ),
            ] {
                assert_eq!(
                    relations_that_hold(db, lhs, rhs),
                    RELATIONS,
                    "{lhs:?} and {rhs:?}"
                );
            }
        }
    }
}

#[test]
fn only_compatibility_boxes_unboxes_and_widens() {
    use PrimitiveType::{Boolean, Int, Long};
    let db = zoo();
    let db = db.db();
    let primitive = |p| Type::new_primitive(db, p);
    let compatible = [
        (primitive(Int), class(db, "Integer")),
        (primitive(Int), class(db, "Number")),
        (primitive(Int), class(db, "Object")),
        (class(db, "Integer"), primitive(Int)),
        (class(db, "Integer"), primitive(Long)),
    ];
    for (lhs, rhs) in compatible {
        assert_eq!(
            relations_that_hold(db, lhs, rhs),
            [Rel::Compatible],
            "{lhs:?} and {rhs:?}"
        );
    }
    let incompatible = [
        (primitive(Long), primitive(Int)),
        (primitive(Int), class(db, "Long")),
        (class(db, "Long"), primitive(Int)),
        (primitive(Boolean), class(db, "Integer")),
        (class(db, "Dog"), primitive(Int)),
    ];
    for (lhs, rhs) in incompatible {
        assert_eq!(relations_that_hold(db, lhs, rhs), [], "{lhs:?} and {rhs:?}");
    }
}

#[test]
fn equality_needs_each_type_to_be_a_subtype_of_the_other() {
    let db = zoo();
    let db = db.db();
    let object = TypeArg::Covariant(class(db, "Object"));
    let unbounded = generic(db, "Box", &[TypeArg::Star]);
    assert_eq!(
        relations_that_hold(db, unbounded, generic(db, "Box", &[object])),
        RELATIONS
    );
    let dogs = of(db, "Box", &[class(db, "Dog")]);
    assert_eq!(relations_that_hold(db, dogs, unbounded), ALL_BUT_EQUAL);
    assert_eq!(relations_that_hold(db, unbounded, dogs), []);
}

#[test]
fn a_declared_type_variable_is_a_type_of_its_own() {
    let db = workspace(
        "class Animal {} class Dog extends Animal {} class Box<T> {}
         class Free<A, B> {} class Kennel<D extends Dog> {}",
    );
    let db = db.db();
    let (a, b) = (type_variable(db, "Free", 0), type_variable(db, "Free", 1));
    let of_dog = type_variable(db, "Kennel", 0);
    let (animal, dog) = (class(db, "Animal"), class(db, "Dog"));
    let boxed = |t| of(db, "Box", &[t]);
    for (lhs, rhs, holds) in [
        (of_dog, dog, true),
        (of_dog, animal, true),
        (dog, of_dog, false),
        (a, dog, false),
        (dog, a, false),
        (a, b, false),
        (boxed(a), boxed(b), false),
        (boxed(a), boxed(dog), false),
        (boxed(dog), boxed(of_dog), false),
    ] {
        let expected: &[Rel] = if holds { &ALL_BUT_EQUAL } else { &[] };
        assert_eq!(
            relations_that_hold(db, lhs, rhs),
            expected,
            "{lhs:?} and {rhs:?}"
        );
    }
    let platform = a.with_nullability_stripped(db);
    assert_eq!(
        relations_that_hold(db, boxed(a), boxed(platform)),
        RELATIONS
    );
}

#[test]
fn a_type_variable_whose_bounds_cannot_be_read_contradicts_nothing() {
    let db = zoo();
    let db = db.db();
    let unknown = unreadable_variable(db);
    let int = Type::new_primitive(db, PrimitiveType::Int);
    for other in [class(db, "Dog"), of(db, "Box", &[unknown]), int] {
        assert_eq!(relations_that_hold(db, unknown, other), RELATIONS);
        assert_eq!(relations_that_hold(db, other, unknown), RELATIONS);
    }
}

#[test]
fn a_wildcard_argument_is_contained_by_no_type() {
    // `Box<? extends Dog>` is captured before it meets `Box<Dog>`.
    let db = zoo();
    let db = db.db();
    let (animal, dog) = (class(db, "Animal"), class(db, "Dog"));
    let boxed = |argument| generic(db, "Box", &[argument]);
    for (lhs, rhs, holds) in [
        (TypeArg::Covariant(dog), TypeArg::Invariant(dog), false),
        (
            TypeArg::Star,
            TypeArg::Invariant(class(db, "Object")),
            false,
        ),
        (TypeArg::Covariant(dog), TypeArg::Covariant(animal), true),
        (
            TypeArg::Contravariant(animal),
            TypeArg::Contravariant(dog),
            true,
        ),
        (
            TypeArg::Contravariant(dog),
            TypeArg::Contravariant(animal),
            false,
        ),
        (TypeArg::Invariant(dog), TypeArg::Invariant(animal), false),
    ] {
        let label = format!("{lhs:?} within {rhs:?}");
        let expected: &[Rel] = if holds { &ALL_BUT_EQUAL } else { &[] };
        assert_eq!(
            relations_that_hold(db, boxed(lhs), boxed(rhs)),
            expected,
            "{label}"
        );
    }
}

#[test]
fn a_capture_lies_below_its_upper_bound_and_equals_no_type() {
    let db = zoo();
    let db = db.db();
    let (animal, dog) = (class(db, "Animal"), class(db, "Dog"));
    let first = capture(db, dog, CaptureSite::Argument(0));
    let second = capture(db, dog, CaptureSite::Argument(1));
    assert_eq!(relations_that_hold(db, first, animal), ALL_BUT_EQUAL);
    assert_eq!(relations_that_hold(db, dog, first), []);
    assert_eq!(relations_that_hold(db, first, second), []);
}

#[test]
fn an_intersection_meets_what_one_of_its_parts_does() {
    let db = zoo();
    let db = db.db();
    let (dog, runner) = (class(db, "Dog"), class(db, "Runner"));
    let both = intersection(db, &[dog, runner]);
    assert_eq!(relations_that_hold(db, both, runner), ALL_BUT_EQUAL);
    assert_eq!(relations_that_hold(db, both, class(db, "Swimmer")), []);
    assert_eq!(
        relations_that_hold(db, class(db, "Duck"), both),
        [],
        "a Duck is no Dog"
    );
}

#[test]
fn proper_function_types_of_one_arity_relate_part_by_part_when_compatible() {
    // `(Animal) -> int` serves where `(Dog) -> Integer` is asked for by
    // boxing its result, which strict subtyping doesn't do.
    let db = zoo();
    let db = db.db();
    let sess = InferenceSession::new(view(db));
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let (animal, dog) = (class(db, "Animal"), class(db, "Dog"));
    let wide = function(db, &[animal], int);
    let narrow = function(db, &[dog], class(db, "Integer"));
    assert_eq!(
        reduce(db, &sess, wide, Rel::Compatible, narrow),
        Reduction::to(&[])
    );
    for rel in [Rel::Subtype, Rel::SubtypeUnchecked, Rel::Equal] {
        assert!(reduce(db, &sess, wide, rel, narrow).is_false(), "{rel:?}");
    }
    let of_cat = function(db, &[class(db, "Cat")], int);
    assert!(reduce(db, &sess, of_cat, Rel::Compatible, narrow).is_false());
}
