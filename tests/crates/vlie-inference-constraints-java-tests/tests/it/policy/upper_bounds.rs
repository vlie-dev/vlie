// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What two upper bounds of one variable say of each other (JLS 5.1.10,
//! 18.3.1, javac's `CheckUpperBounds`).

use vlie_inference_constraints::BoundKind::{Equal, Upper};
use vlie_inference_constraints::InferencePolicy;
use vlie_inference_constraints_java::JavaPolicy;
use vlie_salsa::{Db, TestDb};
use vlie_type_model::{CaptureSite, InferVarFlavour, Nullability, Type, TypeArg};

use super::{
    JAVA_LANG, array, bounds_of, capture, class, generic, inner_of, intersection, member_of, of,
    of_kind, platform, session, type_variable, upper, view, workspace, zoo,
};

fn compatible<'db>(db: &'db dyn Db, existing: &[Type<'db>], added: Type<'db>) -> bool {
    JavaPolicy.upper_bounds_compatible(db, view(db), existing, added)
}

#[test]
fn two_classes_bound_a_variable_only_when_one_extends_the_other() {
    let db = workspace(
        "class Animal {} class Dog extends Animal {} class Cat extends Animal {}
         interface Runner {} interface Swimmer {}
         enum Color { RED } record Point() {}
         class Box<T> {} class Crate<U> extends Box<U> {}",
    );
    let db = db.db();
    let t = |name| class(db, name);
    let dogs = |name| of(db, name, &[t("Dog")]);
    for (a, b, expected) in [
        (t("Dog"), t("Animal"), true),
        (t("Dog"), t("Object"), true),
        (t("Dog"), t("Dog"), true),
        (t("Dog"), t("Cat"), false),
        (t("Color"), t("Dog"), false),
        (t("Point"), t("Dog"), false),
        (t("Dog"), t("Runner"), true),
        (t("Runner"), t("Swimmer"), true),
        (dogs("Crate"), dogs("Box"), true),
        (dogs("Crate"), of(db, "Box", &[t("Cat")]), false),
        // The arguments of one class are equal or not by JLS 18.3.1 instead.
        (dogs("Box"), of(db, "Box", &[t("Cat")]), true),
    ] {
        assert_eq!(compatible(db, &[a], b), expected, "{a:?} then {b:?}");
        assert_eq!(compatible(db, &[b], a), expected, "{b:?} then {a:?}");
    }
}

#[test]
fn a_new_class_bound_is_checked_against_every_earlier_one() {
    let db = zoo();
    let db = db.db();
    let t = |name| class(db, name);
    assert!(compatible(db, &[], t("Dog")));
    assert!(compatible(
        db,
        &[t("Object"), t("Runner"), t("Animal")],
        t("Dog")
    ));
    for existing in [
        [t("Runner"), t("Animal"), t("Cat")],
        [t("Cat"), t("Runner"), t("Animal")],
    ] {
        assert!(!compatible(db, &existing, t("Dog")), "{existing:?}");
    }
}

#[test]
fn a_bound_that_is_no_class_type_decides_nothing() {
    let db = workspace("class Dog {} class Box<T> {} class Owner<E> {}");
    let db = db.db();
    let dog = class(db, "Dog");
    for other in [
        type_variable(db, "Owner", 0),
        array(db, dog),
        intersection(db, &[dog, class(db, "Comparable")]),
    ] {
        assert!(compatible(db, &[other], dog), "{other:?} then Dog");
        assert!(compatible(db, &[dog], other), "Dog then {other:?}");
    }
}

#[test]
fn nullness_at_no_depth_makes_two_classes_incompatible() {
    let db = zoo();
    let db = db.db();
    let dog = class(db, "Dog");
    let nullable = Type::new(db, dog.kind(db).clone(), Nullability::Nullable);
    let (crate_of_dog, box_of_dog) = (of(db, "Crate", &[dog]), of(db, "Box", &[nullable]));
    assert!(compatible(db, &[crate_of_dog], box_of_dog));
    assert!(compatible(db, &[box_of_dog], crate_of_dog));
}

