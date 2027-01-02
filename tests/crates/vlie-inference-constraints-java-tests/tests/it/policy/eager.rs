// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! When an invocation's return variable is resolved before it meets its
//! target (JLS 18.5.2.1, javac's `needsEagerInstantiation`).

use vlie_inference_constraints::Bound;
use vlie_inference_constraints_java::{JavaPolicy, needs_eager_resolution};
use vlie_salsa::Db;
use vlie_type_model::{CaptureSite, InferVarId, Nullability, PrimitiveType, Type, TypeArg};

use super::{
    array, capture, class, equal, generic, inner_of, intersection, lower, of, session,
    type_variable, upper, workspace, zoo,
};

/// Whether a variable that `bounds` bound is resolved before it meets
/// `target`.
fn eager<'db>(db: &'db dyn Db, bounds: &[Bound<'db>], target: Type<'db>) -> bool {
    let (mut sess, [a], _) = session(db);
    for bound in bounds {
        sess.push_bound(a, *bound);
    }
    // The first bound is enough for a contradiction to say nothing here.
    sess.incorporate(db, &JavaPolicy);
    needs_eager_resolution(db, &sess, a, target)
}

#[test]
fn a_variable_of_another_session_is_never_resolved() {
    let db = zoo();
    let db = db.db();
    let (sess, _, _) = session::<1>(db);
    let int = Type::new_primitive(db, PrimitiveType::Int);
    assert!(!needs_eager_resolution(db, &sess, InferVarId::new(7), int));
}

#[test]
fn a_primitive_target_resolves_a_variable_any_bound_of_which_unboxes() {
    let db = zoo();
    let db = db.db();
    // Any primitive target will do: whether the types fit is checked later.
    for target in [PrimitiveType::Int, PrimitiveType::Boolean] {
        let target = Type::new_primitive(db, target);
        for name in [
            "Boolean",
            "Byte",
            "Short",
            "Integer",
            "Long",
            "Float",
            "Double",
            "Character",
        ] {
            let wrapper = class(db, name);
            for make in [equal, lower, upper] {
                assert!(eager(db, &[make(wrapper)], target), "{name}");
            }
        }
        let integer = class(db, "Integer");
        for other in [
            class(db, "Number"),
            class(db, "Dog"),
            of(db, "Box", &[integer]),
            array(db, integer),
        ] {
            assert!(!eager(db, &[lower(other)], target), "{other:?}");
        }
        assert!(!eager(db, &[], target));
    }
}

#[test]
fn a_type_bounded_by_a_wrapper_unboxes_as_the_wrapper() {
    // `int x = first(list)` for a `List<? extends Integer>` and a `List<E>`
    // with `E extends Integer` (javac's `Types.unboxedType`).
    let db = workspace("class Box<T> {} class Owner<E extends Integer, F extends E, G> {}");
    let db = db.db();
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let integer = class(db, "Integer");
    for bounded in [
        type_variable(db, "Owner", 0),
        type_variable(db, "Owner", 1),
        capture(db, integer, CaptureSite::Argument(0)),
        intersection(db, &[class(db, "CharSequence"), integer]),
    ] {
        assert!(eager(db, &[equal(bounded)], int), "{bounded:?}");
    }
    assert!(!eager(db, &[equal(type_variable(db, "Owner", 2))], int));
}

#[test]
fn a_wildcard_parameterized_bound_is_captured_before_a_target_without_one() {
    let db = zoo();
    let db = db.db();
    let dog = class(db, "Dog");
    let plain = [class(db, "Object"), of(db, "Box", &[dog]), array(db, dog)];
    let wild = [
        generic(db, "Box", &[TypeArg::Star]),
        generic(db, "Box", &[TypeArg::Covariant(dog)]),
        generic(
            db,
            "Pair",
            &[TypeArg::Invariant(dog), TypeArg::Contravariant(dog)],
        ),
        inner_of(db, TypeArg::Star),
    ];
    for bound in wild {
        for target in plain {
            for make in [equal, lower] {
                assert!(eager(db, &[make(bound)], target), "{bound:?} → {target:?}");
            }
            assert!(
                !eager(db, &[upper(bound)], target),
                "an upper bound decides nothing: {bound:?}"
            );
        }
        for target in wild {
            assert!(
                !eager(db, &[lower(bound)], target),
                "{bound:?} → {target:?}"
            );
        }
    }
    for bound in [
        of(db, "Box", &[dog]),
        array(db, generic(db, "Box", &[TypeArg::Star])),
        inner_of(db, TypeArg::Invariant(dog)),
        of(db, "Box", &[generic(db, "Box", &[TypeArg::Star])]),
    ] {
        assert!(
            !eager(db, &[lower(bound)], class(db, "Object")),
            "{bound:?}"
        );
    }
}

