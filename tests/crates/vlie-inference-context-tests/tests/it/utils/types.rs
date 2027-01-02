// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The types both languages know by name, the primitive a type stands for, and
//! the types no message can print.

use vlie_declaration_index::ClassViewKey;
use vlie_inference_context::utils::has_unprintable_type;
use vlie_inference_context::utils::is_never;
use vlie_inference_context::utils::is_string;
use vlie_inference_context::utils::java_class_type;
use vlie_inference_context::utils::java_get_class_type;
use vlie_inference_context::utils::java_lang_type;
use vlie_inference_context::utils::number;
use vlie_inference_context::utils::object_type;
use vlie_inference_context::utils::string_type;
use vlie_inference_context::utils::unboxed_primitive;
use vlie_inference_context::utils::unboxed_primitive_infer;
use vlie_inference_context::utils::well_known_type_id;
use vlie_salsa::Db;
use vlie_salsa::DeclOrigin;
use vlie_salsa::FqName;
use vlie_salsa::TestDb;
use vlie_salsa::TypeId;
use vlie_type_model::CaptureBounds;
use vlie_type_model::CaptureSite;
use vlie_type_model::InferTy;
use vlie_type_model::InferVarFlavour;
use vlie_type_model::InferVarId;
use vlie_type_model::Nullability;
use vlie_type_model::PrimitiveType;
use vlie_type_model::Type;
use vlie_type_model::TypeArg;
use vlie_type_model::TypeKind;
use vlie_type_views::kotlin_view::builtin;

use super::applied;
use super::missing_class;
use super::parameter;
use crate::support::context;
use crate::support::java;
use crate::support::kotlin;

fn primitive(db: &dyn Db, primitive: PrimitiveType) -> Type<'_> {
    Type::new(db, TypeKind::Primitive(primitive), Nullability::NotNull)
}

fn variable(db: &dyn Db) -> Type<'_> {
    let kind = TypeKind::InferVar {
        id: InferVarId::new(7),
        flavour: InferVarFlavour::Invocation,
    };
    Type::new(db, kind, Nullability::NotNull)
}

