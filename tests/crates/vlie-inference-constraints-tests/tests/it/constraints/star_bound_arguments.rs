// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A star's bound that names other parameters of its class: each takes the
//! type argument, projection included, that the parameterization gives it.

use vlie_salsa::Db;
use vlie_type_model::Nullability::NotNull;
use vlie_type_model::TypeArg::{self, Contravariant, Covariant, Invariant, Star};
use vlie_type_model::{Type, TypeKind};

use super::star_bounds::star_bound;
use super::{any_nullable, applied, class, function, non_null, of, param, plain, with, workspace};

/// Each class bounds its last parameter by a type that names `T`.
const SIBLINGS: &str = "package q
    class Same<T, U : T>
    class SameNullable<T, U : T?>
    class Bounded<T : k.Animal, U : T>
    class First<U : T, T>
    class Fn<T, U : (T) -> T>
    class Extension<T, U : T.(T) -> T>
    class Cells<T, U : k.Cell<T>>
    class CellsOfNullable<T, U : k.Cell<T?>>
    class CellsOut<T, U : k.Cell<out T>>
    class CellsIn<T, U : k.Cell<in T>>
    class Producers<T, U : k.Producer<T>>
    class Consumers<T, U : k.Consumer<T>>
    class Duo<A, B>
    class Partly<T, U : Duo<T, *>>
    class Nested<T, U : k.Cell<k.Cell<T>>>
    class NestedConsumer<T, U : k.Cell<k.Consumer<T>>>
    class TakesCell<T, U : (k.Cell<T>) -> Unit>
    class TakesProducer<T, U : (k.Producer<T>) -> Unit>
    class TakesConsumer<T, U : (k.Consumer<T>) -> Unit>
    class TakesOut<T, U : (k.Cell<out T>) -> Unit>
    class TakesInner<T, U : (Host<T>.Plain) -> Unit>
    class Definite<T, U : k.Cell<T & Any>>
    class OfFunctions<T, U : k.Producer<(T) -> Unit>>
    class OutFunctions<T, U : k.Cell<out (T) -> Unit>>
    class InFunctions<T, U : k.Cell<in (T) -> Unit>>
    class ToFunctions<T, U : k.Consumer<(T) -> Unit>>
    class CellFunctions<T, U : k.Cell<(T) -> Unit>>
    class Host<V> {
        inner class Plain
        inner class In<T, U : Duo<T, V>>
    }
    class Qualified<T, U : Host<T>.Plain>";

/// The arguments `T` takes in turn, and the name a failure shows.
fn arguments<'db>(t: Type<'db>) -> [(&'static str, TypeArg<'db>); 4] {
    [
        ("T", Invariant(t)),
        ("out T", Covariant(t)),
        ("in T", Contravariant(t)),
        ("*", Star),
    ]
}

/// Checks the bound of `name<T, *>` for each argument `T` takes.
fn assert_bounds<'db>(db: &'db dyn Db, name: &str, t: Type<'db>, expected: [Type<'db>; 4]) {
    for ((form, argument), expected) in arguments(t).into_iter().zip(expected) {
        let bound = star_bound(db, name, &[argument, Star], 1);
        assert_eq!(bound, expected, "{name}<{form}, *>");
    }
}

#[test]
fn a_bare_parameter_reads_as_the_most_its_argument_can_be() {
    let db = workspace(&[], &[SIBLINGS]);
    let db = db.db();
    let (cat, any) = (plain(db, "k.Cat"), any_nullable(db));
    assert_bounds(db, "q.Same", cat, [cat, cat, any, any]);
    let null_cat = cat.or_null(db);
    assert_bounds(db, "q.Same", null_cat, [null_cat, null_cat, any, any]);
    assert_bounds(db, "q.SameNullable", cat, [null_cat, null_cat, any, any]);
    let animal = plain(db, "k.Animal");
    assert_bounds(db, "q.Bounded", cat, [cat, cat, any, animal]);
}

#[test]
fn a_parameter_without_an_argument_reads_as_any_type() {
    let input = "package r\nclass Input<U : (T) -> Unit, T>";
    let db = workspace(&[], &[SIBLINGS, input]);
    let db = db.db();
    assert_eq!(star_bound(db, "q.First", &[Star], 0), any_nullable(db));
    let bound = star_bound(db, "r.Input", &[Star], 0);
    let TypeKind::Function { params, .. } = bound.kind(db) else {
        panic!("{bound:?}");
    };
    assert_eq!(**params, [Type::new_never(db, NotNull)]);
}

