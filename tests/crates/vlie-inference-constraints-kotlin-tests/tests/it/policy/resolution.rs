// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type a variable gets from its bounds: which kind of bound decides, and
//! what several bounds of a kind make together.

use super::{CLASSES, above, below, resolved, same};
use crate::capture::{Call, Types, declared, kotlin};
use vlie_inference_constraints::StepSet;
use vlie_inference_constraints::bounds::{Bound, BoundSource};
use vlie_type_model::{
    CaptureSite, InferVarId, IntegerConstant, PrimitiveType, Type, TypeArg, TypeKind,
};

/// What a variable with `bounds` is after the steps up to `steps`.
fn resolve_step<'db>(
    types: Types<'db>,
    bounds: &[Bound<'db>],
    steps: StepSet,
) -> Option<Type<'db>> {
    let mut call = Call::new(types);
    let var = call.var();
    for bound in bounds {
        call.bound(var, [*bound]);
    }
    resolved(&call, types, var, steps)
}

/// What a variable with `bounds` is.
fn resolve<'db>(types: Types<'db>, bounds: &[Bound<'db>]) -> Type<'db> {
    resolve_step(types, bounds, StepSet::All).expect("bounds that decide")
}

fn constant(types: Types<'_>, value: i64) -> Type<'_> {
    types.non_null(TypeKind::IntegerLiteral(IntegerConstant {
        value: Some(value),
        unsigned: false,
    }))
}

fn null(types: Types<'_>) -> Type<'_> {
    Type::null_type(types.db)
}

#[test]
fn each_step_admits_one_more_kind_of_bound() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (animal, dog) = (types.class("Animal"), types.class("Dog"));
    let cases: [(&[Bound<'_>], [Option<Type<'_>>; 3]); 6] = [
        (&[], [None, None, None]),
        (&[same(dog)], [Some(dog); 3]),
        (&[above(dog)], [None, Some(dog), Some(dog)]),
        (&[below(dog)], [None, None, Some(dog)]),
        (&[below(animal), above(dog)], [None, Some(dog), Some(dog)]),
        (
            &[above(dog), same(animal), below(animal)],
            [Some(animal); 3],
        ),
    ];
    for (bounds, expected) in cases {
        let steps = [StepSet::Eq, StepSet::EqLower, StepSet::All];
        for (step, expected) in steps.into_iter().zip(expected) {
            assert_eq!(
                resolve_step(types, bounds, step),
                expected,
                "{bounds:?} at {step:?}"
            );
        }
    }
}

/// An untyped constant and a flexible type are the vaguer equalities.
#[test]
fn the_most_definite_equality_decides() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let int = vlie_type_views::kotlin_view::value_type(types.db, types.view, PrimitiveType::Int);
    let one = constant(types, 1);
    let flexible = types.flexible(int, types.nullable(int));
    let cases: [(&[Type<'_>], Type<'_>); 6] = [
        (&[one, int], int),
        (&[flexible, int], int),
        (&[flexible, one], one),
        (&[flexible], types.nullable(int)),
        (&[one], one),
        (&[int, one, flexible], int),
    ];
    for (equalities, expected) in cases {
        let bounds: Vec<_> = equalities.iter().map(|ty| same(*ty)).collect();
        assert_eq!(resolve(types, &bounds), expected, "{equalities:?}");
    }
}

/// A bound that names an open variable decides only where no proper bound of
/// its kind does.
#[test]
fn a_proper_bound_goes_before_one_that_names_a_variable() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let dog = types.class("Dog");
    let box_dog = types.bare("Box", dog);
    for bound in [above, below, same] {
        let mut call = Call::new(types);
        let (var, other) = (call.var(), call.var());
        let open = types.bare("Box", call.ty(other));
        call.session.push_bound(var, bound(open));
        let found = |call: &Call<'_>| {
            let state = call.session.var(var).expect("a variable of the session");
            state.bounds.all().count()
        };
        call.bound(var, []);
        assert_eq!(found(&call), 1);
        assert_eq!(resolved(&call, types, var, StepSet::All), Some(open));
        call.bound(var, [bound(box_dog)]);
        assert_eq!(resolved(&call, types, var, StepSet::All), Some(box_dog));
    }
}

