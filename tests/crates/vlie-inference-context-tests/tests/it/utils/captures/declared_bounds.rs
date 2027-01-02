// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The bound a declaration gives the capture of an argument, with the
//! receiver's arguments in place of its type parameters.

use vlie_inference_context::InferenceContext;
use vlie_inference_context::utils::CaptureMode;
use vlie_inference_context::utils::star_capture_bound_in_mode;
use vlie_salsa::Db;
use vlie_salsa::TestDb;
use vlie_salsa::WellKnownType;
use vlie_type_model::Nullability;
use vlie_type_model::Type;
use vlie_type_model::TypeArg;
use vlie_type_model::TypeKind;
use vlie_type_views::kotlin_view::builtin;

use super::both;
use super::named;
use super::plain;
use crate::support::context;
use crate::support::java;
use crate::support::kotlin;
use crate::utils::applied;
use crate::utils::missing_class;
use crate::utils::parameter;

/// The Java bound of parameter `index` of `class<args>`, without nullness.
fn java_bound<'db>(
    ctx: &InferenceContext<'db>,
    class: &str,
    index: u16,
    args: &[TypeArg<'db>],
) -> Type<'db> {
    let owner = named(ctx.db, class);
    star_capture_bound_in_mode(ctx, owner, index, args, CaptureMode::Java)
        .with_nullability_stripped(ctx.db)
}

/// What each argument of `T` makes of the one argument of the bound `Box<..>`
/// that names `T`.
#[test]
fn an_argument_takes_the_place_of_a_parameter_in_a_bounds_argument() {
    let (db, file) = java(
        "class Reader { void read() {} }
         class Dog {}
         class Box<T> {}
         class Exact<T, U extends Box<T>> {}
         class Extends<T, U extends Box<? extends T>> {}
         class Super<T, U extends Box<? super T>> {}",
    );
    let db = db.db();
    let ctx = context(db, file, 0);
    let boxed = named(db, "Box");
    let dog = plain(db, "Dog");
    let [exact, extends, sup] = [
        TypeArg::Invariant(dog),
        TypeArg::Covariant(dog),
        TypeArg::Contravariant(dog),
    ];
    let star = TypeArg::Star;
    for (class, given) in [
        ("Exact", [&exact, &extends, &sup, &star, &star]),
        ("Extends", [&extends, &extends, &star, &star, &star]),
        ("Super", [&sup, &star, &sup, &star, &star]),
    ] {
        let arguments: [&[TypeArg<'_>]; 5] = [
            &[exact.clone(), star.clone()],
            &[extends.clone(), star.clone()],
            &[sup.clone(), star.clone()],
            &[star.clone(), star.clone()],
            // A raw receiver has no argument, which is as good as `?`.
            &[],
        ];
        for (arguments, expected) in arguments.into_iter().zip(given) {
            let expected = applied(db, boxed, std::slice::from_ref(expected));
            assert_eq!(
                java_bound(&ctx, class, 1, arguments),
                expected.with_nullability_stripped(db),
                "{class}{arguments:?}"
            );
        }
    }
}

#[test]
fn an_argument_takes_the_place_of_a_parameter_that_is_the_bound() {
    let (db, file) = java(
        "class Reader { void read() {} }
         class Dog {}
         class Top<T, U extends T> {}",
    );
    let db = db.db();
    let ctx = context(db, file, 0);
    let dog = plain(db, "Dog").with_nullability_stripped(db);
    let object = applied(db, missing_class(db, "java.lang", "Object"), &[]);
    let object = object.with_nullability_stripped(db);
    for (argument, expected) in [
        (TypeArg::Invariant(dog), dog),
        (TypeArg::Covariant(dog), dog),
        (TypeArg::Contravariant(dog), object),
        (TypeArg::Star, object),
    ] {
        let given = java_bound(&ctx, "Top", 1, &[argument.clone(), TypeArg::Star]);
        assert_eq!(given, expected, "{argument:?}");
    }
    assert_eq!(java_bound(&ctx, "Top", 1, &[]), object);
}

#[test]
fn a_parameter_is_replaced_at_every_depth_of_a_bound() {
    let (db, file) = java(
        "class Reader { void read() {} }
         class Dog {}
         class Box<T> {}
         class Outer<X> { class Inner<Y> {} }
         class Nested<T, U extends Box<Box<T>>> {}
         class Wild<T, U extends Box<? extends Box<T>>> {}
         class Lower<T, U extends Box<? super Box<T>>> {}
         class Array<T, U extends Box<T[]>> {}
         class Open<T, U extends Box<?>> {}
         class Member<T, U extends Outer<T>.Inner<T>> {}",
    );
    let db = db.db();
    let ctx = context(db, file, 0);
    let dog = TypeArg::Invariant(plain(db, "Dog"));
    let of = |arg| applied(db, named(db, "Box"), &[arg]);
    let inner = of(dog.clone());
    let array = Type::new(db, TypeKind::Array(plain(db, "Dog")), Nullability::Unknown);
    let member = TypeKind::Applied {
        base: crate::utils::class(db, file, &["Outer", "Inner"]),
        args: Box::new([dog.clone()]),
        outer: Some(applied(db, named(db, "Outer"), std::slice::from_ref(&dog))),
    };
    for (class, expected) in [
        ("Nested", of(TypeArg::Invariant(inner))),
        ("Wild", of(TypeArg::Covariant(inner))),
        ("Lower", of(TypeArg::Contravariant(inner))),
        ("Array", of(TypeArg::Invariant(array))),
        ("Open", of(TypeArg::Star)),
        ("Member", Type::new(db, member, Nullability::Unknown)),
    ] {
        let given = java_bound(&ctx, class, 1, &[dog.clone(), TypeArg::Star]);
        assert_eq!(given, expected.with_nullability_stripped(db), "{class}");
    }
}

/// The innermost argument of `ty`, which has one argument at each level, and
/// the number of its levels.
fn innermost<'db>(db: &'db dyn Db, mut ty: Type<'db>) -> (Type<'db>, usize) {
    let mut levels = 0;
    while let TypeKind::Applied { args, .. } = ty.kind(db) {
        let [TypeArg::Invariant(inner)] = args[..] else {
            break;
        };
        ty = inner;
        levels += 1;
    }
    (ty, levels)
}