#[test]
fn a_class_of_java_lang_is_the_one_the_view_declares() {
    let mut db = TestDb::new();
    let (library, library_id) = db.add_java("package java.lang; public class Integer {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, library_id);
    let declared = TypeId::new(
        db,
        DeclOrigin::Source(library.file_id(db)),
        FqName::from_segments("java.lang", &["Integer"]),
    );
    assert_eq!(well_known_type_id(db, view, "Integer"), declared);
    assert_eq!(
        java_lang_type(db, view, "Integer"),
        applied(db, declared, &[])
    );
}

#[test]
fn a_class_of_java_lang_that_no_view_has_keeps_its_name() {
    let (db, file) = java("class A {}");
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let missing = missing_class(db, "java.lang", "Integer");
    assert_eq!(well_known_type_id(db, view, "Integer"), missing);
    assert_eq!(
        java_lang_type(db, view, "Integer"),
        applied(db, missing, &[])
    );
}

#[test]
fn the_string_and_the_top_class_are_those_of_the_readers_language() {
    let (db, file) = java("class A {}");
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let java_lang = |name| applied(db, missing_class(db, "java.lang", name), &[]);
    assert_eq!(string_type(db, view), java_lang("String"));
    assert_eq!(object_type(db, view), java_lang("Object"));

    let (db, file) = kotlin("class A");
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    for (ty, name) in [
        (string_type(db, view), "kotlin.String"),
        (object_type(db, view), "kotlin.Any"),
    ] {
        let TypeKind::Applied { base, args, outer } = ty.kind(db) else {
            panic!("{name} must be a class");
        };
        assert_eq!(base.fqn(db).display(), name);
        assert!(args.is_empty() && outer.is_none(), "{name}");
        assert_eq!(ty.nullability(db), Nullability::NotNull, "{name}");
    }
}

#[test]
fn a_class_literal_names_its_type_exactly_and_get_class_bounds_it() {
    let (db, file) = java("class A {}");
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let class = missing_class(db, "java.lang", "Class");
    let of = string_type(db, view);
    assert_eq!(
        java_class_type(db, view, of),
        applied(db, class, &[TypeArg::Invariant(of)])
    );
    assert_eq!(
        java_get_class_type(db, view, of),
        applied(db, class, &[TypeArg::Covariant(of)])
    );
}

#[test]
fn only_the_string_class_of_either_language_is_a_string() {
    let (db, file) = kotlin("class String");
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let java_string = applied(db, missing_class(db, "java.lang", "String"), &[]);
    let kotlin_string = builtin(db, view, "String");
    for string in [java_string, kotlin_string, kotlin_string.or_null(db)] {
        assert!(is_string(db, string), "{string:?}");
    }
    let own = super::class(db, file, &["String"]);
    for other in [
        applied(db, own, &[]),
        builtin(db, view, "Any"),
        builtin(db, view, "CharSequence"),
        primitive(db, PrimitiveType::Char),
        Type::new(db, TypeKind::Array(java_string), Nullability::NotNull),
        Type::new_error(db),
    ] {
        assert!(!is_string(db, other), "{other:?}");
    }
}

/// Each primitive type with its wrapper of `java.lang` and its Kotlin class.
const PRIMITIVES: [(PrimitiveType, &str, &str); 8] = [
    (PrimitiveType::Boolean, "Boolean", "Boolean"),
    (PrimitiveType::Byte, "Byte", "Byte"),
    (PrimitiveType::Short, "Short", "Short"),
    (PrimitiveType::Char, "Character", "Char"),
    (PrimitiveType::Int, "Integer", "Int"),
    (PrimitiveType::Long, "Long", "Long"),
    (PrimitiveType::Float, "Float", "Float"),
    (PrimitiveType::Double, "Double", "Double"),
];

#[test]
fn a_primitive_and_its_wrapper_unbox_to_it() {
    let (db, _) = java("class A {}");
    let db = db.db();
    for (expected, wrapper, _) in PRIMITIVES {
        let wrapper = applied(db, missing_class(db, "java.lang", wrapper), &[]);
        for ty in [primitive(db, expected), wrapper, wrapper.or_null(db)] {
            assert_eq!(unboxed_primitive(db, ty), Some(expected), "{ty:?}");
            let inferred = InferTy::Resolved(ty);
            assert_eq!(
                unboxed_primitive_infer(db, &inferred),
                Some(expected),
                "{ty:?}"
            );
            assert_eq!(number(db, &inferred), Some(expected), "{ty:?}");
        }
    }
}

#[test]
fn a_kotlin_class_stands_for_a_primitive_that_no_unboxing_gives() {
    let (db, file) = kotlin("class A");
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    for (expected, _, class) in PRIMITIVES {
        let ty = builtin(db, view, class);
        assert_eq!(unboxed_primitive(db, ty), None, "{class}");
        assert_eq!(
            number(db, &InferTy::Resolved(ty)),
            Some(expected),
            "{class}"
        );
    }
}

#[test]
fn a_type_that_stands_for_no_primitive_unboxes_to_none() {
    let (db, file) = kotlin("class Int");
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let own = applied(db, super::class(db, file, &["Int"]), &[]);
    let object = applied(db, missing_class(db, "java.lang", "Object"), &[]);
    let text = builtin(db, view, "String");
    let array = Type::new(
        db,
        TypeKind::Array(primitive(db, PrimitiveType::Int)),
        Nullability::NotNull,
    );
    for ty in [own, object, text, array, Type::new_error(db)] {
        assert_eq!(unboxed_primitive(db, ty), None, "{ty:?}");
        assert_eq!(number(db, &InferTy::Resolved(ty)), None, "{ty:?}");
    }
}

/// javac's `Types.unboxedType` reads a captured variable through its upper
/// bound, so the value of a `List<? extends Integer>` unboxes.
#[test]
fn a_capture_unboxes_as_its_upper_bound() {
    let (db, file) = java("class Box<T> {}");
    let db = db.db();
    let integer = applied(db, missing_class(db, "java.lang", "Integer"), &[]);
    let object = applied(db, missing_class(db, "java.lang", "Object"), &[]);
    for (upper, lower, expected) in [
        (integer, None, Some(PrimitiveType::Int)),
        (object, Some(integer), None),
    ] {
        let bounds = CaptureBounds {
            index: 0,
            upper,
            lower,
        };
        let capture = Type::capture_group(
            db,
            super::class(db, file, &["Box"]),
            CaptureSite::Receiver,
            &[bounds],
            Nullability::Unknown,
        )[0];
        assert_eq!(unboxed_primitive(db, capture), expected, "{upper:?}");
    }
}

#[test]
fn a_literal_has_the_primitive_type_its_suffix_writes() {
    let (db, file) = java("class A { void m() {} }");
    let db = db.db();
    let mut ctx = context(db, file, 0);
    for (literal, expected) in [
        (InferTy::IntLiteral, Some(PrimitiveType::Int)),
        (InferTy::LongLiteral, Some(PrimitiveType::Long)),
        (InferTy::FloatLiteral, Some(PrimitiveType::Float)),
        (InferTy::DoubleLiteral, Some(PrimitiveType::Double)),
        (ctx.table.fresh_var(), None),
    ] {
        assert_eq!(
            unboxed_primitive_infer(db, &literal),
            expected,
            "{literal:?}"
        );
        assert_eq!(number(db, &literal), expected, "{literal:?}");
    }
}

#[test]
fn only_a_non_null_nothing_never_completes() {
    let (db, file) = kotlin("fun f() {}");
    let db = db.db();
    let ctx = context(db, file, 0);
    let nothing = builtin(db, ctx.view, "Nothing");
    let never = Type::new_never(db, Nullability::NotNull);
    for ty in [nothing, never] {
        assert!(is_never(&ctx, &InferTy::Resolved(ty)), "{ty:?}");
    }
    for ty in [
        nothing.or_null(db),
        Type::null_type(db),
        Type::new_never(db, Nullability::Unknown),
        Type::new_error(db),
        builtin(db, ctx.view, "Any"),
    ] {
        assert!(!is_never(&ctx, &InferTy::Resolved(ty)), "{ty:?}");
    }
    assert!(!is_never(&ctx, &InferTy::IntLiteral));
}

#[test]
fn an_error_or_a_variable_at_any_depth_is_unprintable() {
    let (db, file) = kotlin("class Box<T>");
    let db = db.db();
    let boxed = |arg| {
        let class = super::class(db, file, &["Box"]);
        applied(db, class, &[TypeArg::Covariant(arg)])
    };
    for part in [Type::new_error(db), variable(db)] {
        for ty in [part, boxed(part), boxed(boxed(part))] {
            assert!(has_unprintable_type(db, ty), "{ty:?}");
        }
    }
}

#[test]
fn a_class_known_by_its_name_alone_is_printable() {
    let (db, file) = kotlin("class Box<T>");
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let class = super::class(db, file, &["Box"]);
    let modeled = builtin(db, view, "String");
    let missing = applied(db, missing_class(db, "java.lang", "Integer"), &[]);
    assert!(missing.has_error(db), "the missing class is unresolved");
    for part in [
        modeled,
        missing,
        parameter(db, class, 0, Nullability::NotNull),
    ] {
        let boxed = applied(db, class, &[TypeArg::Invariant(part)]);
        assert!(!has_unprintable_type(db, part), "{part:?}");
        assert!(!has_unprintable_type(db, boxed), "{boxed:?}");
    }
}