/// `null` makes the common supertype nullable, a Java `void` and a primitive
/// included, and leaves an untyped constant until it has settled.
#[test]
fn several_lower_bounds_give_their_common_supertype() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (animal, dog, cat) = (
        types.class("Animal"),
        types.class("Dog"),
        types.class("Cat"),
    );
    let u = types.parameter("Holder", 0);
    let primitive = types.non_null(TypeKind::Primitive(PrimitiveType::Int));
    let int = vlie_type_views::kotlin_view::value_type(types.db, types.view, PrimitiveType::Int);
    let void = Type::new_unit(types.db);
    let one = constant(types, 1);
    let cases: [(&[Type<'_>], Type<'_>); 11] = [
        (&[dog, cat], animal),
        (&[cat, dog], animal),
        (&[dog, types.nothing()], dog),
        (&[dog, null(types)], types.nullable(dog)),
        (&[null(types), dog, cat], types.nullable(animal)),
        (&[types.nullable(dog), cat], types.nullable(animal)),
        (&[u, null(types)], types.nullable(u)),
        (&[primitive, null(types)], types.nullable(int)),
        (&[void, null(types)], types.nullable(types.builtin("Unit"))),
        (&[void], void),
        (&[one, null(types)], one),
    ];
    for (lowers, expected) in cases {
        let bounds: Vec<_> = lowers.iter().map(|ty| above(*ty)).collect();
        assert_eq!(resolve(types, &bounds), expected, "{lowers:?}");
    }
}

/// K2 takes the lower bounds wherever the variable stands in the result of
/// the call: a contravariant position doesn't widen it to its upper bound.
#[test]
fn a_lower_bound_decides_in_every_position_of_the_result() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (animal, cat) = (types.class("Animal"), types.class("Cat"));
    let unit = Type::new_unit(types.db);
    let receiver = |ty| {
        types.non_null(TypeKind::Function {
            receiver: Some(ty),
            params: Box::new([]),
            ret: unit,
            suspend: false,
        })
    };
    type Shape<'a, 'db> = &'a dyn Fn(Type<'db>) -> Type<'db>;
    let shapes: [(Shape<'_, '_>, &str); 13] = [
        (&|t| t, "T"),
        (&|t| types.bare("Producer", t), "Producer<T>"),
        (&|t| types.bare("Consumer", t), "Consumer<T>"),
        (&|t| types.bare("Box", t), "Box<T>"),
        (&|t| types.in_("Box", t), "Box<in T>"),
        (&|t| types.array(t), "Array<T>"),
        (&|t| types.function(t, unit), "(T) -> Unit"),
        (&receiver, "T.() -> Unit"),
        (&|t| types.function(t, t), "(T) -> T"),
        (
            &|t| types.bare("Producer", types.bare("Consumer", t)),
            "Producer<Consumer<T>>",
        ),
        (
            &|t| types.bare("Consumer", types.bare("Consumer", t)),
            "Consumer<Consumer<T>>",
        ),
        (
            &|t| {
                let args = ["Producer", "Consumer"].map(|name| types.bare(name, t));
                types.applied(types.id("Pair"), args.map(TypeArg::Invariant))
            },
            "Pair<Producer<T>, Consumer<T>>",
        ),
        (&|_| unit, "Unit"),
    ];
    for (shape, name) in shapes {
        for upper in [below(animal), declared(animal)] {
            let mut call = Call::new(types);
            let var = call.var();
            let result = shape(call.ty(var));
            call.session.set_return_type(result);
            call.bound(var, [above(cat), upper]);
            assert_eq!(call.solve(var), Some(cat), "{name}, {upper:?}");
            assert!(!call.session.inconsistent, "{name}, {upper:?}");
        }
    }
}

