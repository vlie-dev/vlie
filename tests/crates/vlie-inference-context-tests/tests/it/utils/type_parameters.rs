// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The bounds of a type parameter and what takes its place.

use vlie_inference_context::utils::is_self_bounded_type_param;
use vlie_inference_context::utils::resolve_type_param_bound_types;
use vlie_inference_context::utils::substitute_type_params;
use vlie_inference_context::utils::supertypes_fully_resolved;
use vlie_type_model::Nullability;
use vlie_type_model::PrimitiveType;
use vlie_type_model::Type;
use vlie_type_model::TypeArg;
use vlie_type_model::TypeKind;

use super::applied;
use super::class;
use super::missing_class;
use super::parameter;
use crate::support::context;
use crate::support::java;
use crate::support::kotlin;

#[test]
fn a_solved_argument_takes_the_place_of_its_parameter_and_a_gap_is_an_error() {
    let (db, file) = java(
        "class Host { void m() {} }
         class Pair<A, B> {}
         class Other<A> {}",
    );
    let db = db.db();
    let ctx = context(db, file, 0);
    let pair = class(db, file, &["Pair"]);
    let host = applied(db, class(db, file, &["Host"]), &[]);
    let not_null = Nullability::NotNull;
    let [a, b] = [0, 1].map(|index| parameter(db, pair, index, not_null));
    let foreign = parameter(db, class(db, file, &["Other"]), 0, not_null);
    let written = [TypeArg::Invariant(a), TypeArg::Covariant(b)];
    let solved = substitute_type_params(&ctx, pair, applied(db, pair, &written), &[host]);
    let error = Type::new_error(db);
    let expected = [TypeArg::Invariant(host), TypeArg::Covariant(error)];
    assert_eq!(solved, applied(db, pair, &expected));
    assert_eq!(
        substitute_type_params(&ctx, pair, foreign, &[host, host]),
        foreign,
        "a parameter of another owner stays"
    );
}

#[test]
fn only_a_bound_that_is_the_owner_makes_a_parameter_self_bounded() {
    let (db, file) = java(
        "class Host { void m() {} }
         class Assert<SELF extends Assert<SELF, ACTUAL>, ACTUAL> {}
         class Ordered<T extends Box<T>> {}
         class Box<T> {}
         class Mixed<T extends Host & Comparable<T>> {}",
    );
    let db = db.db();
    let ctx = context(db, file, 0);
    for (name, index, expected) in [
        ("Assert", 0, true),
        ("Assert", 1, false),
        ("Ordered", 0, false),
        ("Box", 0, false),
        ("Mixed", 0, false),
        ("Box", 5, false),
    ] {
        let owner = class(db, file, &[name]);
        let given = is_self_bounded_type_param(&ctx, owner, index);
        assert_eq!(given, expected, "{name} {index}");
    }
}

#[test]
fn a_declared_bound_keeps_its_own_arguments() {
    let (db, file) = java(
        "class Host { void m() {} }
         interface Seq<T> {}
         interface Tag {}
         class Many<T, U extends Seq<T> & Tag, V extends U> {}",
    );
    let db = db.db();
    let ctx = context(db, file, 0);
    let many = class(db, file, &["Many"]);
    let bounds = |index| -> Vec<_> {
        resolve_type_param_bound_types(&ctx, many, index)
            .into_iter()
            .map(|bound| bound.with_nullability_stripped(db))
            .collect()
    };
    let first = parameter(db, many, 0, Nullability::Unknown);
    let seq = applied(db, class(db, file, &["Seq"]), &[TypeArg::Invariant(first)]);
    let tag = applied(db, class(db, file, &["Tag"]), &[]);
    let expected = [seq, tag].map(|bound| bound.with_nullability_stripped(db));
    assert_eq!(bounds(0), []);
    assert_eq!(bounds(1), expected);
    assert_eq!(bounds(2), [], "a bound that is a variable is left out");
    assert_eq!(bounds(9), [], "no such parameter");
    let gone = missing_class(db, "gone", "Gone");
    assert_eq!(resolve_type_param_bound_types(&ctx, gone, 0), []);
}

#[test]
fn supertypes_resolve_when_every_class_above_the_types_own_classes_does() {
    let (db, file) = kotlin(
        "fun f() {}
         open class Top
         open class Known : Top()
         open class Lost : Missing()
         class Below : Lost()
         class Box<T : Lost>",
    );
    let db = db.db();
    let ctx = context(db, file, 0);
    let plain = |name| applied(db, class(db, file, &[name]), &[]);
    let lost = TypeArg::Invariant(plain("Lost"));
    let boxed = class(db, file, &["Box"]);
    let both = |a, b| {
        let kind = TypeKind::Intersection(Box::new([a, b]));
        Type::new(db, kind, Nullability::NotNull)
    };
    for (ty, expected) in [
        (plain("Top"), true),
        (plain("Known"), true),
        (plain("Lost"), false),
        (plain("Below"), false),
        (applied(db, boxed, &[lost]), true),
        (both(plain("Known"), plain("Top")), true),
        (both(plain("Known"), plain("Lost")), false),
        // Neither names a class itself.
        (parameter(db, boxed, 0, Nullability::NotNull), true),
        (Type::new_primitive(db, PrimitiveType::Int), true),
    ] {
        assert_eq!(supertypes_fully_resolved(&ctx, ty), expected, "{ty:?}");
    }
}
