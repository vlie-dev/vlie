// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the flags and the questions about a type's own kind answer.

use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId, WellKnownType};
use vlie_type_model::{
    CaptureSite, InferVarId, IntegerConstant, Nullability, PrimitiveType, Type, TypeArg, TypeFlags,
    TypeKind, WarningEnhancementOrigin,
};

use super::{applied, captured, class, class_id, holders, infer_var, not_null, param};

/// Every flag, with a type that has it alone.
fn flagged(db: &dyn vlie_salsa::Db) -> Vec<(TypeFlags, Type<'_>)> {
    let plain = class(db, "S", []);
    let platform = plain.with_top_nullability(db, Nullability::Unknown);
    let origin = WarningEnhancementOrigin::JavaAnnotation;
    vec![
        (TypeFlags::HAS_INFER_VAR, infer_var(db)),
        (
            TypeFlags::HAS_TRANSIENT_CAPTURE,
            captured(db, CaptureSite::Receiver, plain, None),
        ),
        (TypeFlags::HAS_ERROR, Type::new_error(db)),
        (TypeFlags::HAS_TYPE_PARAM, param(db, 0)),
        (
            TypeFlags::HAS_JAVA_TYPE,
            Type::new_primitive(db, PrimitiveType::Int),
        ),
        (
            TypeFlags::HAS_ENHANCED_FOR_WARNING,
            plain.with_warning_enhancement(db, plain.or_null(db), origin),
        ),
        (TypeFlags::HAS_PLATFORM_NULLABILITY, platform),
    ]
}

#[test]
fn a_flag_reaches_every_type_that_holds_the_part() {
    let db = TestDb::default();
    let db = db.db();
    let plain = class(db, "S", []);
    for (flag, part) in flagged(db) {
        assert_eq!(part.flags(db), flag, "{part:?}");
        for (place, holder) in holders(db, part, plain) {
            let array = if place == "array element" {
                TypeFlags::HAS_JAVA_TYPE
            } else {
                TypeFlags::NONE
            };
            assert_eq!(holder.flags(db), flag | array, "{place} of {part:?}");
        }
    }
    for (place, holder) in holders(db, plain, plain) {
        let is_array = place == "array element";
        assert_eq!(holder.has_java_type(db), is_array, "{place}");
        assert_eq!(holder.flags(db) == TypeFlags::NONE, !is_array, "{place}");
    }
}

#[test]
fn each_question_reads_its_own_flag() {
    let db = TestDb::default();
    let db = db.db();
    for (i, (_, ty)) in flagged(db).into_iter().enumerate() {
        let answers = [
            ty.has_infer_var(db),
            ty.has_transient_capture(db),
            ty.has_error(db),
            ty.has_type_param(db),
            ty.has_java_type(db),
            ty.has_enhanced_for_warning(db),
            ty.contains_platform_nullability(db),
        ];
        for (question, answer) in answers.into_iter().enumerate() {
            assert_eq!(answer, question == i, "question {question} of {ty:?}");
        }
        assert_eq!(ty.has_solver_state(db), i < 2, "{ty:?}");
    }
}

/// Only the capture of an expression's own type outlives an invocation.
#[test]
fn every_capture_but_an_expressions_is_transient() {
    let db = TestDb::default();
    let db = db.db();
    let bound = class(db, "S", []);
    for site in [
        CaptureSite::Receiver,
        CaptureSite::ExtensionReceiver(0),
        CaptureSite::Argument(0),
        CaptureSite::MethodReference(0),
        CaptureSite::JoinedArgument(0),
        CaptureSite::Resolution(InferVarId::new(0)),
    ] {
        let capture = captured(db, site, bound, None);
        assert!(capture.has_transient_capture(db), "{site:?}");
    }
    let of_expression = captured(db, CaptureSite::Expression(0), bound, None);
    assert_eq!(of_expression.flags(db), TypeFlags::NONE);
}

#[test]
fn captures_of_two_sites_are_two_types() {
    let db = TestDb::default();
    let db = db.db();
    let bound = class(db, "S", []);
    let at = |site| captured(db, site, bound, None);
    assert_eq!(at(CaptureSite::Argument(1)), at(CaptureSite::Argument(1)));
    assert_ne!(at(CaptureSite::Argument(1)), at(CaptureSite::Argument(2)));
    assert_ne!(
        at(CaptureSite::Argument(1)),
        at(CaptureSite::MethodReference(1))
    );
}

/// A class is one of `java.lang` by its package, not by how the package's
/// name begins.
#[test]
fn a_class_of_java_lang_or_below_is_a_java_type() {
    let db = TestDb::default();
    let db = db.db();
    for (package, expected) in [
        ("java.lang", true),
        ("java.lang.reflect", true),
        ("java.language", false),
        ("java.lang2.reflect", false),
        ("java.util", false),
        ("my.java.lang", false),
        ("java", false),
        ("", false),
    ] {
        let ty = applied(db, class_id(db, package, "C"), [], None);
        assert_eq!(ty.has_java_type(db), expected, "{package}");
    }
    for ty in [
        Type::new_unit(db),
        Type::new_primitive(db, PrimitiveType::Boolean),
    ] {
        assert!(ty.has_java_type(db), "{ty:?}");
    }
}