/// A variable that the result names through another one, or through the type
/// another one was fixed to, takes its lower bound too.
#[test]
fn a_lower_bound_decides_for_a_variable_the_result_reaches_through_another() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (animal, cat) = (types.class("Animal"), types.class("Cat"));
    for fixed in [false, true] {
        let mut call = Call::new(types);
        let (result, var) = (call.var(), call.var());
        let consumer = types.bare("Consumer", call.ty(var));
        call.session.set_return_type(call.ty(result));
        call.bound(var, [above(cat), below(animal)]);
        if fixed {
            let policy = &vlie_inference_constraints_kotlin::KotlinPolicy;
            call.session.fix(types.db, policy, result, consumer);
        } else {
            call.bound(result, [above(consumer)]);
        }
        assert_eq!(call.solve(var), Some(cat), "fixed: {fixed}");
        assert_eq!(
            call.solve(result)
                .map(|ty| call.session.substitute(types.db, ty)),
            Some(types.bare("Consumer", cat)),
            "fixed: {fixed}"
        );
    }
}

/// `val s: String? = id(null)` is `id<String?>(null)`: `Nothing?` is the last
/// choice where the call gives an upper bound that takes null. The bounds a
/// declaration writes are no such information.
#[test]
fn a_lone_null_yields_to_an_upper_bound_of_the_call() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (animal, dog) = (types.class("Animal"), types.class("Dog"));
    let (animal_null, dog_null) = (types.nullable(animal), types.nullable(dog));
    let null = null(types);
    let upper = |ty, source| Bound::upper(ty, source);
    let cases: [(&[Bound<'_>], Type<'_>); 13] = [
        (&[], null),
        (&[below(dog_null)], dog_null),
        (&[upper(dog_null, BoundSource::ExpectedType)], dog_null),
        (&[upper(dog_null, BoundSource::Incorporated)], dog_null),
        (&[below(types.platform(dog))], types.platform(dog)),
        (&[below(types.any_nullable())], types.any_nullable()),
        (&[declared(dog_null)], null),
        (
            &[upper(dog_null, BoundSource::IncorporatedFromDeclaredBound)],
            null,
        ),
        // Once the call says something, the declared bounds count as well.
        (&[declared(dog_null), below(animal_null)], dog_null),
        // An upper bound that takes no null, or nothing else, is no better.
        (&[below(dog)], null),
        (&[declared(dog), below(animal_null)], null),
        (&[below(null)], null),
        (&[above(types.nothing()), below(dog_null)], dog_null),
    ];
    for (uppers, expected) in cases {
        let bounds = [&[above(null)], uppers].concat();
        assert_eq!(resolve(types, &bounds), expected, "{uppers:?}");
    }
    // Another lower bound says more than an upper one.
    let bounds = [above(null), above(dog), below(animal_null)];
    assert_eq!(resolve(types, &bounds), dog_null);
    // Without `null`, `Nothing` is a type like any other.
    for upper in [below(dog), below(dog_null), declared(dog)] {
        assert_eq!(
            resolve(types, &[above(types.nothing()), upper]),
            types.nothing(),
            "{upper:?}"
        );
    }
    // The upper bounds wait for their step.
    let bounds = [above(null), below(dog_null)];
    assert_eq!(resolve_step(types, &bounds, StepSet::EqLower), None);
}

/// An upper bound that still names a variable says nothing yet.
#[test]
fn a_lone_null_does_not_yield_to_an_open_upper_bound() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    for reified in [false, true] {
        let mut call = Call::new(types);
        let (var, other) = (call.var(), call.var());
        if reified {
            call.session.mark_reified(var);
        }
        let open = types.nullable(types.bare("Box", call.ty(other)));
        call.bound(var, [above(null(types)), below(open)]);
        assert_eq!(
            resolved(&call, types, var, StepSet::All),
            Some(null(types)),
            "reified: {reified}"
        );
    }
}

/// A reified parameter is a class at run time, which `Nothing` isn't, so any
/// upper bound that holds goes before it, a declared one too.
#[test]
fn a_reified_variable_is_nothing_only_without_an_upper_bound() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let dog = types.class("Dog");
    let dog_null = types.nullable(dog);
    let (null, nothing) = (null(types), types.nothing());
    let cases: [(Type<'_>, &[Bound<'_>], Type<'_>); 9] = [
        (nothing, &[], nothing),
        (null, &[], null),
        (nothing, &[below(dog)], dog),
        (nothing, &[declared(dog)], dog),
        (null, &[below(dog_null)], dog_null),
        (null, &[declared(dog_null)], dog_null),
        (null, &[declared(dog)], null),
        (nothing, &[below(nothing)], nothing),
        (types.class("Dog"), &[below(types.class("Animal"))], dog),
    ];
    for (lower, uppers, expected) in cases {
        let mut call = Call::new(types);
        let var = call.var();
        call.session.mark_reified(var);
        call.bound(var, [above(lower)]);
        for upper in uppers {
            call.bound(var, [*upper]);
        }
        assert_eq!(
            resolved(&call, types, var, StepSet::All),
            Some(expected),
            "{lower:?} with {uppers:?}"
        );
    }
}