#[test]
fn the_capture_of_a_method_reference_still_counts_as_its_wildcard() {
    // Below Java 26 the return type bounds the variable uncaptured.
    let db = zoo();
    let db = db.db();
    let dog = class(db, "Dog");
    for (site, expected) in [
        (CaptureSite::MethodReference(0), true),
        (CaptureSite::Argument(0), false),
    ] {
        let bound = of(db, "Box", &[capture(db, dog, site)]);
        assert_eq!(
            eager(db, &[lower(bound)], class(db, "Object")),
            expected,
            "{site:?}"
        );
    }
}

#[test]
fn two_parameterizations_of_one_class_are_joined_before_the_target() {
    // `take(pick(arrayListOfString, arrayListOfInteger))`.
    let db = workspace(
        "class Dog {} class Cat {} class Box<T> {} class Crate<U> extends Box<U> {}
         class Owner<E extends Crate<Cat>, F, G extends Box<?>> {}",
    );
    let db = db.db();
    let (dog, cat) = (class(db, "Dog"), class(db, "Cat"));
    let nullable = Type::new(db, dog.kind(db).clone(), Nullability::Nullable);
    let free = type_variable(db, "Owner", 1);
    let dogs = of(db, "Box", &[dog]);
    for (other, expected) in [
        (of(db, "Box", &[cat]), true),
        (of(db, "Crate", &[cat]), true),
        (type_variable(db, "Owner", 0), true),
        (type_variable(db, "Owner", 2), true),
        (of(db, "Box", &[free]), true),
        (of(db, "Crate", &[dog]), false),
        (of(db, "Box", &[nullable]), false),
        (class(db, "Box"), false),
        (cat, false),
    ] {
        for bounds in [[lower(dogs), lower(other)], [lower(other), lower(dogs)]] {
            assert_eq!(
                eager(db, &bounds, class(db, "Object")),
                expected,
                "{bounds:?}"
            );
        }
    }
    let wild = generic(db, "Box", &[TypeArg::Star]);
    assert!(
        !eager(db, &[lower(dogs), lower(of(db, "Box", &[cat]))], wild),
        "a wildcard target takes both"
    );
}

#[test]
fn a_third_lower_bound_is_compared_with_each_of_the_others() {
    let db = zoo();
    let db = db.db();
    let t = |name| lower(class(db, name));
    let boxed = |name| lower(of(db, "Box", &[class(db, name)]));
    let target = class(db, "Object");
    assert!(eager(
        db,
        &[boxed("Dog"), t("Runner"), boxed("Cat")],
        target
    ));
    assert!(!eager(
        db,
        &[boxed("Dog"), t("Runner"), boxed("Dog")],
        target
    ));
}

#[test]
fn a_lower_bound_that_names_a_variable_is_compared_with_none() {
    let db = zoo();
    let db = db.db();
    let (mut sess, [a, _], [_, other]) = session(db);
    let (dog, cat) = (class(db, "Dog"), class(db, "Cat"));
    sess.push_bound(a, lower(of(db, "Pair", &[other, dog])));
    sess.push_bound(a, lower(of(db, "Pair", &[cat, cat])));
    sess.incorporate(db, &JavaPolicy);
    assert!(!needs_eager_resolution(db, &sess, a, class(db, "Object")));
}

#[test]
fn a_bound_that_reaches_the_class_of_the_target_only_raw_converts_first() {
    let db = zoo();
    let db = db.db();
    let dogs = of(db, "Box", &[class(db, "Dog")]);
    let any = generic(db, "Box", &[TypeArg::Star]);
    for name in ["Box", "Crate", "RawBox", "DogBox"] {
        let raw = class(db, name);
        for target in [dogs, any] {
            for make in [equal, lower] {
                assert!(eager(db, &[make(raw)], target), "{name} → {target:?}");
            }
            assert!(!eager(db, &[upper(raw)], target), "{name} → {target:?}");
        }
        for target in [class(db, "Object"), class(db, "Box")] {
            assert!(!eager(db, &[lower(raw)], target), "{name} → {target:?}");
        }
        assert!(
            !eager(db, &[lower(array(db, raw))], array(db, dogs)),
            "an array is no parameterization"
        );
    }
    assert!(!eager(
        db,
        &[lower(of(db, "Crate", &[class(db, "Dog")]))],
        dogs
    ));
}
