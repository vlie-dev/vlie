// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Approximation of anonymous object types in a declaration's inferred type.

use super::{Types, kotlin};
use vlie_inference_constraints_kotlin::approximate_declaration_type;
use vlie_salsa::{BodyOwner, DeclOrigin, FileId, FqName, TestDb, TypeId};
use vlie_type_model::{Type, TypeArg};

const OBJECTS: &str = "
    open class Animal
    class Box<T>
    class Producer<out T>
    class Consumer<in T>
    interface Named
    interface Tagged
    fun one(): Any = object : Animal() {}
    fun plain(): Any = object {}
    fun single(): Any = object : Named {}
    fun several(): Any = object : Named, Tagged {}
";

/// The type of the object the `index`-th function makes.
fn object<'db>(fixture: &'db (TestDb, FileId), index: u32) -> Type<'db> {
    let t = Types::of(fixture);
    let origin = DeclOrigin::Anonymous {
        file: fixture.1,
        top_level: Some(index),
        nesting: Box::default(),
        owner: BodyOwner::Member(0),
        inner: Box::default(),
        anon_index: 0,
    };
    t.applied(TypeId::new(t.db, origin, FqName::empty()), [])
}

/// The index among the top-level declarations of the first function.
const FUNCTIONS: u32 = 6;

fn exposed<'db>(t: Types<'db>, ty: Type<'db>) -> Type<'db> {
    approximate_declaration_type(t.db, t.view, ty)
}

#[test]
fn an_anonymous_object_is_exposed_as_its_only_supertype() {
    let fixture = kotlin(OBJECTS);
    let t = Types::of(&fixture);
    for (index, expected, case) in [
        (FUNCTIONS, t.class("Animal"), "a class"),
        (FUNCTIONS + 1, t.builtin("Any"), "nothing"),
        (FUNCTIONS + 2, t.class("Named"), "an interface"),
    ] {
        let anonymous = object(&fixture, index);
        assert_eq!(exposed(t, anonymous), expected, "{case}");
        assert_eq!(
            exposed(t, t.nullable(anonymous)),
            t.nullable(expected),
            "{case} or null"
        );
        assert_eq!(
            exposed(t, t.platform(anonymous)),
            t.platform(expected),
            "{case} of platform nullability"
        );
    }
}

#[test]
fn an_object_with_two_supertypes_keeps_its_type() {
    let fixture = kotlin(OBJECTS);
    let t = Types::of(&fixture);
    let anonymous = object(&fixture, FUNCTIONS + 3);
    assert_eq!(exposed(t, anonymous), anonymous);
    assert_eq!(
        exposed(t, t.bare("Box", anonymous)),
        t.bare("Box", anonymous),
        "the argument did not change, so it gets no projection"
    );
}

#[test]
fn an_anonymous_argument_follows_the_variance_of_its_parameter() {
    let fixture = kotlin(OBJECTS);
    let t = Types::of(&fixture);
    let (anonymous, animal) = (object(&fixture, FUNCTIONS), t.class("Animal"));
    for (ty, expected, case) in [
        (
            t.bare("Producer", anonymous),
            t.bare("Producer", animal),
            "declared out",
        ),
        (
            t.bare("Consumer", anonymous),
            t.bare("Consumer", t.nothing()),
            "declared in",
        ),
        (
            t.bare("Consumer", t.nullable(anonymous)),
            t.bare("Consumer", t.nullable(t.nothing())),
            "a nullable one below",
        ),
        (t.bare("Box", anonymous), t.out("Box", animal), "invariant"),
        (
            t.bare("Box", object(&fixture, FUNCTIONS + 1)),
            t.out("Box", t.builtin("Any")),
            "invariant without a written supertype",
        ),
        (t.in_("Box", anonymous), t.star("Box"), "in projection"),
    ] {
        assert_eq!(exposed(t, ty), expected, "{case}");
    }
}

#[test]
fn a_type_without_an_anonymous_object_is_exposed_as_it_is() {
    let fixture = kotlin(OBJECTS);
    let t = Types::of(&fixture);
    let captured = t.bare("Box", t.captured_out(t.class("Animal")));
    assert_eq!(exposed(t, captured), captured);
    let beside = |first, second| {
        t.applied(
            t.id("Producer"),
            [TypeArg::Covariant(t.function(first, second))],
        )
    };
    assert_eq!(
        exposed(
            t,
            beside(
                t.captured_in(t.class("Animal")),
                object(&fixture, FUNCTIONS)
            )
        ),
        beside(t.class("Animal"), t.class("Animal")),
        "a capture beside an object is approximated with it"
    );
}
