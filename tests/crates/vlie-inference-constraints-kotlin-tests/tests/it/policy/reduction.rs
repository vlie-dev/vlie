// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The bounds a constraint reduces to by the shape of its two sides.

use super::{CLASSES, above, below, bounds, constraint, same};
use crate::capture::{Call, Types, kotlin};
use vlie_inference_constraints::Rel;
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

/// `receiver.(params) -> ret`.
fn function<'db>(
    types: Types<'db>,
    receiver: Option<Type<'db>>,
    params: &[Type<'db>],
    ret: Type<'db>,
    suspend: bool,
) -> Type<'db> {
    types.non_null(TypeKind::Function {
        receiver,
        params: params.into(),
        ret,
        suspend,
    })
}

/// `name<args>` for a function class of the standard library.
fn function_class<'db>(types: Types<'db>, name: &str, args: [Type<'db>; 2]) -> Type<'db> {
    let args = Box::new(args.map(TypeArg::Invariant));
    vlie_type_views::kotlin_view::kotlin_class(types.db, types.view, name, args)
        .expect("a function class")
}

const RELATIONS: [Rel; 4] = [
    Rel::Subtype,
    Rel::SubtypeUnchecked,
    Rel::Equal,
    Rel::Compatible,
];

#[test]
fn an_unknown_type_on_either_side_says_nothing() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let t = call.var();
    let unknown = Type::new_error(types.db);
    for known in [types.class("Dog"), call.ty(t), types.nullable(call.ty(t))] {
        for rel in RELATIONS {
            for (lhs, rhs) in [(unknown, known), (known, unknown)] {
                assert_eq!(
                    bounds(&call, types, lhs, rel, rhs),
                    Some(vec![]),
                    "{lhs:?} {rel:?} {rhs:?}"
                );
            }
        }
    }
}

#[test]
fn a_type_relates_to_itself_without_a_bound() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let var = call.var();
    let t = call.ty(var);
    for ty in [t, types.nullable(t), types.bare("Box", t)] {
        for rel in RELATIONS {
            assert_eq!(
                bounds(&call, types, ty, rel, ty),
                Some(vec![]),
                "{ty:?} {rel:?}"
            );
        }
    }
}

#[test]
fn a_variable_takes_the_type_across_from_it_as_its_bound() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let (var, other) = (call.var(), call.var());
    let t = call.ty(var);
    let others = [
        types.class("Dog"),
        types.nullable(types.class("Dog")),
        types.nothing(),
        types.bare("Box", t),
        call.ty(other),
    ];
    for ty in others {
        for rel in RELATIONS {
            let (on_the_left, on_the_right) = match rel {
                Rel::Equal => (same(ty), same(ty)),
                _ => (below(ty), above(ty)),
            };
            assert_eq!(
                bounds(&call, types, t, rel, ty),
                Some(vec![(var, on_the_left)]),
                "T {rel:?} {ty:?}"
            );
            // Between two variables the one on the left takes the bound.
            let expected = if ty == call.ty(other) {
                let bound = match rel {
                    Rel::Equal => same(t),
                    _ => below(t),
                };
                (other, bound)
            } else {
                (var, on_the_right)
            };
            assert_eq!(
                bounds(&call, types, ty, rel, t),
                Some(vec![expected]),
                "{ty:?} {rel:?} T"
            );
        }
    }
}