/// `(Dog..Dog?)` stands for both of its ends. The nullable one is what a call
/// takes, until an upper bound refuses null and another argument shows that
/// the variable is meant without it.
#[test]
fn a_flexible_lower_bound_gives_its_non_null_end_when_the_bounds_ask_for_it() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (animal, dog, cat) = (
        types.class("Animal"),
        types.class("Dog"),
        types.class("Cat"),
    );
    let any = types.builtin("Any");
    let flexible = types.flexible(dog, types.nullable(dog));
    let (dog_null, animal_null) = (types.nullable(dog), types.nullable(animal));
    let long = vlie_type_views::kotlin_view::value_type(types.db, types.view, PrimitiveType::Long);
    let flexible_long = types.flexible(long, types.nullable(long));
    let u = types.parameter("Holder", 0);
    let v = types.parameter("Holder", 1);
    let cases: [(&[Type<'_>], Type<'_>, Type<'_>); 9] = [
        (&[flexible, cat], any, animal),
        (&[cat, flexible], any, animal),
        (&[flexible, cat], animal, animal),
        // Null is fine for the upper bound.
        (&[flexible, cat], types.any_nullable(), animal_null),
        (&[flexible], any, dog_null),
        // None of these shows that the variable holds no null.
        (&[flexible, types.nullable(cat)], any, animal_null),
        (&[flexible, types.nothing()], any, dog_null),
        (
            &[flexible_long, constant(types, 1)],
            any,
            types.nullable(long),
        ),
        // Neither end is below `Cat`, so the whole interval is reported.
        (&[flexible, dog], cat, dog_null),
    ];
    for (lowers, upper, expected) in cases {
        let mut bounds: Vec<_> = lowers.iter().map(|ty| above(*ty)).collect();
        bounds.push(below(upper));
        assert_eq!(resolve(types, &bounds), expected, "{lowers:?} <: {upper:?}");
    }
    // A type parameter shows it where its bounds do.
    for (parameter, expected) in [(v, any), (u, types.any_nullable())] {
        let bounds = [above(flexible), above(parameter), below(any)];
        assert_eq!(resolve(types, &bounds), expected, "{parameter:?}");
    }
    // An unresolved part may not decide for the non-null end.
    let unknown = types.bare("Box", Type::new_error(types.db));
    let box_dog = types.bare("Box", dog);
    let half = types.flexible(unknown, types.nullable(box_dog));
    let bounds = [above(half), above(box_dog), below(any)];
    assert_eq!(resolve(types, &bounds), types.nullable(box_dog));
}

const RECURSIVE: &str = "
    interface Marker
    interface Self<S : Self<S>> : Marker
    interface Other
    interface Ordered<in O>
    interface Two<S : Two<S, U>, U>
    interface Second<A, S : Second<A, S>>
    interface Swap<A : Swap<B, A>, B>
    interface Loose<S : Self<*>>
    class Dog
";

/// The class and argument index of the capture that `bounds` declared for a
/// variable give it, with its upper bound, or `None` when it gets another
/// type.
fn captured<'db>(
    call: &Call<'db>,
    types: Types<'db>,
    var: InferVarId,
) -> Option<(vlie_salsa::TypeId<'db>, u16, Type<'db>)> {
    let solved = resolved(call, types, var, StepSet::All)?;
    let TypeKind::Captured {
        owner,
        index,
        upper,
        lower: None,
        site,
        ..
    } = solved.kind(types.db)
    else {
        return None;
    };
    assert_eq!(*site, CaptureSite::Resolution(var));
    Some((*owner, *index, *upper))
}

