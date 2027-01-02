// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for scalar, primitive, array, function, intersection, flexible,
//! and nullability rendering in `vlie-type-display`.

use vlie_type_model::{
    InferVarFlavour, InferVarId, IntegerConstant, Nullability, PrimitiveType, Type, TypeKind,
};

use crate::{applied_null, class_id, int_ty, new_db, printer};

#[test]
fn error_type() {
    let db = new_db();
    let kt = printer(db.db());
    let java = printer(db.db()).with_kotlin_style(false);
    let err = Type::new_error(db.db());
    assert_eq!(kt.display_type(err), "<error>");
    assert_eq!(java.display_type(err), "<error>");
}

#[test]
fn postponed_type_all_flavours_and_styles() {
    let db = new_db();
    let kt = printer(db.db());
    let java = printer(db.db()).with_kotlin_style(false);
    for (flavour, nullability, expected_kt) in [
        (
            InferVarFlavour::BuilderReceiver,
            Nullability::NotNull,
            "<postponed>",
        ),
        (
            InferVarFlavour::Invocation,
            Nullability::Nullable,
            "<postponed>?",
        ),
        (
            InferVarFlavour::Invocation,
            Nullability::Unknown,
            "<postponed>!",
        ),
    ] {
        let postponed = Type::new(
            db.db(),
            TypeKind::InferVar {
                id: InferVarId::new(0),
                flavour,
            },
            nullability,
        );
        assert_eq!(
            kt.display_type(postponed),
            expected_kt,
            "kotlin {flavour:?} {nullability:?}"
        );
        assert_eq!(
            java.display_type(postponed),
            "<postponed>",
            "java {flavour:?} {nullability:?}"
        );
    }
}

#[test]
fn never_unit_and_null_types_in_both_styles() {
    let db = new_db();
    let kt = printer(db.db());
    let java = printer(db.db()).with_kotlin_style(false);
    let never = Type::new_never(db.db(), Nullability::NotNull);
    let null = Type::null_type(db.db());
    let unit = Type::new_unit(db.db());

    assert_eq!(kt.display_type(never), "Nothing");
    assert_eq!(kt.display_type(null), "Nothing?");
    assert_eq!(kt.display_type(unit), "Unit");
    assert_eq!(java.display_type(never), "<never>");
    assert_eq!(java.display_type(null), "<never>");
    assert_eq!(java.display_type(unit), "void");
}

#[test]
fn integer_literal_signed_and_unsigned_render_in_both_styles() {
    let db = new_db();
    let kt = printer(db.db());
    let java = printer(db.db()).with_kotlin_style(false);

    let cases = [
        (Some(0), false, "Int", "Int"),
        (Some(42), false, "Int", "Int"),
        (None, false, "Int", "Int"),
        (Some(7), true, "UInt", "UInt"),
        (Some(99), true, "UInt", "UInt"),
        (None, true, "UInt", "UInt"),
    ];
    for (value, unsigned, expected_kt, expected_java) in cases {
        let ty = Type::new(
            db.db(),
            TypeKind::IntegerLiteral(IntegerConstant { value, unsigned }),
            Nullability::NotNull,
        );
        assert_eq!(
            kt.display_type(ty),
            expected_kt,
            "kotlin ({value:?}, {unsigned})"
        );
        assert_eq!(
            java.display_type(ty),
            expected_java,
            "java ({value:?}, {unsigned})"
        );
    }
}

#[test]
fn all_primitives_short_and_qualified_in_both_styles() {
    let db = new_db();
    let kt_short = printer(db.db());
    let kt_full = printer(db.db()).with_short_names(false);
    let java_short = printer(db.db()).with_kotlin_style(false);
    let java_full = printer(db.db())
        .with_kotlin_style(false)
        .with_short_names(false);

    let cases = [
        (
            PrimitiveType::Boolean,
            "Boolean",
            "kotlin.Boolean",
            "boolean",
        ),
        (PrimitiveType::Byte, "Byte", "kotlin.Byte", "byte"),
        (PrimitiveType::Short, "Short", "kotlin.Short", "short"),
        (PrimitiveType::Int, "Int", "kotlin.Int", "int"),
        (PrimitiveType::Long, "Long", "kotlin.Long", "long"),
        (PrimitiveType::Float, "Float", "kotlin.Float", "float"),
        (PrimitiveType::Double, "Double", "kotlin.Double", "double"),
        (PrimitiveType::Char, "Char", "kotlin.Char", "char"),
    ];
    for (prim, kt_s, kt_q, j_name) in cases {
        let ty = Type::new_primitive(db.db(), prim);
        assert_eq!(kt_short.display_type(ty), kt_s, "kt short {prim:?}");
        assert_eq!(kt_full.display_type(ty), kt_q, "kt full {prim:?}");
        assert_eq!(java_short.display_type(ty), j_name, "java short {prim:?}");
        assert_eq!(java_full.display_type(ty), j_name, "java full {prim:?}");
    }
}

