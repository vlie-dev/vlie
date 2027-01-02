// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Capture conversion of the projections of a Kotlin type (K2
//! `captureFromArguments`).

use vlie_inference_context::InferenceContext;
use vlie_inference_context::utils::capture_java_type;
use vlie_inference_context::utils::capture_kotlin_type;
use vlie_salsa::Db;
use vlie_salsa::SourceFile;
use vlie_salsa::TestDb;
use vlie_salsa::WellKnownType;
use vlie_type_hierarchy::kotlin_nullability::holds_null;
use vlie_type_model::CaptureSite;
use vlie_type_model::InferVarFlavour;
use vlie_type_model::InferVarId;
use vlie_type_model::Nullability;
use vlie_type_model::Type;
use vlie_type_model::TypeArg;
use vlie_type_model::TypeKind;
use vlie_type_relations::SubtypeChecker;
use vlie_type_views::kotlin_view::builtin;

use super::argument;
use super::both;
use super::bounds;
use super::named;
use super::plain;
use crate::support::context;
use crate::support::kotlin;
use crate::utils::applied;

const CLASSES: &str = "
    fun reader() {}
    open class Animal
    class Dog : Animal()
    interface Tagged
    class Box<T>
    class Zoo<T : Animal>
    class Maybe<T : Animal?>
    class Later<A, B : Box<A>>
    class Pen<T> where T : Animal, T : Tagged?
    class MaybePen<T> where T : Animal?, T : Tagged?";

const SITE: CaptureSite = CaptureSite::Argument(0);

fn reader() -> (TestDb, SourceFile) {
    kotlin(CLASSES)
}

/// `name<args>`, captured by the reader.
fn captured<'db>(ctx: &InferenceContext<'db>, name: &str, args: &[TypeArg<'db>]) -> Type<'db> {
    capture_kotlin_type(ctx, applied(ctx.db, named(ctx.db, name), args), SITE)
}

#[test]
fn a_projection_meets_its_bound_with_the_declared_one_null_included() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    let [animal, dog, tagged] = ["Animal", "Dog", "Tagged"].map(|name| plain(db, name));
    let any = builtin(db, ctx.view, "Any").or_null(db);
    let [maybe_animal, maybe_dog, maybe_tagged] = [animal, dog, tagged].map(|ty| ty.or_null(db));
    let (not_null, nullable) = (Nullability::NotNull, Nullability::Nullable);
    for (class, projection, upper, lower) in [
        ("Box", TypeArg::Star, any, None),
        ("Box", TypeArg::Covariant(dog), dog, None),
        ("Box", TypeArg::Covariant(maybe_dog), maybe_dog, None),
        ("Box", TypeArg::Contravariant(dog), any, Some(dog)),
        (
            "Box",
            TypeArg::Contravariant(maybe_dog),
            any,
            Some(maybe_dog),
        ),
        ("Zoo", TypeArg::Star, animal, None),
        ("Zoo", TypeArg::Covariant(dog), dog, None),
        ("Zoo", TypeArg::Covariant(any), animal, None),
        // Neither `Dog?` nor `Animal` is a subtype of the other.
        (
            "Zoo",
            TypeArg::Covariant(maybe_dog),
            both(db, maybe_dog, animal, not_null),
            None,
        ),
        ("Maybe", TypeArg::Star, maybe_animal, None),
        ("Maybe", TypeArg::Covariant(maybe_dog), maybe_dog, None),
        (
            "Maybe",
            TypeArg::Covariant(maybe_tagged),
            both(db, maybe_tagged, maybe_animal, nullable),
            None,
        ),
        (
            "Maybe",
            TypeArg::Covariant(tagged),
            both(db, tagged, maybe_animal, not_null),
            None,
        ),
    ] {
        let message = format!("{class}<{projection:?}>");
        let capture = argument(db, captured(&ctx, class, &[projection]), 0);
        assert_eq!(bounds(db, capture), (upper, lower), "{message}");
        assert_eq!(capture.nullability(db), not_null, "{message}");
    }
}

/// The declared intersection gives its parts to the one it meets, so each part
/// is a class whose members a lookup finds.
#[test]
fn a_projection_meets_several_declared_bounds_in_one_flat_intersection() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    let animal = plain(db, "Animal");
    let [maybe_animal, maybe_dog, maybe_tagged] =
        ["Animal", "Dog", "Tagged"].map(|name| plain(db, name).or_null(db));
    for (class, parts, nullability) in [
        (
            "Pen",
            [maybe_dog, animal, maybe_tagged],
            Nullability::NotNull,
        ),
        (
            "MaybePen",
            [maybe_dog, maybe_animal, maybe_tagged],
            Nullability::Nullable,
        ),
    ] {
        let given = captured(&ctx, class, &[TypeArg::Covariant(maybe_dog)]);
        let upper = bounds(db, argument(db, given, 0)).0;
        let kind = TypeKind::Intersection(Box::new(parts));
        assert_eq!(upper, Type::new(db, kind, nullability), "{class}");
    }
}

