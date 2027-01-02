// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether a nested call can be completed before the enclosing one says what
//! it expects of it, as K2's `CompletionModeCalculator` decides.

use super::{CLASSES, pair};
use crate::capture::{Call, Types, declared, equal, kotlin, lower, upper};
use vlie_declaration_index::declaration_resolver::nested_type_in;
use vlie_inference_constraints::KotlinCompletionMode::{self, Full, Partial};
use vlie_inference_constraints::bounds::Bound;
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_inference_constraints_kotlin::completion::compute_completion_mode;
use vlie_type_model::{InferVarId, IntegerConstant, Type, TypeArg, TypeKind};

type Shape<'a, 'db> = &'a dyn Fn(Type<'db>) -> Type<'db>;

fn mode<'db>(call: &Call<'db>, types: Types<'db>, result: Type<'db>) -> KotlinCompletionMode {
    compute_completion_mode(types.db, &call.session, result)
}

fn mode_if(full: bool) -> KotlinCompletionMode {
    if full { Full } else { Partial }
}

#[test]
fn a_result_without_an_open_variable_completes_the_call() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let (fixed, open) = (call.var(), call.var());
    assert_eq!(mode(&call, types, types.class("Cat")), Full);
    let result = types.bare("Box", call.ty(fixed));
    assert_eq!(mode(&call, types, result), Partial);
    call.session
        .fix(types.db, &KotlinPolicy, fixed, types.class("Cat"));
    assert_eq!(mode(&call, types, result), Full);
    assert_eq!(mode(&call, types, call.ty(open)), Partial);
}

/// The enclosing call can only bound a covariant result from above, so a
/// lower bound says enough. In every other position it takes an equality.
#[test]
fn a_position_says_which_bound_is_enough() {
    let fixture = kotlin(&format!(
        "{CLASSES}
         class Outer<T> {{ inner class Inner }}
         class OutProducer<out T> {{ inner class Inner }}"
    ));
    let types = Types::of(&fixture);
    let unit = Type::new_unit(types.db);
    let inner = |outer: &str, t| {
        types.non_null(TypeKind::Applied {
            base: nested_type_in(types.db, types.view, types.id(outer), "Inner")
                .expect("a declared class"),
            args: Box::new([]),
            outer: Some(types.bare(outer, t)),
        })
    };
    let with_receiver = |receiver| {
        types.non_null(TypeKind::Function {
            receiver: Some(receiver),
            params: Box::new([]),
            ret: unit,
            suspend: false,
        })
    };
    let of = |name: &'static str| move |t| types.bare(name, t);
    let (producer, consumer, boxed) = (of("Producer"), of("Consumer"), of("Box"));
    let cases: [(Shape<'_, '_>, bool, &str); 33] = [
        (&|t| t, true, "T"),
        (&|t| types.nullable(t), true, "T?"),
        (&|t| types.definitely_non_null(t), true, "T & Any"),
        (&|t| types.flexible(t, types.nullable(t)), true, "(T..T?)"),
        (&producer, true, "Producer<T>"),
        (&consumer, false, "Consumer<T>"),
        (&boxed, false, "Box<T>"),
        (&|t| types.out("Box", t), true, "Box<out T>"),
        (&|t| types.in_("Box", t), false, "Box<in T>"),
        (&|t| types.out("Producer", t), true, "Producer<out T>"),
        (&|t| types.in_("Producer", t), false, "Producer<in T>"),
        (&|t| types.in_("Consumer", t), false, "Consumer<in T>"),
        (&|t| types.out("Consumer", t), false, "Consumer<out T>"),
        (&|t| producer(producer(t)), true, "Producer<Producer<T>>"),
        (&|t| producer(consumer(t)), false, "Producer<Consumer<T>>"),
        (&|t| consumer(producer(t)), false, "Consumer<Producer<T>>"),
        (&|t| consumer(consumer(t)), true, "Consumer<Consumer<T>>"),
        (&|t| consumer(boxed(t)), false, "Consumer<Box<T>>"),
        (&|t| boxed(producer(t)), false, "Box<Producer<T>>"),
        (
            &|t| consumer(types.in_("Box", t)),
            true,
            "Consumer<Box<in T>>",
        ),
        (&|t| types.array(t), false, "T[]"),
        (&|t| types.function(unit, t), true, "(Unit) -> T"),
        (&|t| types.function(t, unit), false, "(T) -> Unit"),
        (&|t| types.function(t, t), false, "(T) -> T"),
        (&|t| with_receiver(t), false, "T.() -> Unit"),
        (
            &|t| types.function(consumer(t), unit),
            true,
            "(Consumer<T>) -> Unit",
        ),
        (
            &|t| types.function(boxed(t), unit),
            false,
            "(Box<T>) -> Unit",
        ),
        (
            &|t| pair(types, producer(t), producer(t)),
            true,
            "Pair<Producer<T>, Producer<T>>",
        ),
        (
            &|t| pair(types, producer(t), consumer(t)),
            false,
            "Pair<Producer<T>, Consumer<T>>",
        ),
        (
            &|t| pair(types, consumer(t), producer(t)),
            false,
            "Pair<Consumer<T>, Producer<T>>",
        ),
        (&|t| inner("OutProducer", t), true, "OutProducer<T>.Inner"),
        (&|t| inner("Outer", t), false, "Outer<T>.Inner"),
        (
            &|t| types.applied(types.missing(), [TypeArg::Invariant(t)]),
            false,
            "a class that isn't known",
        ),
    ];
    let cat = types.class("Cat");
    for (shape, covariant, name) in cases {
        let mut call = Call::new(types);
        let var = call.var();
        let result = shape(call.ty(var));
        assert_eq!(
            mode(&call, types, result),
            Partial,
            "{name} without a bound"
        );
        call.bound(var, [lower(cat)]);
        assert_eq!(mode(&call, types, result), mode_if(covariant), "{name}");
        call.bound(var, [equal(cat)]);
        assert_eq!(mode(&call, types, result), Full, "{name} with an equality");
    }
}

