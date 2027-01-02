// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Capture conversion of the wildcards of a Java type (JLS 5.1.10).

use vlie_hir_queries::Expr;
use vlie_inference_context::InferenceContext;
use vlie_inference_context::utils::capture_at_expression;
use vlie_inference_context::utils::capture_java_type;
use vlie_salsa::Db;
use vlie_salsa::SourceFile;
use vlie_salsa::TestDb;
use vlie_type_model::CaptureSite;
use vlie_type_model::Nullability;
use vlie_type_model::PrimitiveType;
use vlie_type_model::Type;
use vlie_type_model::TypeArg;
use vlie_type_model::TypeKind;

use super::argument;
use super::both;
use super::bounds;
use super::named;
use super::plain;
use crate::support::context;
use crate::support::expr_where;
use crate::support::java;
use crate::utils::applied;
use crate::utils::missing_class;
use crate::utils::parameter;

const CLASSES: &str = "
    class Reader { int read() { return 1; } }
    class Animal {}
    class Dog extends Animal {}
    interface Tagged {}
    class Box<T> {}
    class Zoo<T extends Animal> {}
    class Pen<T extends Animal & Tagged> {}
    class Self<T extends Self<T>> {}
    class Shape<S, P> {}
    class Show<S extends Shape<S, P>, P extends Box<S>> {}
    class Later<A, B extends Box<A>> {}
    class Earlier<B extends Box<A>, A> {}
    class Raw<T extends Box> {}
    class Outer<X> { class Inner<Y> {} }";

const SITE: CaptureSite = CaptureSite::Receiver;

fn reader() -> (TestDb, SourceFile) {
    java(CLASSES)
}

/// `name<args>`, captured by the reader.
fn captured<'db>(ctx: &InferenceContext<'db>, name: &str, args: &[TypeArg<'db>]) -> Type<'db> {
    capture_java_type(ctx, applied(ctx.db, named(ctx.db, name), args), SITE)
}

/// A Java capture's bounds are types without a nullness (JLS 4.11).
fn platform<'db>(db: &'db dyn Db, ty: Type<'db>) -> Type<'db> {
    ty.with_nullability_stripped(db)
}

fn object(db: &dyn Db) -> Type<'_> {
    applied(db, missing_class(db, "java.lang", "Object"), &[])
}

#[test]
fn a_wildcard_meets_its_bound_with_the_declared_one() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    let [animal, dog, tagged] = ["Animal", "Dog", "Tagged"].map(|name| plain(db, name));
    let object = object(db);
    let tagged_animal = both(db, tagged, animal, Nullability::Unknown);
    for (class, wildcard, upper, lower) in [
        ("Box", TypeArg::Star, object, None),
        ("Box", TypeArg::Covariant(dog), dog, None),
        ("Box", TypeArg::Contravariant(dog), object, Some(dog)),
        ("Zoo", TypeArg::Star, animal, None),
        ("Zoo", TypeArg::Covariant(dog), dog, None),
        ("Zoo", TypeArg::Covariant(animal), animal, None),
        ("Zoo", TypeArg::Covariant(object), animal, None),
        ("Zoo", TypeArg::Covariant(tagged), tagged_animal, None),
        ("Zoo", TypeArg::Contravariant(dog), animal, Some(dog)),
    ] {
        let message = format!("{class}<{wildcard:?}>");
        let capture = argument(db, captured(&ctx, class, &[wildcard]), 0);
        let expected = (platform(db, upper), lower.map(|ty| platform(db, ty)));
        assert_eq!(bounds(db, capture), expected, "{message}");
        assert_eq!(capture.nullability(db), Nullability::Unknown, "{message}");
        let TypeKind::Captured {
            owner, index, site, ..
        } = capture.kind(db)
        else {
            panic!("{message} must be a capture");
        };
        assert_eq!((*owner, *index), (named(db, class), 0), "{message}");
        assert_eq!(*site, SITE, "{message}");
    }
}

#[test]
fn the_bounds_of_a_java_capture_have_no_nullness() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    let dog = plain(db, "Dog");
    let boxed = |arg| applied(db, named(db, "Box"), &[TypeArg::Invariant(arg)]);
    for written in [dog, dog.or_null(db), boxed(dog).or_null(db)] {
        let extends = argument(db, captured(&ctx, "Box", &[TypeArg::Covariant(written)]), 0);
        assert_eq!(bounds(db, extends).0, platform(db, written));
        let sup = argument(
            db,
            captured(&ctx, "Box", &[TypeArg::Contravariant(written)]),
            0,
        );
        assert_eq!(bounds(db, sup).1, Some(platform(db, written)));
    }
}

