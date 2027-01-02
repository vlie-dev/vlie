// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The upper bound a Kotlin star projection stands for: the declared bounds
//! of its parameter, met with each other.

use vlie_inference_constraints::Rel::Subtype;
use vlie_salsa::Db;
use vlie_type_model::Nullability::{self, NotNull, Nullable, Unknown};
use vlie_type_model::{Type, TypeArg, TypeKind};

use super::{KOTLIN, any_nullable, class, of, open_variable, param, plain, step, workspace};

/// What the star at `index` of `name<args>` passes on to `name<.., out α, ..>`.
pub(super) fn star_bound<'db>(
    db: &'db dyn Db,
    name: &str,
    args: &[TypeArg<'db>],
    index: usize,
) -> Type<'db> {
    assert_eq!(args[index], TypeArg::Star);
    let (sess, alpha) = open_variable(db);
    let mut target = vec![TypeArg::Star; args.len()];
    target[index] = TypeArg::Covariant(alpha);
    let c = (of(db, name, args), Subtype, of(db, name, &target));
    let (true, derived) = step(db, &sess, KOTLIN, c) else {
        panic!("a star is below any upper bound that is open");
    };
    let [(upper, Subtype, bounded)] = derived[..] else {
        panic!("one bound: {derived:?}");
    };
    assert_eq!(bounded, alpha);
    upper
}

const BOUNDS: &str = "package q
    interface I
    interface J
    interface K : I
    class Free<T>
    class One<T : k.Animal>
    class OneNullable<T : k.Animal?>
    class NonNull<T : Any>
    class Two<T> where T : I, T : J
    class TwoNullable<T> where T : I?, T : J?
    class NullableFirst<T> where T : I?, T : J
    class NullableLast<T> where T : I, T : J?
    class SubtypeFirst<T> where T : K, T : I
    class SubtypeLast<T> where T : I, T : K
    class Three<T> where T : I, T : J, T : K
    class TopAndOne<T> where T : Any?, T : I
    class Lost<T : Absent>
    class LostAndOne<T> where T : Absent, T : I
    class Ring<A : B, B : A>
    class Chain<A : B, B : C, C : k.Animal>";