/// K2 looks for variables among type arguments. An intersection and a captured
/// type have none, so what they name needn't be known.
#[test]
fn a_type_without_arguments_of_its_own_asks_for_no_bound() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let t = call.var();
    let t = call.ty(t);
    let (boxed, cat) = (types.bare("Box", t), types.class("Cat"));
    let owner = types.id("Box");
    let any = types.any_nullable();
    for (result, name) in [
        (types.both(boxed, cat), "Box<T> & Cat"),
        (types.both(t, cat), "T & Cat"),
        (types.capture(owner, 0, t, None), "a capture of `out T`"),
        (types.capture(owner, 0, any, Some(t)), "a capture of `in T`"),
    ] {
        assert_eq!(mode(&call, types, result), Full, "{name}");
        let argument = types.bare("Producer", result);
        assert_eq!(mode(&call, types, argument), Full, "Producer<{name}>");
    }
}

/// Which bounds say what a variable is. An untyped constant waits for the
/// type that the enclosing call gives it, and `null` beside one says nothing.
#[test]
fn a_bound_is_enough_when_it_says_a_type() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let cat = types.class("Cat");
    let (null, nothing) = (Type::null_type(types.db), types.nothing());
    let long = types.builtin("Long");
    let one = types.non_null(TypeKind::IntegerLiteral(IntegerConstant {
        value: Some(1),
        unsigned: false,
    }));
    let box_one = types.bare("Box", one);
    // Whether the bounds are enough for `T`, and for `Box<T>`.
    let cases: [(&[Bound<'_>], [bool; 2]); 15] = [
        (&[], [false, false]),
        (&[lower(cat)], [true, false]),
        (&[equal(cat)], [true, true]),
        (&[upper(cat)], [false, false]),
        (&[declared(cat)], [false, false]),
        (&[lower(one)], [false, false]),
        (&[equal(one)], [false, false]),
        (&[lower(box_one)], [true, false]),
        (&[lower(one), lower(null)], [false, false]),
        (&[lower(null), lower(one)], [false, false]),
        (&[lower(one), lower(null), lower(long)], [true, false]),
        (&[lower(one), equal(long)], [true, true]),
        (&[lower(null)], [true, false]),
        (&[lower(nothing)], [true, false]),
        (&[equal(nothing)], [true, true]),
    ];
    for (bounds, [covariant, invariant]) in cases {
        let mut call = Call::new(types);
        let var = call.var();
        for bound in bounds {
            call.bound(var, [*bound]);
        }
        let t = call.ty(var);
        assert_eq!(mode(&call, types, t), mode_if(covariant), "{bounds:?}");
        let boxed = types.bare("Box", t);
        assert_eq!(mode(&call, types, boxed), mode_if(invariant), "{bounds:?}");
    }
}

/// `Box<T>` with `T = Item`, and the bound that `bound` makes of `S`, a
/// variable with the other bounds `of_s`.
fn linked<'db>(
    types: Types<'db>,
    bound: impl Fn(Type<'db>) -> Vec<Bound<'db>>,
    of_s: &[Bound<'db>],
) -> KotlinCompletionMode {
    let mut call = Call::new(types);
    let [t, s]: [InferVarId; 2] = [(); 2].map(|()| call.var());
    let result = types.bare("Box", call.ty(t));
    for bound in bound(call.ty(s)) {
        call.bound(t, [bound]);
    }
    for bound in of_s {
        call.bound(s, [*bound]);
    }
    call.bound(t, [equal(types.class("Item"))]);
    assert!(!call.session.inconsistent);
    mode(&call, types, result)
}

/// The bounds of a variable in the result name other ones, which have to be
/// known as well. K2 reads each bound as a type of its own, so `S` in
/// `Producer<S>` stands in a covariant position, whatever the position of the
/// variable that has the bound.
#[test]
fn a_variable_that_a_bound_names_has_to_be_known_too() {
    let fixture = kotlin(&format!(
        "{CLASSES}
         interface Gives<out T>
         interface Takes<in T>
         class Item : Gives<Cat>, Takes<Animal>"
    ));
    let types = Types::of(&fixture);
    let cat = types.class("Cat");
    let gives = |s| upper(types.bare("Gives", s));
    let takes = |s| upper(types.bare("Takes", s));
    // `Item <: Gives<S>` bounds `S` from below by `Cat`.
    assert_eq!(linked(types, |s| vec![gives(s)], &[]), Full);
    // `Item <: Takes<S>` bounds it from above.
    assert_eq!(linked(types, |s| vec![takes(s)], &[]), Partial);
    assert_eq!(linked(types, |s| vec![takes(s)], &[lower(cat)]), Partial);
    assert_eq!(linked(types, |s| vec![takes(s)], &[equal(cat)]), Full);
    // The position that asks for more counts, in whatever order.
    for reverse in [false, true] {
        let both = |s| {
            let mut bounds = vec![gives(s), takes(s)];
            if reverse {
                bounds.reverse();
            }
            bounds
        };
        assert_eq!(linked(types, both, &[lower(cat)]), Partial, "{reverse}");
        assert_eq!(linked(types, both, &[equal(cat)]), Full, "{reverse}");
    }
}

/// Two variables that bound each other are each looked at once.
#[test]
fn variables_that_bound_each_other_are_both_known_or_neither() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let [a, b] = [(); 2].map(|()| call.var());
    let (ta, tb) = (call.ty(a), call.ty(b));
    call.bound(a, [upper(tb)]);
    call.bound(b, [upper(ta)]);
    assert_eq!(mode(&call, types, ta), Partial);
    call.bound(a, [lower(types.class("Cat"))]);
    for var in [ta, tb] {
        assert_eq!(mode(&call, types, var), Full, "{var:?}");
        assert_eq!(
            mode(&call, types, types.bare("Box", var)),
            Partial,
            "{var:?}"
        );
    }
}