/// javac's `Types.capture` makes a capture whose two bounds are one type that
/// type, so a `Box<? super Object>` takes a `Box<Object>`.
#[test]
fn a_lower_bound_equal_to_the_upper_one_is_the_argument_itself() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    for (class, bound) in [("Box", object(db)), ("Zoo", plain(db, "Animal"))] {
        let given = captured(&ctx, class, &[TypeArg::Contravariant(bound)]);
        assert_eq!(argument(db, given, 0), platform(db, bound), "{class}");
    }
}

#[test]
fn a_type_without_a_wildcard_is_its_own_capture() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    let boxed = named(db, "Box");
    let dog = plain(db, "Dog");
    let wild = applied(db, boxed, &[TypeArg::Star]);
    for ty in [
        dog,
        applied(db, boxed, &[TypeArg::Invariant(dog)]),
        // Only the type's own arguments are captured, not those inside them.
        applied(db, boxed, &[TypeArg::Invariant(wild)]),
        Type::new(db, TypeKind::Array(wild), Nullability::Unknown),
        Type::new_primitive(db, PrimitiveType::Int),
        parameter(db, boxed, 0, Nullability::Unknown),
        both(db, wild, dog, Nullability::Unknown),
        Type::new_error(db),
    ] {
        assert_eq!(capture_java_type(&ctx, ty, SITE), ty, "{ty:?}");
    }
}

#[test]
fn an_argument_beside_a_wildcard_takes_part_in_its_bound() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    let dog = plain(db, "Dog");
    let given = captured(&ctx, "Later", &[TypeArg::Invariant(dog), TypeArg::Star]);
    assert_eq!(argument(db, given, 0), dog);
    let upper = bounds(db, argument(db, given, 1)).0;
    assert_eq!(argument(db, upper, 0), platform(db, dog));
}

#[test]
fn a_capture_stands_in_the_bounds_of_parameters_on_both_sides() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    for (class, bounding, bounded) in [("Later", 0, 1), ("Earlier", 1, 0)] {
        let given = captured(&ctx, class, &[TypeArg::Star, TypeArg::Star]);
        let upper = bounds(db, argument(db, given, bounded)).0;
        let boxed = platform(
            db,
            applied(
                db,
                named(db, "Box"),
                &[TypeArg::Invariant(argument(db, given, bounding))],
            ),
        );
        assert_eq!(upper, boxed, "{class}");
    }
}

/// javac settles one parameter after another, so an exact argument reaches
/// the bounds of the parameters after it.
#[test]
fn an_exact_argument_reaches_the_bound_of_a_later_parameter() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    let object = object(db);
    let given = captured(
        &ctx,
        "Later",
        &[TypeArg::Contravariant(object), TypeArg::Star],
    );
    assert_eq!(argument(db, given, 0), platform(db, object));
    let upper = bounds(db, argument(db, given, 1)).0;
    assert_eq!(argument(db, upper, 0), platform(db, object));

    let given = captured(
        &ctx,
        "Earlier",
        &[TypeArg::Star, TypeArg::Contravariant(object)],
    );
    assert_eq!(argument(db, given, 1), platform(db, object));
    let upper = bounds(db, argument(db, given, 0)).0;
    let inside = bounds(db, argument(db, upper, 0));
    let object = platform(db, object);
    assert_eq!(inside, (object, Some(object)));
}

#[test]
fn a_self_bounded_capture_is_bounded_by_itself() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    let given = captured(&ctx, "Self", &[TypeArg::Star]);
    let capture = argument(db, given, 0);
    let upper = bounds(db, capture).0;
    let own = applied(db, named(db, "Self"), &[TypeArg::Invariant(capture)]);
    assert_eq!(upper, own.with_top_nullability(db, Nullability::Unknown));
}

#[test]
fn parameters_that_bound_each_other_are_bounded_by_each_others_captures() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    let given = captured(&ctx, "Show", &[TypeArg::Star, TypeArg::Star]);
    let (s, p) = (argument(db, given, 0), argument(db, given, 1));
    let platform = Nullability::Unknown;
    let [by_s, by_p] = [s, p].map(TypeArg::Invariant);
    let shape = applied(db, named(db, "Shape"), &[by_s.clone(), by_p]);
    let boxed = applied(db, named(db, "Box"), &[by_s]);
    assert_eq!(
        bounds(db, s),
        (shape.with_top_nullability(db, platform), None)
    );
    assert_eq!(
        bounds(db, p),
        (boxed.with_top_nullability(db, platform), None)
    );
}