fn meet<'db>(db: &'db dyn Db, parts: &[Type<'db>], nullability: Nullability) -> Type<'db> {
    Type::new(db, TypeKind::Intersection(parts.into()), nullability)
}

#[test]
fn a_star_stands_for_the_declared_bound_of_its_parameter() {
    let db = workspace(&[], &[BOUNDS]);
    let db = db.db();
    let animal = plain(db, "k.Animal");
    for (name, expected) in [
        ("q.Free", any_nullable(db)),
        ("q.One", animal),
        ("q.OneNullable", animal.or_null(db)),
        (
            "q.NonNull",
            any_nullable(db).with_top_nullability(db, NotNull),
        ),
    ] {
        assert_eq!(
            star_bound(db, name, &[TypeArg::Star], 0),
            expected,
            "{name}"
        );
    }
}

#[test]
fn several_bounds_meet_in_the_least_of_them() {
    let db = workspace(&[], &[BOUNDS]);
    let db = db.db();
    let [i, j, k] = ["q.I", "q.J", "q.K"].map(|name| plain(db, name));
    for (name, expected) in [
        ("q.Two", meet(db, &[i, j], NotNull)),
        ("q.SubtypeFirst", k),
        ("q.SubtypeLast", k),
        ("q.Three", meet(db, &[j, k], NotNull)),
        ("q.TopAndOne", i),
    ] {
        assert_eq!(
            star_bound(db, name, &[TypeArg::Star], 0),
            expected,
            "{name}"
        );
    }
}

#[test]
fn several_bounds_have_null_only_when_each_has() {
    let db = workspace(&[], &[BOUNDS]);
    let db = db.db();
    let [i, j] = ["q.I", "q.J"].map(|name| plain(db, name));
    for (name, parts, nullability) in [
        ("q.TwoNullable", [i.or_null(db), j.or_null(db)], Nullable),
        ("q.NullableFirst", [i.or_null(db), j], NotNull),
        ("q.NullableLast", [i, j.or_null(db)], NotNull),
    ] {
        let expected = meet(db, &parts, nullability);
        assert_eq!(
            star_bound(db, name, &[TypeArg::Star], 0),
            expected,
            "{name}"
        );
    }
}

#[test]
fn the_bounds_of_a_java_class_meet_at_the_platform_nullability() {
    let java = "package r;
        interface I {}
        interface J {}
        public class Two<T extends I & J> {}";
    let db = workspace(&[java], &[]);
    let db = db.db();
    let bound = star_bound(db, "r.Two", &[TypeArg::Star], 0);
    assert_eq!(bound.nullability(db), Unknown);
    let TypeKind::Intersection(parts) = bound.kind(db) else {
        panic!("{bound:?}");
    };
    let classes: Vec<_> = parts.iter().map(|part| part.kind(db)).collect();
    let [i, j] = ["r.I", "r.J"].map(|name| plain(db, name));
    assert_eq!(classes, [i.kind(db), j.kind(db)]);
}

#[test]
fn a_bound_that_does_not_resolve_says_nothing() {
    let db = workspace(&[], &[BOUNDS]);
    let db = db.db();
    for (name, expected) in [
        ("q.Lost", any_nullable(db)),
        ("q.LostAndOne", plain(db, "q.I")),
    ] {
        assert_eq!(
            star_bound(db, name, &[TypeArg::Star], 0),
            expected,
            "{name}"
        );
    }
}

#[test]
fn a_star_bounded_by_another_star_stands_for_what_that_one_does() {
    let db = workspace(&[], &[BOUNDS]);
    let db = db.db();
    let stars = [TypeArg::Star, TypeArg::Star, TypeArg::Star];
    for index in 0..3 {
        assert_eq!(
            star_bound(db, "q.Chain", &stars, index),
            plain(db, "k.Animal"),
            "{index}"
        );
    }
}

#[test]
fn stars_that_bound_each_other_stand_for_any_type() {
    let db = workspace(&[], &[BOUNDS]);
    let db = db.db();
    for index in [0, 1] {
        let bound = star_bound(db, "q.Ring", &[TypeArg::Star, TypeArg::Star], index);
        assert_eq!(bound, any_nullable(db), "{index}");
    }
}

#[test]
fn a_definitely_non_null_bound_keeps_the_variable_that_replaces_it() {
    let db = workspace(&[], &["package q\nclass Definite<T, U : T & Any>"]);
    let db = db.db();
    let any = any_nullable(db).with_top_nullability(db, NotNull);
    let variable = param(db, "k.Cell", 0);
    let cat = plain(db, "k.Cat");
    for (argument, expected) in [
        (variable, meet(db, &[variable, any], NotNull)),
        (cat, cat),
        (cat.or_null(db), cat),
    ] {
        let args = [TypeArg::Invariant(argument), TypeArg::Star];
        assert_eq!(
            star_bound(db, "q.Definite", &args, 1),
            expected,
            "{argument:?}"
        );
    }
}

#[test]
fn a_bound_that_an_unknown_argument_replaces_says_nothing() {
    let db = workspace(&[], &["package q\nclass Same<T, U : T>"]);
    let db = db.db();
    let args = [TypeArg::Invariant(Type::new_error(db)), TypeArg::Star];
    assert_eq!(star_bound(db, "q.Same", &args, 1), any_nullable(db));
}

#[test]
fn a_bound_with_other_type_variables_keeps_them_apart() {
    // `Producer<V>` and `Producer<W>` bound one parameter: neither variable
    // is the other, so neither bound is dropped.
    let source = "package q
        class Host<V, W> {
            inner class In<T> where T : k.Producer<V>, T : k.Producer<W>
        }";
    let db = workspace(&[], &[source]);
    let db = db.db();
    let owner = class(db, "q.Host");
    let variables = [0, 1].map(|index| {
        let kind = TypeKind::TypeParam { owner, index };
        let variable = Type::new(db, kind, NotNull);
        super::with(db, "k.Producer", variable)
    });
    let bound = star_bound(db, "q.Host.In", &[TypeArg::Star], 0);
    assert_eq!(bound, meet(db, &variables, NotNull));
}