/// K2 reads a nullable type below `T!` as `(S & Any .. S?)`, so that `T` can
/// still become the non-null type.
#[test]
fn a_platform_variable_takes_both_ends_of_a_type_that_holds_null() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let var = call.var();
    let t = call.ty(var);
    let platform = types.platform(t);
    let dog = types.class("Dog");
    let u = types.parameter("Holder", 0);
    let v = types.parameter("Holder", 1);
    let interval = |lower, upper| {
        let kind = TypeKind::Flexible { lower, upper };
        Type::new(types.db, kind, Nullability::Unknown)
    };
    let cases = [
        (dog, dog),
        (types.nullable(dog), interval(dog, types.nullable(dog))),
        // `U` is bounded by `Any?` and holds null, `V : Any` doesn't.
        (u, interval(types.definitely_non_null(u), u)),
        (v, v),
    ];
    for (ty, expected) in cases {
        assert_eq!(
            bounds(&call, types, ty, Rel::Subtype, platform),
            Some(vec![(var, above(expected))]),
            "{ty:?} <: T!"
        );
        assert_eq!(
            bounds(&call, types, ty, Rel::Equal, platform),
            Some(vec![(var, same(expected))]),
            "{ty:?} = T!"
        );
        assert_eq!(
            bounds(&call, types, platform, Rel::Equal, ty),
            Some(vec![(var, same(expected))]),
            "T! = {ty:?}"
        );
        // From above, the type itself is the bound, and a variable that
        // isn't platform typed takes any type as it is.
        assert_eq!(
            bounds(&call, types, platform, Rel::Subtype, ty),
            Some(vec![(var, below(ty))]),
            "T! <: {ty:?}"
        );
        assert_eq!(
            bounds(&call, types, ty, Rel::Equal, t),
            Some(vec![(var, same(ty))]),
            "{ty:?} = T"
        );
    }
}

#[test]
fn a_flexible_type_is_below_through_its_lower_end_and_above_through_its_upper() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let var = call.var();
    let box_t = types.bare("Box", call.ty(var));
    let (dog, cat) = (types.class("Dog"), types.class("Cat"));
    let ends = types.flexible(types.bare("Box", dog), types.bare("Box", cat));
    assert_eq!(
        bounds(&call, types, ends, Rel::Subtype, box_t),
        Some(vec![(var, same(dog))])
    );
    assert_eq!(
        bounds(&call, types, box_t, Rel::Subtype, ends),
        Some(vec![(var, same(cat))])
    );
}

#[test]
fn a_nullable_type_is_never_below_or_equal_to_a_non_null_class() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let var = call.var();
    let t = call.ty(var);
    let dog = types.class("Dog");
    let (box_t, box_dog) = (types.bare("Box", t), types.bare("Box", dog));
    let (array_t, array_dog) = (types.array(t), types.array(dog));
    // A Java array is covariant in its element.
    for (open, closed, element) in [
        (box_t, box_dog, same(dog)),
        (array_t, array_dog, above(dog)),
    ] {
        let (open_null, open_platform) = (types.nullable(open), types.platform(open));
        let (closed_null, closed_platform) = (types.nullable(closed), types.platform(closed));
        let cases = [
            (closed, Rel::Subtype, open, true),
            (closed, Rel::Subtype, open_null, true),
            (closed_null, Rel::Subtype, open_null, true),
            (closed_null, Rel::Subtype, open, false),
            (closed_null, Rel::SubtypeUnchecked, open, false),
            (closed_null, Rel::Compatible, open, false),
            (closed_null, Rel::Subtype, open_platform, true),
            (closed_platform, Rel::Subtype, open, true),
            (closed_null, Rel::Equal, open_null, true),
            (closed_null, Rel::Equal, open, false),
            (closed, Rel::Equal, open_null, false),
            (closed, Rel::Equal, open_platform, true),
            (closed_platform, Rel::Equal, open_null, true),
        ];
        for (lhs, rel, rhs, holds) in cases {
            let bound = if rel == Rel::Equal {
                same(dog)
            } else {
                element
            };
            let expected = holds.then(|| vec![(var, bound)]);
            assert_eq!(
                bounds(&call, types, lhs, rel, rhs),
                expected,
                "{lhs:?} {rel:?} {rhs:?}"
            );
        }
    }
}