#[test]
fn a_bound_written_raw_stays_raw() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    let given = captured(&ctx, "Raw", &[TypeArg::Star]);
    let upper = bounds(db, argument(db, given, 0)).0;
    assert_eq!(upper, platform(db, plain(db, "Box")));
}

#[test]
fn a_declared_intersection_meets_the_bound_of_the_wildcard() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    let [animal, dog, tagged] = ["Animal", "Dog", "Tagged"].map(|name| plain(db, name));
    let declared = both(db, animal, tagged, Nullability::NotNull);
    let all = TypeKind::Intersection(Box::new([dog, animal, tagged]));
    for (wildcard, upper) in [
        (TypeArg::Star, declared),
        // The declared bound is a subtype of the written one.
        (TypeArg::Covariant(tagged), declared),
        // `Dog` is no `Tagged`, so neither bound is the narrower one. Their
        // intersection has the parts of the declared one as its own (JLS 4.9).
        (
            TypeArg::Covariant(dog),
            Type::new(db, all, Nullability::NotNull),
        ),
    ] {
        let message = format!("{wildcard:?}");
        let given = captured(&ctx, "Pen", &[wildcard]);
        let given = bounds(db, argument(db, given, 0)).0;
        assert_eq!(given, platform(db, upper), "{message}");
    }
}

/// The type an unknown name leaves bounds the capture alone, so no later
/// check reports a second error.
#[test]
fn an_erroneous_wildcard_bound_hides_the_declared_one() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    let error = Type::new_error(db);
    let given = captured(&ctx, "Zoo", &[TypeArg::Covariant(error)]);
    assert_eq!(bounds(db, argument(db, given, 0)), (error, None));
}

#[test]
fn a_capture_keeps_the_outer_type_and_the_nullness_of_the_receiver() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    let dog = TypeArg::Invariant(plain(db, "Dog"));
    let outer = applied(db, named(db, "Outer"), &[dog]);
    let inner = crate::utils::class(db, file, &["Outer", "Inner"]);
    for nullability in [Nullability::NotNull, Nullability::Unknown] {
        let kind = TypeKind::Applied {
            base: inner,
            args: Box::new([TypeArg::Star]),
            outer: Some(outer),
        };
        let given = capture_java_type(&ctx, Type::new(db, kind, nullability), SITE);
        let TypeKind::Applied {
            base, outer: kept, ..
        } = given.kind(db)
        else {
            panic!("a captured class type is one");
        };
        assert_eq!((*base, *kept), (inner, Some(outer)), "{nullability:?}");
        assert_eq!(given.nullability(db), nullability);
    }
}

#[test]
fn each_conversion_makes_captures_of_its_own() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    let wild = applied(db, named(db, "Box"), &[TypeArg::Star]);
    let first = capture_java_type(&ctx, wild, CaptureSite::Argument(0));
    let again = capture_java_type(&ctx, wild, CaptureSite::Argument(0));
    let second = capture_java_type(&ctx, wild, CaptureSite::Argument(1));
    assert_eq!(first, again);
    assert_ne!(first, second);
}

#[test]
fn an_expressions_capture_is_identified_by_the_expression() {
    let (db, file) = reader();
    let db = db.db();
    let ctx = context(db, file, 0);
    let one = expr_where(&ctx, |expr| matches!(expr, Expr::Literal(_)));
    let wild = applied(db, named(db, "Box"), &[TypeArg::Star]);
    let given = argument(db, capture_at_expression(&ctx, one, wild), 0);
    let TypeKind::Captured { site, .. } = given.kind(db) else {
        panic!("the wildcard must be captured");
    };
    assert_eq!(*site, CaptureSite::Expression(one.into_raw().into_u32()));
}

/// Inside the class that declares the parameter its own variable is rigid, and
/// outside it is as well while its bound is compared, so `? extends T` is as
/// narrow as the bound of `T`.
#[test]
fn a_type_variable_is_compared_by_its_bound() {
    let source = "class Animal {}
        class Zoo<T extends Animal> { void inside() {} }
        class Away { <U extends Animal> void outside() {} }";
    let (db, file) = java(source);
    let db = db.db();
    let zoo = named(db, "Zoo");
    let variable = parameter(db, zoo, 0, Nullability::NotNull);
    for index in [0, 1] {
        let ctx = context(db, file, index);
        let given = captured(&ctx, "Zoo", &[TypeArg::Covariant(variable)]);
        let upper = bounds(db, argument(db, given, 0)).0;
        assert_eq!(upper, platform(db, variable), "body {index}");
    }
}
