// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `@kotlin.internal.OnlyInputTypes`: the type of the variable has to be one
//! that the call gives it, not a supertype of several.

use super::{above, below};
use crate::capture::{Call, Types, declared, kotlin};
use vlie_inference_constraints::bounds::Bound;
use vlie_inference_constraints::{InferencePolicy, Resolution, StepSet};
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_type_model::{IntegerConstant, Type, TypeKind};

const CLASSES: &str = "
    interface Animal
    interface Marker
    class Cat : Animal
    class Dog : Animal
    class Box<T>
    class Holder<U, V>
";

/// What a variable with `bounds` is, or `None` when its bounds have no
/// solution.
fn resolve<'db>(types: Types<'db>, only_input: bool, bounds: &[Bound<'db>]) -> Option<Type<'db>> {
    let mut call = Call::new(types);
    let var = call.var();
    if only_input {
        call.session.mark_only_input_types(var);
    }
    for bound in bounds {
        call.bound(var, [*bound]);
    }
    let state = call.session.var(var).expect("a variable of the session");
    match KotlinPolicy.resolve(types.db, &call.session, state, StepSet::All) {
        Resolution::Solved(ty) => Some(ty),
        Resolution::Failed => None,
        Resolution::NoBound => panic!("{bounds:?} decide nothing"),
    }
}

/// Asserts what each list of bounds gives an annotated variable: its type
/// without the annotation when `accepted`, and nothing otherwise.
fn assert_accepted<'db>(types: Types<'db>, cases: &[(&[Bound<'db>], Type<'db>, bool)]) {
    for (bounds, ty, accepted) in cases {
        assert_eq!(resolve(types, false, bounds), Some(*ty), "{bounds:?}");
        assert_eq!(
            resolve(types, true, bounds),
            accepted.then_some(*ty),
            "{bounds:?}"
        );
    }
}

#[test]
fn a_common_supertype_is_accepted_only_when_an_argument_has_it() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let [animal, cat, dog] = ["Animal", "Cat", "Dog"].map(|name| types.class(name));
    let marker = types.class("Marker");
    let any = types.any_nullable();
    assert_accepted(
        types,
        &[
            (&[above(cat), above(dog)], animal, false),
            (&[above(animal), above(dog)], animal, true),
            (&[above(cat)], cat, true),
            // A smart cast gives several types at once, each one an input.
            (
                &[above(cat), above(types.both(animal, marker))],
                animal,
                true,
            ),
            (&[above(cat), above(types.both(dog, marker))], animal, false),
            // The target of the call is an input, `Any?` and the bounds of
            // the declaration aren't.
            (&[above(cat), above(dog), below(animal)], animal, true),
            (&[above(cat), above(dog), below(any)], animal, false),
            (&[above(cat), above(dog), declared(animal)], animal, false),
        ],
    );
}

#[test]
fn null_and_a_flexible_type_do_not_make_another_type_of_an_input() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let [animal, cat, dog] = ["Animal", "Cat", "Dog"].map(|name| types.class(name));
    let animal_null = types.nullable(animal);
    let null = Type::null_type(types.db);
    let flexible = types.flexible(animal, animal_null);
    assert_accepted(
        types,
        &[
            (&[above(animal), above(null)], animal_null, true),
            (
                &[above(animal), above(types.nullable(dog))],
                animal_null,
                true,
            ),
            (&[above(flexible), above(dog)], animal_null, true),
            (
                &[above(types.nullable(cat)), above(dog)],
                animal_null,
                false,
            ),
            (&[above(cat), above(dog), below(flexible)], animal, true),
        ],
    );
}

/// The value of a captured `out Animal` is an `Animal`, so `Animal` is the
/// type such an argument gives.
#[test]
fn a_captured_argument_gives_its_bound_as_an_input() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let [animal, dog] = ["Animal", "Dog"].map(|name| types.class(name));
    let owner = types.id("Box");
    let out_animal = types.capture(owner, 0, animal, None);
    let in_animal = types.capture(owner, 0, types.any_nullable(), Some(animal));
    assert_accepted(
        types,
        &[
            (&[above(out_animal), above(dog)], animal, true),
            (
                &[above(types.class("Cat")), above(dog), below(in_animal)],
                animal,
                true,
            ),
        ],
    );
}

/// Two type parameters are two types, though neither has a bound of its own.
#[test]
fn a_type_parameter_is_the_input_of_itself_alone() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let [u, v] = [0, 1].map(|index| types.parameter("Holder", index));
    let any = types.any_nullable();
    assert_accepted(
        types,
        &[
            (&[above(u)], u, true),
            (&[above(u), above(v)], any, false),
            (&[above(u), above(any)], any, true),
        ],
    );
}

/// `Nothing` is below every input, an untyped constant has no type yet, and
/// without an input there is nothing to compare with.
#[test]
fn a_type_without_an_input_to_compare_is_accepted() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let dog = types.class("Dog");
    let null = Type::null_type(types.db);
    let any = types.any_nullable();
    let one = types.non_null(TypeKind::IntegerLiteral(IntegerConstant {
        value: Some(1),
        unsigned: false,
    }));
    assert_accepted(
        types,
        &[
            (&[above(types.nothing())], types.nothing(), true),
            (&[above(null), declared(types.nullable(dog))], null, true),
            (&[above(one)], one, true),
            (&[declared(dog)], dog, true),
            (&[above(null), below(any)], any, true),
        ],
    );
}