/// The nullability written on a type variable or a capture isn't all that
/// says whether it holds null, so their bounds are asked.
#[test]
fn a_nullable_type_below_a_type_variable_is_decided_by_its_bounds() {
    let source = format!("{CLASSES}\nclass Shelf<E : Box<Dog>?, F : Box<Dog>>");
    let fixture = kotlin(&source);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let var = call.var();
    let dog = types.class("Dog");
    let box_t = types.bare("Box", call.ty(var));
    for (index, name) in [(0, "E"), (1, "F")] {
        let parameter = types.parameter("Shelf", index);
        assert_eq!(
            bounds(&call, types, parameter, Rel::Subtype, types.nullable(box_t)),
            Some(vec![(var, same(dog))]),
            "{name} <: Box<T>?"
        );
        assert_eq!(
            bounds(&call, types, types.nullable(parameter), Rel::Subtype, box_t),
            None,
            "{name}? <: Box<T>"
        );
        // A class is no subtype of a type variable and equal to none.
        for rel in [Rel::Subtype, Rel::Equal] {
            assert_eq!(
                bounds(&call, types, box_t, rel, parameter),
                None,
                "Box<T> {rel:?} {name}"
            );
        }
    }
    let [nullable, non_null] = [0, 1].map(|index| types.parameter("Shelf", index));
    assert_eq!(bounds(&call, types, nullable, Rel::Subtype, box_t), None);
    assert_eq!(
        bounds(&call, types, non_null, Rel::Subtype, box_t),
        Some(vec![(var, same(dog))])
    );
}

/// A type below `A & B` is below both, whatever the order of its parts.
#[test]
fn a_type_below_an_intersection_is_below_every_part() {
    let source = format!(
        "{CLASSES}
         interface Reads<T>
         interface Writes<T>
         class File : Reads<Dog>, Writes<Cat>"
    );
    let fixture = kotlin(&source);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let (first, second) = (call.var(), call.var());
    let (dog, cat) = (types.class("Dog"), types.class("Cat"));
    let reads = types.bare("Reads", call.ty(first));
    let writes = types.bare("Writes", call.ty(second));
    let file = types.class("File");
    assert_eq!(
        bounds(&call, types, file, Rel::Subtype, types.both(reads, writes)),
        Some(vec![(first, same(dog)), (second, same(cat))])
    );
    assert_eq!(
        bounds(&call, types, file, Rel::Subtype, types.both(writes, reads)),
        Some(vec![(second, same(cat)), (first, same(dog))])
    );
    let unrelated = types.both(reads, types.bare("Box", call.ty(second)));
    assert_eq!(bounds(&call, types, file, Rel::Subtype, unrelated), None);
    // No class is an intersection, and no intersection is a class.
    let parts = types.both(reads, writes);
    for (lhs, rhs) in [(file, parts), (parts, file)] {
        assert_eq!(
            bounds(&call, types, lhs, Rel::Equal, rhs),
            Some(vec![]),
            "{lhs:?} = {rhs:?} waits for its variables"
        );
    }
}

/// `E & Any` is below a type exactly where `E` is below it made nullable.
#[test]
fn a_definitely_non_null_type_variable_is_below_what_its_nullable_bound_is() {
    let source = format!("{CLASSES}\nclass Shelf<E : Box<Dog>?>");
    let fixture = kotlin(&source);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let var = call.var();
    let element = types.definitely_non_null(types.parameter("Shelf", 0));
    let box_t = types.bare("Box", call.ty(var));
    let expected = Some(vec![(var, same(types.class("Dog")))]);
    for upper in [box_t, types.nullable(box_t)] {
        assert_eq!(
            bounds(&call, types, element, Rel::Subtype, upper),
            expected,
            "{upper:?}"
        );
    }
    let producer = types.bare("Producer", call.ty(var));
    assert_eq!(
        bounds(&call, types, element, Rel::Subtype, producer),
        None,
        "no bound of `E` is a `Producer`"
    );
}