#[test]
fn primitive_and_reference_arrays_in_both_styles() {
    let db = new_db();
    let kt_short = printer(db.db());
    let kt_full = printer(db.db()).with_short_names(false);
    let java_short = printer(db.db()).with_kotlin_style(false);
    let java_full = printer(db.db())
        .with_kotlin_style(false)
        .with_short_names(false);

    for (prim, kt_s, kt_q, j_arr) in [
        (
            PrimitiveType::Boolean,
            "BooleanArray",
            "kotlin.BooleanArray",
            "boolean[]",
        ),
        (
            PrimitiveType::Byte,
            "ByteArray",
            "kotlin.ByteArray",
            "byte[]",
        ),
        (
            PrimitiveType::Short,
            "ShortArray",
            "kotlin.ShortArray",
            "short[]",
        ),
        (PrimitiveType::Int, "IntArray", "kotlin.IntArray", "int[]"),
        (
            PrimitiveType::Long,
            "LongArray",
            "kotlin.LongArray",
            "long[]",
        ),
        (
            PrimitiveType::Float,
            "FloatArray",
            "kotlin.FloatArray",
            "float[]",
        ),
        (
            PrimitiveType::Double,
            "DoubleArray",
            "kotlin.DoubleArray",
            "double[]",
        ),
        (
            PrimitiveType::Char,
            "CharArray",
            "kotlin.CharArray",
            "char[]",
        ),
    ] {
        let elem = Type::new_primitive(db.db(), prim);
        let arr = Type::new(db.db(), TypeKind::Array(elem), Nullability::NotNull);
        assert_eq!(kt_short.display_type(arr), kt_s, "kt short {prim:?}[]");
        assert_eq!(kt_full.display_type(arr), kt_q, "kt full {prim:?}[]");
        assert_eq!(java_short.display_type(arr), j_arr, "java short {prim:?}[]");
        assert_eq!(java_full.display_type(arr), j_arr, "java full {prim:?}[]");

        // Nullable primitive array appends `?` in Kotlin style and nothing in Java style.
        let nullable_arr = Type::new(db.db(), TypeKind::Array(elem), Nullability::Nullable);
        assert_eq!(kt_short.display_type(nullable_arr), format!("{kt_s}?"));
        assert_eq!(java_short.display_type(nullable_arr), j_arr);
    }

    // Kotlin class `kotlin.Int` inside `Array` renders as `Array<Int>`, NOT `IntArray`.
    let kt_int_class = applied_null(
        db.db(),
        class_id(db.db(), "kotlin", &["Int"]),
        vec![],
        Nullability::NotNull,
    );
    let ref_arr = Type::new(db.db(), TypeKind::Array(kt_int_class), Nullability::NotNull);
    assert_eq!(kt_short.display_type(ref_arr), "Array<Int>");
    assert_eq!(kt_full.display_type(ref_arr), "Array<kotlin.Int>");
    assert_eq!(java_short.display_type(ref_arr), "Int[]");
    assert_eq!(java_full.display_type(ref_arr), "kotlin.Int[]");

    // Nested primitive array (`int[][]`): outer is reference array of `IntArray` in Kotlin.
    let int_arr = Type::new(
        db.db(),
        TypeKind::Array(int_ty(db.db())),
        Nullability::NotNull,
    );
    let matrix = Type::new(db.db(), TypeKind::Array(int_arr), Nullability::Nullable);
    assert_eq!(kt_short.display_type(matrix), "Array<IntArray>?");
    assert_eq!(java_short.display_type(matrix), "int[][]");
}