#[test]
fn a_bound_is_followed_sixty_four_levels_deep() {
    for (levels, replaced) in [(64, true), (65, false)] {
        let bound = format!("{}T{}", "Box<".repeat(levels), ">".repeat(levels));
        let (db, file) = java(&format!(
            "class Reader {{ void read() {{}} }}
             class Dog {{}}
             class Box<T> {{}}
             class Deep<T, U extends {bound}> {{}}"
        ));
        let db = db.db();
        let ctx = context(db, file, 0);
        let dog = plain(db, "Dog").with_nullability_stripped(db);
        let given = java_bound(&ctx, "Deep", 1, &[TypeArg::Invariant(dog)]);
        let (argument, depth) = innermost(db, given);
        assert_eq!(depth, levels);
        let variable = parameter(db, named(db, "Deep"), 0, Nullability::Unknown);
        let expected = if replaced { dog } else { variable };
        assert_eq!(argument, expected, "{levels} levels");
    }
}

#[test]
fn a_parameter_of_another_class_is_none_of_the_receivers() {
    let (db, file) = java(
        "class Reader { void read() {} }
         class Dog {}
         class Box<T> {}
         class Around<X> { class Within<T, U extends Box<X>> {} }",
    );
    let db = db.db();
    let ctx = context(db, file, 0);
    let within = crate::utils::class(db, file, &["Around", "Within"]);
    let dog = TypeArg::Invariant(plain(db, "Dog"));
    let args = [dog.clone(), dog];
    let given = star_capture_bound_in_mode(&ctx, within, 1, &args, CaptureMode::Java);
    let variable = parameter(db, named(db, "Around"), 0, Nullability::Unknown);
    let expected = applied(db, named(db, "Box"), &[TypeArg::Invariant(variable)]);
    assert_eq!(
        given.with_nullability_stripped(db),
        expected.with_nullability_stripped(db)
    );
}

#[test]
fn a_parameter_without_a_usable_bound_is_bounded_by_the_top_class() {
    let source = "class Reader { void read() {} } class Free<T> {} class Lost<T extends Gone> {}";
    let (db, file) = java(source);
    let db = db.db();
    let ctx = context(db, file, 0);
    let object = applied(db, missing_class(db, "java.lang", "Object"), &[]);
    let object = object.with_nullability_stripped(db);
    let star = [TypeArg::Star];
    assert_eq!(java_bound(&ctx, "Free", 0, &star), object);
    assert_eq!(
        java_bound(&ctx, "Free", 9, &star),
        object,
        "no such parameter"
    );
    let missing = missing_class(db, "gone", "Gone");
    let given = star_capture_bound_in_mode(&ctx, missing, 0, &star, CaptureMode::Java);
    assert_eq!(given.with_nullability_stripped(db), object);
}

#[test]
fn the_top_bound_of_a_kotlin_parameter_takes_null() {
    let mut db = TestDb::new();
    let (reader, _) = db.add_kotlin("fun read() {}\nclass Free<T>\nclass Top<T, U : T>");
    db.add_java("class JavaFree<T> {}");
    db.seal_workspace();
    let db = db.db();
    let ctx = context(db, reader, 0);
    let any = builtin(db, ctx.view, "Any").or_null(db);
    let bound = |class, index| {
        let args = [TypeArg::Star, TypeArg::Star];
        star_capture_bound_in_mode(&ctx, named(db, class), index, &args, CaptureMode::Kotlin)
    };
    assert_eq!(bound("Free", 0), any);
    assert_eq!(bound("Top", 1), any);
    let java = bound("JavaFree", 0);
    assert!(java.is_bare(db, WellKnownType::KotlinAny));
    assert_ne!(java.nullability(db), Nullability::Nullable);
}

#[test]
fn several_bounds_take_null_together_only() {
    let (db, file) = kotlin(
        "fun read() {}
         interface A
         interface B
         class Strict<T> where T : A, T : B
         class Mixed<T> where T : A?, T : B
         class Open<T> where T : A?, T : B?",
    );
    let db = db.db();
    let ctx = context(db, file, 0);
    let (a, b) = (plain(db, "A"), plain(db, "B"));
    let (not_null, nullable) = (Nullability::NotNull, Nullability::Nullable);
    for (class, expected) in [
        ("Strict", both(db, a, b, not_null)),
        ("Mixed", both(db, a.or_null(db), b, not_null)),
        ("Open", both(db, a.or_null(db), b.or_null(db), nullable)),
    ] {
        let given = star_capture_bound_in_mode(
            &ctx,
            named(db, class),
            0,
            &[TypeArg::Star],
            CaptureMode::Kotlin,
        );
        assert_eq!(given, expected, "{class}");
    }
}