/// `(A) -> B` is the class `Function1<A, B>`, `suspend (A) -> B` is
/// `SuspendFunction1<A, B>`, and a receiver is the first argument.
#[test]
fn a_function_type_relates_to_a_class_as_its_function_class() {
    let source = format!("{CLASSES}\nclass Callbacks<F : (Dog) -> Cat>");
    let fixture = kotlin(&source);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let (input, output) = (call.var(), call.var());
    let (a, r) = (call.ty(input), call.ty(output));
    let (dog, cat) = (types.class("Dog"), types.class("Cat"));
    let plain = function_class(types, "Function1", [dog, cat]);
    let suspend = function_class(types, "SuspendFunction1", [dog, cat]);
    let found = |lhs, rel, rhs| bounds(&call, types, lhs, rel, rhs);

    // `Function1<in P, out R>` bounds the input from above and the result
    // from below, in both directions of the constraint.
    let from_class = Some(vec![(input, below(dog)), (output, above(cat))]);
    let to_class = Some(vec![(input, above(dog)), (output, below(cat))]);
    let equal = Some(vec![(input, same(dog)), (output, same(cat))]);
    let shapes = [
        function(types, None, &[a], r, false),
        function(types, Some(a), &[], r, false),
    ];
    for shape in shapes {
        assert_eq!(found(plain, Rel::Subtype, shape), from_class, "{shape:?}");
        assert_eq!(found(shape, Rel::Subtype, plain), to_class, "{shape:?}");
        for (lhs, rhs) in [(plain, shape), (shape, plain)] {
            assert_eq!(found(lhs, Rel::Equal, rhs), equal, "{lhs:?} = {rhs:?}");
        }
        for other in [suspend, types.bare("Box", dog)] {
            for (lhs, rhs) in [(other, shape), (shape, other)] {
                assert_eq!(found(lhs, Rel::Subtype, rhs), None, "{lhs:?} <: {rhs:?}");
            }
        }
        // The bound `(Dog) -> Cat` of a type variable is such a class too.
        let callback = types.parameter("Callbacks", 0);
        assert_eq!(
            found(callback, Rel::Subtype, shape),
            from_class,
            "{shape:?}"
        );
        assert_eq!(found(callback, Rel::Equal, shape), None, "{shape:?}");
    }
    let suspended = function(types, None, &[a], r, true);
    assert_eq!(found(suspend, Rel::Subtype, suspended), from_class);
    assert_eq!(found(plain, Rel::Subtype, suspended), None);
    let none = function(types, None, &[], r, false);
    assert_eq!(found(plain, Rel::Subtype, none), None, "no `Function0`");
}

/// A Java array is an `Any` to Kotlin and no other class. It is covariant in
/// its element, as Kotlin reads `T[]` as `Array<(out) T!>!`.
#[test]
fn a_java_array_is_below_any_and_no_other_class() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let var = call.var();
    let array = types.array(call.ty(var));
    let any = types.builtin("Any");
    let cases = [
        (array, any, true),
        (array, types.nullable(any), true),
        (array, types.platform(any), true),
        (types.nullable(array), any, false),
        (types.nullable(array), types.nullable(any), true),
        (types.nullable(array), types.platform(any), true),
        (array, types.class("Dog"), false),
        (array, types.bare("Box", types.class("Dog")), false),
        (any, array, false),
    ];
    for (lhs, rhs, holds) in cases {
        assert_eq!(
            bounds(&call, types, lhs, Rel::Subtype, rhs),
            holds.then(Vec::new),
            "{lhs:?} <: {rhs:?}"
        );
    }
    assert_eq!(bounds(&call, types, array, Rel::Equal, any), None);
    let dogs = types.array(types.class("Dog"));
    assert_eq!(
        bounds(&call, types, dogs, Rel::Subtype, array),
        Some(vec![(var, above(types.class("Dog")))])
    );
}