#[test]
fn an_in_projection_of_the_declared_bound_is_that_type() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    let any = builtin(db, ctx.view, "Any");
    let exact = captured(&ctx, "Box", &[TypeArg::Contravariant(any.or_null(db))]);
    assert_eq!(argument(db, exact, 0), any.or_null(db));
    // `in Any` still admits an `Any?` argument, so it stays a capture.
    let open = captured(&ctx, "Box", &[TypeArg::Contravariant(any)]);
    let expected = (any.or_null(db), Some(any));
    assert_eq!(bounds(db, argument(db, open, 0)), expected);
}

fn variable(db: &dyn Db) -> Type<'_> {
    let kind = TypeKind::InferVar {
        id: InferVarId::new(9),
        flavour: InferVarFlavour::Invocation,
    };
    Type::new(db, kind, Nullability::NotNull)
}

#[test]
fn a_projection_of_an_open_or_erroneous_type_is_not_captured() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    let boxed = named(db, "Box");
    for part in [Type::new_error(db), variable(db)] {
        let nested = applied(db, boxed, &[TypeArg::Invariant(part)]);
        for ty in [part, nested] {
            for projection in [TypeArg::Covariant(ty), TypeArg::Contravariant(ty)] {
                let open = applied(db, boxed, &[projection]);
                assert_eq!(capture_kotlin_type(&ctx, open, SITE), open, "{open:?}");
            }
        }
    }
}

#[test]
fn a_projection_left_open_still_bounds_the_captured_ones() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    let boxed = named(db, "Box");
    for open in [
        TypeArg::Covariant(variable(db)),
        TypeArg::Contravariant(variable(db)),
    ] {
        let given = captured(&ctx, "Later", &[open.clone(), TypeArg::Star]);
        let TypeKind::Applied { args, .. } = given.kind(db) else {
            panic!("a captured class type is one");
        };
        assert_eq!(args[0], open);
        let upper = bounds(db, argument(db, given, 1)).0;
        assert_eq!(upper, applied(db, boxed, &[open]));
    }
}

#[test]
fn a_type_without_a_projection_is_its_own_capture() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    let boxed = named(db, "Box");
    let star = applied(db, boxed, &[TypeArg::Star]);
    for ty in [
        plain(db, "Dog"),
        applied(db, boxed, &[TypeArg::Invariant(star)]),
        builtin(db, ctx.view, "Nothing"),
    ] {
        assert_eq!(capture_kotlin_type(&ctx, ty, SITE), ty, "{ty:?}");
    }
}

/// A captured `*` holds `null` only when every declared bound does.
#[test]
fn a_star_capture_holds_null_only_when_every_declared_bound_does() {
    let (db, file) = kotlin(
        "fun reader() {}
         interface I1
         interface I2
         class AllNullable<E> where E : I1?, E : I2?
         class Mixed<E> where E : I1?, E : I2",
    );
    let db = db.db();
    let ctx = context(db, file, 0);
    let any = builtin(db, ctx.view, "Any");
    for (class, nullable) in [("AllNullable", true), ("Mixed", false)] {
        let capture = argument(db, captured(&ctx, class, &[TypeArg::Star]), 0);
        assert_eq!(holds_null(db, ctx.view, capture), nullable, "{class}");
        let mut checker = SubtypeChecker::new(db, ctx.view);
        assert_eq!(checker.is_subtype(capture, any), !nullable, "{class}");
    }
}

#[test]
fn a_java_star_capture_is_bounded_by_object_or_the_declared_intersection() {
    let (db, file) = crate::support::java(
        "class Host { void anchor() {} }
         interface J1 {}
         interface J2 {}
         class JMulti<E extends J1 & J2> {}
         class JBox<E> {}",
    );
    let db = db.db();
    let ctx = context(db, file, 0);
    let upper = |class| {
        let star = applied(db, named(db, class), &[TypeArg::Star]);
        bounds(db, argument(db, capture_java_type(&ctx, star, SITE), 0)).0
    };
    assert!(upper("JBox").is_bare(db, WellKnownType::JavaLangObject));
    let declared = both(db, plain(db, "J1"), plain(db, "J2"), Nullability::Unknown);
    assert_eq!(upper("JMulti"), declared.with_nullability_stripped(db));
}