#[test]
fn an_input_reads_as_the_least_its_argument_can_be() {
    // A `(T) -> T` with `T` below `Cat` takes no value it can name, and
    // gives a `Cat`.
    let db = workspace(&[], &[SIBLINGS]);
    let db = db.db();
    let (cat, any) = (plain(db, "k.Cat"), any_nullable(db));
    let nothing = Type::new_never(db, NotNull);
    let callable = |input, ret| function(db, &[input], ret);
    let expected = [
        callable(cat, cat),
        callable(nothing, cat),
        callable(cat, any),
        callable(nothing, any),
    ];
    assert_bounds(db, "q.Fn", cat, expected);
    let extension = |input, ret| {
        let kind = TypeKind::Function {
            receiver: Some(input),
            params: Box::new([input]),
            ret,
            suspend: false,
        };
        non_null(db, kind)
    };
    let expected = [
        extension(cat, cat),
        extension(nothing, cat),
        extension(cat, any),
        extension(nothing, any),
    ];
    assert_bounds(db, "q.Extension", cat, expected);
}

#[test]
fn a_type_argument_takes_the_projection_of_its_own_argument() {
    let db = workspace(&[], &[SIBLINGS]);
    let db = db.db();
    let (cat, any) = (plain(db, "k.Cat"), any_nullable(db));
    let (out_cat, in_cat, out_any) = (Covariant(cat), Contravariant(cat), Covariant(any));
    for (name, base, expected) in [
        (
            "q.Cells",
            "k.Cell",
            [
                Invariant(cat),
                out_cat.clone(),
                in_cat.clone(),
                out_any.clone(),
            ],
        ),
        // `out` and `in` of one parameter leave nothing known.
        (
            "q.CellsOut",
            "k.Cell",
            [out_cat.clone(), out_cat.clone(), Star, out_any.clone()],
        ),
        (
            "q.CellsIn",
            "k.Cell",
            [in_cat.clone(), Star, in_cat.clone(), Star],
        ),
        // A declared variance counts as the projection it stands for.
        (
            "q.Producers",
            "k.Producer",
            [Invariant(cat), out_cat, Star, out_any],
        ),
        (
            "q.Consumers",
            "k.Consumer",
            [Invariant(cat), Star, in_cat, Star],
        ),
    ] {
        assert_bounds(db, name, cat, expected.map(|arg| of(db, base, &[arg])));
    }
}

#[test]
fn a_nullable_type_argument_adds_null_to_what_replaces_it() {
    let db = workspace(&[], &[SIBLINGS]);
    let db = db.db();
    let cat = plain(db, "k.Cat");
    let null_cat = cat.or_null(db);
    let cell = |arg| of(db, "k.Cell", &[arg]);
    let expected = [
        cell(Invariant(null_cat)),
        cell(Covariant(null_cat)),
        cell(Contravariant(null_cat)),
        cell(Covariant(any_nullable(db))),
    ];
    assert_bounds(db, "q.CellsOfNullable", cat, expected);
}

#[test]
fn a_type_argument_without_an_argument_of_its_own_is_a_star() {
    let source = "package q\nclass First<U : k.Cell<T>, T>";
    let db = workspace(&[], &[source]);
    let db = db.db();
    let bound = star_bound(db, "q.First", &[Star], 0);
    assert_eq!(bound, of(db, "k.Cell", &[Star]));
}

#[test]
fn what_names_no_sibling_stays_as_declared() {
    let db = workspace(&[], &[SIBLINGS]);
    let db = db.db();
    let cat = plain(db, "k.Cat");
    let args = [Invariant(cat), Star];
    let partly = of(db, "q.Duo", &[Invariant(cat), Star]);
    assert_eq!(star_bound(db, "q.Partly", &args, 1), partly);
    let outer = Invariant(param(db, "q.Host", 0));
    let enclosing = of(db, "q.Duo", &[Invariant(cat), outer]);
    assert_eq!(star_bound(db, "q.Host.In", &args, 1), enclosing);
}

#[test]
fn a_parameter_is_replaced_at_any_depth() {
    let db = workspace(&[], &[SIBLINGS]);
    let db = db.db();
    let cat = plain(db, "k.Cat");
    let host = with(db, "q.Host", cat);
    for (name, argument, expected) in [
        ("q.Nested", cat, with(db, "k.Cell", with(db, "k.Cell", cat))),
        ("q.Definite", cat.or_null(db), with(db, "k.Cell", cat)),
        (
            "q.Qualified",
            cat,
            non_null(db, applied(class(db, "q.Host.Plain"), &[], Some(host))),
        ),
    ] {
        let bound = star_bound(db, name, &[Invariant(argument), Star], 1);
        assert_eq!(bound, expected, "{name}");
    }
}