/// `T & Any` compares as `T` made non-null: below a type where `T` is below
/// that type made nullable, equal to a non-null type where `T` is that type
/// or its nullable form, and never equal to a nullable type.
#[test]
fn a_definitely_non_null_variable_reduces_to_bounds_of_its_variable() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let (var, other) = (call.var(), call.var());
    let non_null = types.definitely_non_null(call.ty(var));
    let (dog, cat) = (types.class("Dog"), types.class("Cat"));
    let nullable_dog = types.nullable(dog);
    let found = |lhs, rel, rhs| bounds(&call, types, lhs, rel, rhs);

    let upper = Some(vec![(var, below(nullable_dog))]);
    assert_eq!(found(non_null, Rel::Subtype, dog), upper);
    assert_eq!(found(non_null, Rel::Subtype, nullable_dog), upper);
    let both_ways = Some(vec![(var, below(nullable_dog)), (var, above(dog))]);
    assert_eq!(found(non_null, Rel::Equal, dog), both_ways);
    assert_eq!(
        found(dog, Rel::Equal, non_null),
        Some(vec![(var, above(dog)), (var, below(nullable_dog))])
    );
    assert_eq!(found(non_null, Rel::Equal, nullable_dog), None);
    assert_eq!(found(nullable_dog, Rel::Equal, non_null), None);
    // `S <: T & Any` also asks `S` to be non-null.
    assert_eq!(
        found(dog, Rel::Subtype, non_null),
        Some(vec![(var, above(dog))])
    );
    assert_eq!(found(nullable_dog, Rel::Subtype, non_null), None);

    // Two such variables relate as the variables do.
    let other_non_null = types.definitely_non_null(call.ty(other));
    assert_eq!(
        found(non_null, Rel::Subtype, other_non_null),
        Some(vec![(var, below(types.nullable(call.ty(other))))])
    );
    for (lower, consistent) in [(dog, true), (cat, false)] {
        let mut call = Call::new(types);
        let (var, other) = (call.var(), call.var());
        let c = constraint(
            types.definitely_non_null(call.ty(var)),
            Rel::Subtype,
            types.definitely_non_null(call.ty(other)),
        );
        assert!(call.session.add_constraint(types.db, &KotlinPolicy, c));
        call.bound(var, [above(lower)]);
        call.bound(other, [same(dog)]);
        assert_eq!(!call.session.inconsistent, consistent, "{lower:?}");
    }
}

/// `A.(B) -> C` and `(A, B) -> C` bound each other's variables part by part,
/// the inputs from above and the result from below, or both equal. A ground
/// first parameter still has to meet the receiver, and a `suspend` function
/// type a `suspend` one.
#[test]
fn a_receiver_reduces_as_the_first_parameter() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let [animal, dog, cat] = ["Animal", "Dog", "Cat"].map(|name| types.class(name));
    // `first`, then `Cat`, as a receiver function type or a plain one.
    let shape = |extension: bool, first, ret, suspend| {
        if extension {
            function(types, Some(first), &[cat], ret, suspend)
        } else {
            function(types, None, &[first, cat], ret, suspend)
        }
    };
    for (ground, open) in [(false, true), (true, false)] {
        for suspend in [false, true] {
            let mut call = Call::new(types);
            let (input, output) = (call.var(), call.var());
            let (a, r) = (call.ty(input), call.ty(output));
            let found = |rel, lhs, rhs| bounds(&call, types, lhs, rel, rhs);
            let lhs = shape(ground, dog, animal, suspend);
            let rhs = shape(open, a, r, suspend);
            assert_eq!(
                found(Rel::Subtype, lhs, rhs),
                Some(vec![(input, below(dog)), (output, above(animal))]),
                "{lhs:?} <: {rhs:?}"
            );
            assert_eq!(
                found(Rel::Equal, lhs, rhs),
                Some(vec![(input, same(dog)), (output, same(animal))]),
                "{lhs:?} = {rhs:?}"
            );
            for rel in [Rel::Subtype, Rel::Equal] {
                assert_eq!(
                    found(
                        rel,
                        shape(true, dog, animal, suspend),
                        function(types, None, &[a, dog], r, suspend)
                    ),
                    None,
                    "the second input isn't the parameter"
                );
                assert_eq!(
                    found(
                        rel,
                        shape(false, dog, animal, suspend),
                        function(types, Some(cat), &[cat], r, suspend)
                    ),
                    None,
                    "the first parameter isn't the receiver"
                );
                assert_eq!(
                    found(rel, lhs, shape(open, a, r, !suspend)),
                    None,
                    "suspend"
                );
                assert_eq!(
                    found(rel, lhs, function(types, None, &[a], r, suspend)),
                    None,
                    "one input less"
                );
            }
        }
    }
}