/// The language defines `kotlin.Unit` and the classes of its literals, so
/// without the standard library they aren't errors. Every other class is.
#[test]
fn an_unresolved_class_is_an_error_unless_the_language_defines_it() {
    let db = TestDb::default();
    let db = db.db();
    let unresolved = |package, path: &[&str]| {
        let fqn = FqName::from_segments(package, path);
        applied(db, TypeId::new(db, DeclOrigin::Error, fqn), [], None)
    };
    for name in [
        "Unit", "Boolean", "Byte", "Short", "Int", "Long", "Float", "Double", "Char",
    ] {
        assert!(!unresolved("kotlin", &[name]).has_error(db), "{name}");
        assert!(unresolved("p", &[name]).has_error(db), "{name}");
    }
    for name in ["String", "UInt", "Any", "Nothing", "Integer", "int"] {
        assert!(unresolved("kotlin", &[name]).has_error(db), "{name}");
    }
    assert!(unresolved("kotlin", &["Int", "Companion"]).has_error(db));
}

/// A reader of the platform nullability asks about the type itself, and the
/// enhanced type isn't a part of it. Every other fact about it counts.
#[test]
fn an_enhancements_platform_nullability_is_not_the_types_own() {
    let db = TestDb::default();
    let db = db.db();
    let plain = class(db, "S", []);
    let origin = WarningEnhancementOrigin::JavaAnnotation;
    let platform = plain.with_top_nullability(db, Nullability::Unknown);
    let ty = plain.with_warning_enhancement(db, platform, origin);
    assert_eq!(ty.flags(db), TypeFlags::HAS_ENHANCED_FOR_WARNING);
    let ty = plain.with_warning_enhancement(db, param(db, 0), origin);
    assert!(ty.has_type_param(db));
}

#[test]
fn an_integer_constant_and_the_bottom_type_carry_no_flag() {
    let db = TestDb::default();
    let db = db.db();
    let constant = IntegerConstant {
        value: Some(1),
        unsigned: false,
    };
    for ty in [
        not_null(db, TypeKind::IntegerLiteral(constant)),
        Type::new_never(db, Nullability::NotNull),
        Type::null_type(db),
    ] {
        assert_eq!(ty.flags(db), TypeFlags::NONE, "{ty:?}");
    }
    assert!(Type::java_null_type(db).contains_platform_nullability(db));
}

#[test]
fn nothing_is_the_bottom_type_or_the_class_that_names_it() {
    let db = TestDb::default();
    let db = db.db();
    let class = |package, name| applied(db, class_id(db, package, name), [], None);
    let never = |nullability| Type::new_never(db, nullability);
    for nothing in [never(Nullability::NotNull), class("kotlin", "Nothing")] {
        assert!(nothing.is_nothing(db));
        assert!(!nothing.is_nullable_nothing(db));
        let nullable = nothing.or_null(db);
        assert!(nullable.is_nullable_nothing(db));
        assert!(!nullable.is_nothing(db));
        // Java's `null` is neither.
        let platform = nothing.with_top_nullability(db, Nullability::Unknown);
        assert!(!platform.is_nothing(db) && !platform.is_nullable_nothing(db));
    }
    for other in [
        class("p", "Nothing"),
        class("kotlin", "Any"),
        Type::new_unit(db),
    ] {
        assert!(!other.is_nothing(db), "{other:?}");
        assert!(!other.or_null(db).is_nullable_nothing(db), "{other:?}");
    }
}

#[test]
fn a_bare_type_keeps_its_answer_at_any_nullability_and_enclosing_type() {
    let db = TestDb::default();
    let db = db.db();
    let object = applied(db, class_id(db, "java.lang", "Object"), [], None);
    for nullability in [Nullability::Nullable, Nullability::Unknown] {
        let ty = object.with_top_nullability(db, nullability);
        assert!(ty.is_bare(db, WellKnownType::JavaLangObject));
    }
    let star = applied(db, class_id(db, "java.util", "List"), [TypeArg::Star], None);
    assert!(!star.is_bare(db, WellKnownType::JavaUtilList));
}

/// `T & Any` is settled only in that shape: with `Any` second and bare, and
/// two parts.
#[test]
fn other_intersections_stay_as_they_are_written() {
    let db = TestDb::default();
    let db = db.db();
    let any = applied(db, class_id(db, "kotlin", "Any"), [], None);
    let string = class(db, "S", []);
    let run = class(db, "Run", []);
    fn of<'db>(parts: &[Type<'db>]) -> TypeKind<'db> {
        TypeKind::Intersection(parts.into())
    }
    for parts in [
        vec![any, string],
        vec![string, run],
        vec![string, any, run],
        vec![string],
        vec![],
    ] {
        assert_eq!(*not_null(db, of(&parts)).kind(db), of(&parts), "{parts:?}");
    }
    assert_eq!(not_null(db, of(&[string, any])), string);
}

/// The variables of an invocation and of a capture are type variables, as a
/// declared parameter is.
#[test]
fn a_definitely_non_null_type_is_kept_for_each_kind_of_variable() {
    let db = TestDb::default();
    let db = db.db();
    let any = applied(db, class_id(db, "kotlin", "Any"), [], None);
    let capture = captured(db, CaptureSite::Receiver, class(db, "S", []), None);
    for variable in [param(db, 0), infer_var(db), capture] {
        let kind = TypeKind::Intersection(Box::new([variable, any]));
        assert_eq!(*not_null(db, kind.clone()).kind(db), kind);
        let platform = Type::new(db, kind.clone(), Nullability::Unknown);
        assert_eq!(*platform.kind(db), kind);
        assert_eq!(
            Type::new(db, kind, Nullability::Nullable),
            variable.or_null(db)
        );
    }
}