#[test]
fn an_invariant_argument_that_names_a_projected_parameter_is_read_only() {
    // kotlinc reads a `Nested<out Cat, *>`'s `U` as a
    // `Cell<out Cell<out Cat>>` and refuses a `Cell<out Cat>` for its value.
    let db = workspace(&[], &[SIBLINGS]);
    let db = db.db();
    let (cat, any) = (plain(db, "k.Cat"), any_nullable(db));
    let inner = |base, arg| of(db, base, &[arg]);
    let cell = |arg| of(db, "k.Cell", &[arg]);
    let expected = [
        cell(Invariant(inner("k.Cell", Invariant(cat)))),
        cell(Covariant(inner("k.Cell", Covariant(cat)))),
        cell(Covariant(inner("k.Cell", Contravariant(cat)))),
        cell(Covariant(inner("k.Cell", Covariant(any)))),
    ];
    assert_bounds(db, "q.Nested", cat, expected);
    let expected = [
        cell(Invariant(inner("k.Consumer", Invariant(cat)))),
        cell(Covariant(inner("k.Consumer", Star))),
        cell(Covariant(inner("k.Consumer", Contravariant(cat)))),
        cell(Covariant(inner("k.Consumer", Star))),
    ];
    assert_bounds(db, "q.NestedConsumer", cat, expected);
}

#[test]
fn an_input_that_names_a_projected_parameter_takes_what_every_argument_allows() {
    // A function of a `Cell<T>` takes no `Cell` while `T` isn't known, a
    // `Producer<Nothing>` is a `Producer` of each `T`, and a `Consumer<Cat>`
    // is one of each `T` below `Cat`.
    let db = workspace(&[], &[SIBLINGS]);
    let db = db.db();
    let (cat, any) = (plain(db, "k.Cat"), any_nullable(db));
    let nothing = Type::new_never(db, NotNull);
    let invariant = |base, t| of(db, base, &[Invariant(t)]);
    let out = |t| of(db, "k.Cell", &[Covariant(t)]);
    let plain_of_cat = applied(
        class(db, "q.Host.Plain"),
        &[],
        Some(with(db, "q.Host", cat)),
    );
    for (name, inputs) in [
        (
            "q.TakesCell",
            [invariant("k.Cell", cat), nothing, nothing, nothing],
        ),
        (
            "q.TakesProducer",
            [cat, nothing, cat, nothing].map(|t| invariant("k.Producer", t)),
        ),
        (
            "q.TakesConsumer",
            [cat, cat, any, any].map(|t| invariant("k.Consumer", t)),
        ),
        ("q.TakesOut", [cat, nothing, cat, nothing].map(out)),
        (
            "q.TakesInner",
            [non_null(db, plain_of_cat), nothing, nothing, nothing],
        ),
    ] {
        for ((form, argument), input) in arguments(cat).into_iter().zip(inputs) {
            let bound = star_bound(db, name, &[argument, Star], 1);
            let TypeKind::Function { params, .. } = bound.kind(db) else {
                panic!("{name}<{form}, *>: {bound:?}");
            };
            assert_eq!(**params, [input], "{name}<{form}, *>");
        }
    }
}

#[test]
fn a_function_in_a_type_argument_reads_its_input_by_where_it_stands() {
    // `Consumer<(T) -> Unit>` takes functions, so its argument reads the
    // other way round from a `Producer<(T) -> Unit>`'s.
    let db = workspace(&[], &[SIBLINGS]);
    let db = db.db();
    let cat = plain(db, "k.Cat");
    let args = [Covariant(cat), Star];
    let bound = |name: &str| star_bound(db, name, &args, 1);
    let unit_result = |name: &str| {
        let arg = function_argument(db, bound(name));
        let TypeKind::Function { params, .. } = arg.kind(db) else {
            panic!("{name}: {arg:?}");
        };
        params[0]
    };
    let nothing = Type::new_never(db, NotNull);
    for (name, input) in [
        ("q.OfFunctions", nothing),
        ("q.OutFunctions", nothing),
        ("q.CellFunctions", nothing),
        ("q.InFunctions", cat),
        ("q.ToFunctions", cat),
    ] {
        assert_eq!(unit_result(name), input, "{name}");
    }
}

/// The one type argument of `t`, whatever its projection.
fn function_argument<'db>(db: &'db dyn Db, t: Type<'db>) -> Type<'db> {
    let TypeKind::Applied { args, .. } = t.kind(db) else {
        panic!("{t:?}");
    };
    args[0].inner().expect("a type, not a star")
}

#[test]
fn a_bound_is_read_thirty_two_levels_deep() {
    let nested = |depth: usize| {
        let (open, close) = ("k.Cell<".repeat(depth), ">".repeat(depth));
        format!("package q\nclass Deep{depth}<T, U : {open}T{close}>")
    };
    let (whole, cut) = (nested(32), nested(33));
    let db = workspace(&[], &[whole.as_str(), cut.as_str()]);
    let db = db.db();
    let cat = plain(db, "k.Cat");
    let cells = |leaf| (0..32).fold(leaf, |t, _| with(db, "k.Cell", t));
    let args = [Invariant(cat), Star];
    assert_eq!(star_bound(db, "q.Deep32", &args, 1), cells(cat));
    assert_eq!(
        star_bound(db, "q.Deep33", &args, 1),
        cells(Type::new_error(db))
    );
}