/// In `class Self<S : Self<S>>`, `Self()` gives `S` nothing but the bound
/// `Self<S>`, which some type `CAP : Self<CAP>` has. Only a class that
/// bounds its own parameter by itself promises such a type.
#[test]
fn a_self_typed_bound_alone_gives_a_capture_of_itself() {
    let fixture = kotlin(RECURSIVE);
    let types = Types::of(&fixture);
    let dog = types.class("Dog");
    let pair = |name: &str, first, second| {
        types.applied(types.id(name), [first, second].map(TypeArg::Invariant))
    };
    type Declared<'a, 'db> = &'a dyn Fn(Type<'db>, Type<'db>) -> Vec<Type<'db>>;
    type Case<'a, 'db> = (Declared<'a, 'db>, Option<(&'a str, u16)>, &'a str);
    let cases: [Case<'_, '_>; 11] = [
        (
            &|t, _| vec![types.bare("Self", t)],
            Some(("Self", 0)),
            "T : Self<T>",
        ),
        (
            &|t, _| vec![pair("Two", t, dog)],
            Some(("Two", 0)),
            "T : Two<T, Dog>",
        ),
        (
            &|t, _| vec![pair("Second", dog, t)],
            Some(("Second", 1)),
            "T : Second<Dog, T>",
        ),
        (
            &|t, _| vec![types.class("Marker"), types.bare("Self", t)],
            Some(("Self", 0)),
            "T : Marker, T : Self<T>",
        ),
        (
            &|t, _| vec![types.class("Other"), types.bare("Self", t)],
            None,
            "a `Self` need not be an `Other`",
        ),
        (
            &|t, _| vec![types.nullable(types.bare("Self", t))],
            None,
            "T : Self<T>?",
        ),
        (
            &|t, _| vec![types.bare("Ordered", t)],
            None,
            "T : Ordered<T>, where `Ordered` bounds nothing",
        ),
        (
            &|t, _| vec![types.bare("Loose", t)],
            None,
            "T : Loose<T>, whose parameter another class bounds",
        ),
        (
            &|t, _| vec![pair("Swap", t, dog)],
            None,
            "T : Swap<T, Dog>, which bounds its parameter with others",
        ),
        (
            &|t, s| vec![pair("Two", t, s)],
            None,
            "T : Two<T, S>, where `S` is open",
        ),
        (&|t, _| vec![types.out("Self", t)], None, "T : Self<out T>"),
    ];
    for (bounds, expected, name) in cases {
        let mut call = Call::new(types);
        let (var, other) = (call.var(), call.var());
        let t = call.ty(var);
        let bounds = bounds(t, call.ty(other));
        for bound in &bounds {
            call.bound(var, [declared(*bound)]);
        }
        let expected = expected.map(|(class, index)| {
            let owner = types.id(class);
            let itself = Type::capture_self_placeholder(types.db, owner, index);
            let bound = bounds.last().expect("a declared bound");
            let upper = call.session.replace_var(types.db, *bound, var, itself);
            (owner, index, upper)
        });
        assert_eq!(captured(&call, types, var), expected, "{name}");
    }
}

/// Anything the call says itself goes before the capture.
#[test]
fn a_self_typed_bound_gives_no_capture_beside_another_bound() {
    let fixture = kotlin(&format!("{RECURSIVE}\nclass Leaf : Self<Leaf>"));
    let types = Types::of(&fixture);
    let leaf = types.class("Leaf");
    for (bound, expected) in [
        (above(leaf), Some(leaf)),
        (same(leaf), Some(leaf)),
        (below(leaf), Some(leaf)),
    ] {
        let mut call = Call::new(types);
        let var = call.var();
        call.bound(var, [declared(types.bare("Self", call.ty(var))), bound]);
        assert_eq!(
            resolved(&call, types, var, StepSet::All),
            expected,
            "{bound:?}"
        );
    }
    let mut call = Call::new(types);
    let var = call.var();
    call.bound(var, [below(types.bare("Self", call.ty(var)))]);
    assert_eq!(
        captured(&call, types, var),
        None,
        "`Self<T>` from an argument"
    );
}