#[test]
fn a_kotlin_object_is_a_class_to_java() {
    let mut db = TestDb::new();
    db.add_java(JAVA_LANG);
    db.add_java("class Dog {}");
    db.add_kotlin(
        "object Registry\n@JvmInline value class Name(val s: String)\ninterface Runner\n\
         class Host { companion object }",
    );
    db.seal_workspace();
    let db = db.db();
    let dog = class(db, "Dog");
    for name in ["Registry", "Name", "Host"] {
        assert!(!compatible(db, &[dog], class(db, name)), "{name}");
    }
    let companion = of_kind(db, member_of(db, "Host", "Companion"));
    assert!(!compatible(db, &[dog], companion));
    assert!(compatible(db, &[dog], class(db, "Runner")));
}

#[test]
fn incompatible_classes_contradict_the_variable_they_bound() {
    let db = zoo();
    let db = db.db();
    let (mut sess, [a], _) = session(db);
    sess.push_bound(a, upper(class(db, "Dog")));
    sess.push_bound(a, upper(class(db, "Cat")));
    sess.incorporate(db, &JavaPolicy);
    assert!(sess.inconsistent);
}

/// The equalities `a` and `b` imply, which are the same the other way round.
fn implied<'db>(db: &'db dyn Db, a: Type<'db>, b: Type<'db>) -> Vec<(Type<'db>, Type<'db>)> {
    let pairs = JavaPolicy.upper_bounds_imply(db, view(db), a, b);
    let turned: Vec<_> = JavaPolicy
        .upper_bounds_imply(db, view(db), b, a)
        .into_iter()
        .map(|(y, x)| (x, y))
        .collect();
    assert_eq!(turned, pairs, "{a:?} and {b:?} in either order");
    pairs
}

#[test]
fn two_parameterizations_of_one_class_equate_their_arguments() {
    let db = zoo();
    let db = db.db();
    let (_, _, [v, w]) = session(db);
    let (dog, cat) = (class(db, "Dog"), class(db, "Cat"));
    assert_eq!(
        implied(db, of(db, "Box", &[dog]), of(db, "Box", &[v])),
        [(dog, v)]
    );
    assert_eq!(
        implied(db, of(db, "Pair", &[dog, v]), of(db, "Pair", &[w, cat])),
        [(dog, w), (v, cat)]
    );
    assert_eq!(
        implied(db, of(db, "Pair", &[dog, cat]), of(db, "Pair", &[dog, v])),
        [(cat, v)],
        "an argument both give says nothing"
    );
}

#[test]
fn a_subclass_equates_arguments_through_the_class_both_reach() {
    let db = zoo();
    let db = db.db();
    let (_, _, [v]) = session(db);
    let dog = platform(db, class(db, "Dog"));
    let boxed = of(db, "Box", &[v]);
    for below in [
        of(db, "Crate", &[dog]),
        of(db, "DogBox", &[class(db, "Cat")]),
    ] {
        assert_eq!(implied(db, below, boxed), [(dog, v)]);
    }
}

#[test]
fn only_the_least_common_classes_are_compared() {
    // `Left` and `Right` share `Middle`, and above it `Top`, which would only
    // repeat the equality.
    let db = workspace(
        "class Dog {} interface Top<T> {} interface Middle<T> extends Top<T> {}
         interface Other<T> {}
         interface Left<T> extends Middle<T>, Other<T>, Top<T> {}
         interface Right<T> extends Other<T>, Middle<T> {}",
    );
    let db = db.db();
    let (_, _, [v]) = session(db);
    let dog = platform(db, class(db, "Dog"));
    assert_eq!(
        implied(db, of(db, "Left", &[dog]), of(db, "Right", &[v])),
        [(dog, v); 2],
        "one equality through `Middle`, one through `Other`"
    );
    assert_eq!(
        implied(db, of(db, "Middle", &[dog]), of(db, "Left", &[v])),
        [(dog, v)]
    );
    assert_eq!(
        implied(db, of(db, "Top", &[v]), of(db, "Right", &[dog])),
        [(v, dog)]
    );
}