#[test]
fn function_types_cover_arity_receiver_suspend_and_nullability() {
    let db = new_db();
    let kt = printer(db.db());
    let java = printer(db.db()).with_kotlin_style(false);
    let i = int_ty(db.db());
    let b = Type::new_primitive(db.db(), PrimitiveType::Boolean);
    let l = Type::new_primitive(db.db(), PrimitiveType::Long);
    let unit = Type::new_unit(db.db());

    type FnCase<'db> = (
        Option<Type<'db>>,
        Vec<Type<'db>>,
        bool,
        Nullability,
        &'static str,
        &'static str,
    );
    let cases: Vec<FnCase<'_>> = vec![
        (
            None,
            vec![],
            false,
            Nullability::NotNull,
            "() -> Unit",
            "() -> void",
        ),
        (
            None,
            vec![i],
            false,
            Nullability::NotNull,
            "(Int) -> Unit",
            "(int) -> void",
        ),
        (
            None,
            vec![i, b],
            false,
            Nullability::NotNull,
            "(Int, Boolean) -> Unit",
            "(int, boolean) -> void",
        ),
        (
            None,
            vec![i, b, l],
            false,
            Nullability::NotNull,
            "(Int, Boolean, Long) -> Unit",
            "(int, boolean, long) -> void",
        ),
        (
            Some(b),
            vec![i],
            false,
            Nullability::NotNull,
            "Boolean.(Int) -> Unit",
            "boolean.(int) -> void",
        ),
        (
            None,
            vec![i],
            true,
            Nullability::NotNull,
            "suspend (Int) -> Unit",
            "suspend (int) -> void",
        ),
        (
            Some(i),
            vec![],
            true,
            Nullability::NotNull,
            "suspend Int.() -> Unit",
            "suspend int.() -> void",
        ),
        (
            None,
            vec![i],
            false,
            Nullability::Nullable,
            "((Int) -> Unit)?",
            "(int) -> void",
        ),
        (
            None,
            vec![i],
            false,
            Nullability::Unknown,
            "((Int) -> Unit)!",
            "(int) -> void",
        ),
        (
            Some(b),
            vec![i],
            true,
            Nullability::Nullable,
            "(suspend Boolean.(Int) -> Unit)?",
            "suspend boolean.(int) -> void",
        ),
    ];

    for (receiver, params, suspend, nullability, expected_kt, expected_java) in cases {
        let ft = Type::new(
            db.db(),
            TypeKind::Function {
                receiver,
                params: params.into(),
                ret: unit,
                suspend,
            },
            nullability,
        );
        assert_eq!(kt.display_type(ft), expected_kt, "kt: {expected_kt}");
        assert_eq!(
            java.display_type(ft),
            expected_java,
            "java: {expected_java}"
        );
    }
}

#[test]
fn nullability_suffixes() {
    let db = new_db();
    let kt = printer(db.db());
    let java = printer(db.db()).with_kotlin_style(false);
    let not_null = Type::new_never(db.db(), Nullability::NotNull);
    let nullable = Type::null_type(db.db());
    let unknown = Type::new_never(db.db(), Nullability::Unknown);

    assert_eq!(kt.display_type(not_null), "Nothing");
    assert_eq!(kt.display_type(nullable), "Nothing?");
    assert_eq!(kt.display_type(unknown), "Nothing!");

    assert_eq!(java.display_type(not_null), "<never>");
    assert_eq!(java.display_type(nullable), "<never>");
    assert_eq!(java.display_type(unknown), "<never>");
}

#[test]
fn intersection_types_and_parenthesization_rules() {
    let db = new_db();
    let kt = printer(db.db());
    let java = printer(db.db()).with_kotlin_style(false);
    let a = applied_null(
        db.db(),
        class_id(db.db(), "p", &["A"]),
        vec![],
        Nullability::NotNull,
    );
    let b = applied_null(
        db.db(),
        class_id(db.db(), "p", &["B"]),
        vec![],
        Nullability::NotNull,
    );
    let c = applied_null(
        db.db(),
        class_id(db.db(), "p", &["C"]),
        vec![],
        Nullability::NotNull,
    );

    let ab = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([a, b])),
        Nullability::NotNull,
    );
    let ab_nullable = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([a, b])),
        Nullability::Nullable,
    );
    let ab_unknown = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([a, b])),
        Nullability::Unknown,
    );
    let abc = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([a, b, c])),
        Nullability::NotNull,
    );

    assert_eq!(kt.display_type(ab), "A & B");
    assert_eq!(kt.display_type(ab_nullable), "(A & B)?");
    assert_eq!(kt.display_type(ab_unknown), "(A & B)!");
    assert_eq!(kt.display_type(abc), "A & B & C");

    assert_eq!(java.display_type(ab), "A & B");
    assert_eq!(java.display_type(ab_nullable), "A & B");
    assert_eq!(java.display_type(ab_unknown), "A & B");
}

#[test]
fn all_nullable_intersection_suppresses_outer_question_mark() {
    let db = new_db();
    let kt = printer(db.db());
    let a_null = applied_null(
        db.db(),
        class_id(db.db(), "p", &["I"]),
        vec![],
        Nullability::Nullable,
    );
    let b_null = applied_null(
        db.db(),
        class_id(db.db(), "p", &["J"]),
        vec![],
        Nullability::Nullable,
    );
    let b_non_null = applied_null(
        db.db(),
        class_id(db.db(), "p", &["J"]),
        vec![],
        Nullability::NotNull,
    );

    // Every part is nullable -> `I? & J?` without redundant outer `(...)?`.
    let all_nullable = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([a_null, b_null])),
        Nullability::Nullable,
    );
    assert_eq!(kt.display_type(all_nullable), "I? & J?");

    // Single nullable part also suppresses outer parens.
    let single_nullable = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([a_null])),
        Nullability::Nullable,
    );
    assert_eq!(kt.display_type(single_nullable), "I?");

    // Mixed nullable + non-null still wraps with outer `(...)?`.
    let mixed_nullable = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([a_null, b_non_null])),
        Nullability::Nullable,
    );
    assert_eq!(kt.display_type(mixed_nullable), "(I? & J)?");

    // Platform nullability (`Unknown`) still wraps even when all parts are nullable.
    let all_nullable_unknown = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([a_null, b_null])),
        Nullability::Unknown,
    );
    assert_eq!(kt.display_type(all_nullable_unknown), "(I? & J?)!");
}

#[test]
fn empty_intersection_nullability_variants() {
    let db = new_db();
    let kt = printer(db.db());
    let java = printer(db.db()).with_kotlin_style(false);

    let not_null = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([])),
        Nullability::NotNull,
    );
    let nullable = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([])),
        Nullability::Nullable,
    );
    let unknown = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([])),
        Nullability::Unknown,
    );
    assert_eq!(kt.display_type(not_null), "");
    assert_eq!(kt.display_type(nullable), "()?");
    assert_eq!(kt.display_type(unknown), "()!");
    assert_eq!(java.display_type(nullable), "");
}

#[test]
fn flexible_type_displays_lower_with_outer_nullability() {
    let db = new_db();
    let kt = printer(db.db());
    let java = printer(db.db()).with_kotlin_style(false);
    let lower = applied_null(
        db.db(),
        class_id(db.db(), "app", &["Token"]),
        vec![],
        Nullability::NotNull,
    );
    let upper = lower.or_null(db.db());

    let flex_unknown = Type::new(
        db.db(),
        TypeKind::Flexible { lower, upper },
        Nullability::Unknown,
    );
    let flex_not_null = Type::new(
        db.db(),
        TypeKind::Flexible { lower, upper },
        Nullability::NotNull,
    );
    let flex_nullable = Type::new(
        db.db(),
        TypeKind::Flexible { lower, upper },
        Nullability::Nullable,
    );
    assert_eq!(kt.display_type(flex_unknown), "Token!");
    assert_eq!(kt.display_type(flex_not_null), "Token");
    assert_eq!(kt.display_type(flex_nullable), "Token?");
    assert_eq!(java.display_type(flex_unknown), "Token");

    // Primitive lower inside Flexible preserves the `!` suffix in Kotlin style.
    let prim_flex = Type::new(
        db.db(),
        TypeKind::Flexible {
            lower: int_ty(db.db()),
            upper: int_ty(db.db()),
        },
        Nullability::Unknown,
    );
    assert_eq!(kt.display_type(prim_flex), "Int!");
    assert_eq!(java.display_type(prim_flex), "int");
}