#[test]
fn a_wildcard_a_raw_type_and_an_unrelated_class_imply_nothing() {
    let db = zoo();
    let db = db.db();
    let (_, _, [v]) = session(db);
    let dog = class(db, "Dog");
    let boxed = of(db, "Box", &[v]);
    for other in [
        generic(db, "Box", &[TypeArg::Covariant(dog)]),
        generic(db, "Box", &[TypeArg::Star]),
        class(db, "Box"),
        class(db, "RawBox"),
        of(db, "Pair", &[dog, dog]),
        dog,
        array(db, of(db, "Box", &[dog])),
        v,
    ] {
        assert_eq!(implied(db, other, boxed), [], "{other:?}");
    }
    let arrays = (array(db, of(db, "Box", &[dog])), array(db, boxed));
    assert_eq!(implied(db, arrays.0, arrays.1), []);
}

#[test]
fn an_enclosing_class_equates_its_arguments_too() {
    // javac compares `allparams`, those of `Outer<Dog>.Inner`'s outer class
    // included.
    let db = zoo();
    let db = db.db();
    let (_, _, [v]) = session(db);
    let dog = class(db, "Dog");
    let inner = |t| inner_of(db, TypeArg::Invariant(t));
    assert_eq!(implied(db, inner(dog), inner(v)), [(dog, v)]);
    assert_eq!(
        implied(db, inner_of(db, TypeArg::Star), inner(v)),
        [],
        "a wildcard is no type"
    );
}

#[test]
fn a_type_variable_a_capture_and_an_intersection_reach_what_bounds_them() {
    // `<V, R extends Box<V>> R make()` returned as an `E extends Crate<Dog>`.
    let db = workspace(
        "class Dog {} interface Runner {} class Box<T> {} class Crate<U> extends Box<U> {}
         class Owner<E extends Crate<Dog>, F extends E, Free> {}",
    );
    let db = db.db();
    let (_, _, [v]) = session(db);
    let dog = platform(db, class(db, "Dog"));
    let (boxed, crate_of_dog) = (of(db, "Box", &[v]), of(db, "Crate", &[dog]));
    for bounded in [
        type_variable(db, "Owner", 0),
        type_variable(db, "Owner", 1),
        capture(db, crate_of_dog, CaptureSite::Argument(0)),
        intersection(db, &[class(db, "Runner"), crate_of_dog]),
    ] {
        assert_eq!(implied(db, bounded, boxed), [(dog, v)], "{bounded:?}");
    }
    assert_eq!(implied(db, type_variable(db, "Owner", 2), boxed), []);
}

#[test]
fn a_class_two_parts_of_an_intersection_reach_is_compared_once() {
    let db = zoo();
    let db = db.db();
    let (_, _, [v]) = session(db);
    let dog = platform(db, class(db, "Dog"));
    let twice = intersection(
        db,
        &[
            of(db, "Crate", &[dog]),
            of(db, "DogBox", &[class(db, "Cat")]),
        ],
    );
    assert_eq!(implied(db, twice, of(db, "Box", &[v])), [(dog, v)]);
}

#[test]
fn incorporation_equates_what_two_upper_bounds_imply() {
    let db = zoo();
    let db = db.db();
    let (mut sess, [result, a], [_, var]) = session(db);
    let dog = class(db, "Dog");
    sess.push_bound(result, upper(of(db, "Box", &[var])));
    sess.push_bound(result, upper(of(db, "Crate", &[dog])));
    sess.incorporate(db, &JavaPolicy);
    assert!(!sess.inconsistent);
    assert_eq!(bounds_of(&sess, a), [(Equal, dog)]);

    let cats = sess.new_var(InferVarFlavour::Invocation);
    for name in ["Dog", "Cat"] {
        sess.push_bound(cats, upper(of(db, "Box", &[class(db, name)])));
    }
    sess.incorporate(db, &JavaPolicy);
    assert!(sess.inconsistent, "one `Box` holds no Dog and Cat alike");
    assert_eq!(
        bounds_of(&sess, cats)
            .iter()
            .filter(|b| b.0 == Upper)
            .count(),
        2
    );
}
