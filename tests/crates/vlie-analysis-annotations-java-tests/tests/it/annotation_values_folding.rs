// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_annotations_java::annotation_values::{
    AnnotationElementValueCheck, AnnotationValueNameCheck, ValueKind, check_annotation,
};
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_syntax_kind::SyntaxKind;
use vlie_test_mocks::TestDb;
use vlie_type_model::PrimitiveType as P;

use super::{at, check, findings, fixture, kinds};

#[test]
fn bitwise_shift_and_arithmetic_constant_expressions_fold_into_byte_short_and_char() {
    for (ty, expr, valid) in [
        ("byte", "0x70 | 0x0F", true),
        ("byte", "0x70 | 0x80", false),
        ("byte", "0xFF & 0x7F", true),
        ("byte", "0xFF & 0x80", false),
        ("byte", "0x80 ^ 0xFF", true),
        ("byte", "~0", true),
        ("byte", "~127", true),
        ("byte", "~128", false),
        ("byte", "1 << 6", true),
        ("byte", "1 << 7", false),
        ("byte", "-256 >> 1", true),
        ("byte", "-258 >> 1", false),
        ("byte", "(-1) >>> 25", true),
        ("byte", "(-1) >>> 24", false),
        ("byte", "10 * 12 + 7", true),
        ("byte", "10 * 13", false),
        ("byte", "1000 % 128", true),
        ("byte", "-128 - 1", false),
        ("short", "1 << 14", true),
        ("short", "1 << 15", false),
        ("short", "-65536 >> 1", true),
        ("short", "-65538 >> 1", false),
        ("short", "~32767", true),
        ("short", "~32768", false),
        ("char", "1 << 15", true),
        ("char", "1 << 16", false),
        ("char", "(-1) >>> 16", true),
        ("char", "(-1) >>> 15", false),
        ("char", "~0", false),
        ("char", "~(-1)", true),
        ("char", r"\u0036\u0035\u0035\u0033\u0035", true),
        ("char", r"\u0036\u0035\u0035\u0033\u0036", false),
        ("char", r"\u0036\u0035\u0035\u0033\u0035 + 1", false),
    ] {
        let source = format!("@interface A {{ {ty} value(); }} @A({expr}) class C {{}}");
        let found = findings(&source, AnnotationElementValueCheck);
        assert_eq!(
            kinds(&found),
            if valid {
                vec![]
            } else {
                vec![K::AnnotationValueWrongType]
            },
            "{ty} <- {expr}"
        );
        if !valid {
            assert_eq!(at(&source, &found[0]), expr);
            assert_eq!(found[0].args[1], ty);
        }
    }
}

#[test]
fn int_wraparound_overflow_in_literal_expressions_narrows_by_wrapped_thirty_two_bit_value() {
    let source = "@interface ByteVal { byte value(); }\n\
        @interface ShortVal { short value(); }\n\
        @interface CharVal { char value(); }\n\
        class C {\n\
            // 2147483647 + 1 wraps to Integer.MIN_VALUE (-2147483648): out of range for byte/short/char.\n\
            @ByteVal(2147483647 + 1) int minToByte;\n\
            @ShortVal(2147483647 + 1) int minToShort;\n\
            @CharVal(2147483647 + 1) int minToChar;\n\
            // (2147483647 + 1) + 2147483647 wraps to -1: fits byte and short, fails char.\n\
            @ByteVal((2147483647 + 1) + 2147483647) int minusOneToByte;\n\
            @ShortVal((2147483647 + 1) + 2147483647) int minusOneToShort;\n\
            @CharVal((2147483647 + 1) + 2147483647) int minusOneToChar;\n\
            // (2147483647 + 2) + 2147483647 wraps to 0: fits byte, short, and char.\n\
            @ByteVal((2147483647 + 2) + 2147483647) int zeroToByte;\n\
            @ShortVal((2147483647 + 2) + 2147483647) int zeroToShort;\n\
            @CharVal((2147483647 + 2) + 2147483647) int zeroToChar;\n\
        }";
    let found = findings(source, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::AnnotationValueWrongType; 4], "{found:?}");
    assert_eq!(
        found
            .iter()
            .map(|d| (d.args[1].as_str(), at(source, d)))
            .collect::<Vec<_>>(),
        [
            ("byte", "2147483647 + 1"),
            ("short", "2147483647 + 1"),
            ("char", "2147483647 + 1"),
            ("char", "(2147483647 + 1) + 2147483647"),
        ]
    );
}

#[test]
fn primitive_casts_on_literal_expressions_fold_to_the_cast_type_before_assignment_check() {
    for (target, expr, valid) in [
        ("byte", "(byte) 1000", true),
        ("byte", "(int) 1000", false),
        ("byte", "(short) 127", true),
        ("byte", "(short) 128", false),
        ("byte", "(char) 127", true),
        ("byte", "(char) 200", false),
        ("short", "(short) 70000", true),
        ("short", "(char) 32767", true),
        ("short", "(char) 40000", false),
        ("char", "(char) -1", true),
        ("char", "(byte) -1", false),
        ("char", "(byte) 65", true),
        ("int", "(byte) -5", true),
        ("int", "(char) 65535", true),
        ("int", "(long) 1", false),
        ("long", "(int) 42", true),
        ("long", "(float) 1.0f", false),
        ("float", "(float) 1.5", true),
        ("float", "(double) 1.5", false),
        ("double", "(float) 1.5", true),
    ] {
        let source = format!("@interface A {{ {target} value(); }} @A({expr}) class C {{}}");
        let found = findings(&source, AnnotationElementValueCheck);
        assert_eq!(
            kinds(&found),
            if valid {
                vec![]
            } else {
                vec![K::AnnotationValueWrongType]
            },
            "{target} <- {expr}"
        );
    }
}

#[test]
fn deeply_parenthesized_and_signed_literal_arrays_report_exact_outer_element_spans() {
    let source = "@interface ShortArr { short[] items(); }\n\
        @ShortArr(items = {\n\
            (((32767))),\n\
            (((-32768))),\n\
            (((+32768))),\n\
            (((-32769))),\n\
            +(+127),\n\
            -(-128)\n\
        })\n\
        class C {}";
    let found = findings(source, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::AnnotationValueWrongType; 2], "{found:?}");
    assert_eq!(at(source, &found[0]), "(((+32768)))");
    assert_eq!(at(source, &found[1]), "(((-32769)))");
    assert!(
        found
            .iter()
            .all(|d| d.args[0] == "items" && d.args[1] == "short")
    );
}

#[test]
fn full_eight_by_eight_primitive_widening_matrix_governs_nonconstant_field_reporting() {
    let types = [
        "boolean", "byte", "short", "char", "int", "long", "float", "double",
    ];
    let widens = |from: &str, to: &str| -> bool {
        if from == to {
            return true;
        }
        matches!(
            (from, to),
            ("byte", "short" | "int" | "long" | "float" | "double")
                | ("short", "int" | "long" | "float" | "double")
                | ("char", "int" | "long" | "float" | "double")
                | ("int", "long" | "float" | "double")
                | ("long", "float" | "double")
                | ("float", "double")
        )
    };

    for to in types {
        for (from, init) in [
            ("boolean", "true"),
            ("byte", "1"),
            ("short", "2"),
            ("char", "'a'"),
            ("int", "3"),
            ("long", "4L"),
            ("float", "5.0f"),
            ("double", "6.0"),
        ] {
            let source = format!(
                "@interface TargetAnn {{ {to} value(); }}\n\
                 class C {{\n\
                     static {from} mutableVal = {init};\n\
                     @TargetAnn(mutableVal) int probe;\n\
                 }}"
            );
            let found = findings(&source, AnnotationElementValueCheck);
            let expected = if widens(from, to) {
                vec![K::NonConstantAnnotationValue]
            } else {
                vec![]
            };
            assert_eq!(kinds(&found), expected, "from={from} -> to={to}");
        }
    }
}

#[test]
fn interface_fields_are_implicitly_constant_except_when_initialized_from_null_or_nonconstants() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class String {}");
    let source = "interface Defaults {\n\
            int MAX = 64 + 63;\n\
            String PREFIX = \"api\" + \"_v1\";\n\
            String NULL_INIT = null;\n\
            Object NON_STRING_OBJ = \"boxed\";\n\
        }\n\
        @interface ByteAnn { byte value(); }\n\
        @interface StrAnn { String value(); }\n\
        class C implements Defaults {\n\
            @ByteAnn(MAX) int inheritedIntConstant;\n\
            @StrAnn(PREFIX) int inheritedStringConstant;\n\
            @StrAnn(Defaults.NULL_INIT) int nullStringFieldIsNotConstant;\n\
            @StrAnn(NON_STRING_OBJ) int objectFieldWrongTypeLeftToInference;\n\
            @StrAnn(PREFIX + NON_STRING_OBJ) int stringConcatWithObjectFieldIsNonConstant;\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(
        kinds(&found),
        [K::NonConstantAnnotationValue; 2],
        "{found:?}"
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["Defaults.NULL_INIT", "PREFIX + NON_STRING_OBJ"]
    );
    assert!(check(&db, file, AnnotationValueNameCheck).is_empty());
}

#[test]
fn multi_declarator_local_and_for_loop_variables_resolve_preceding_locals_and_reject_forward_refs()
{
    let source = "@interface IntAnn { int value(); }\n\
        class C {\n\
            void m() {\n\
                final int ready = 10;\n\
                int mutableSeed = 20;\n\
                @IntAnn(ready) int first = 1, second = 2, third = 3;\n\
                for (@IntAnn(ready + mutableSeed) int i = 0, j = 1; i < 2; i++) {}\n\
                @IntAnn(declaredLater) int early = 1, sibling = 2;\n\
                final int declaredLater = 99;\n\
            }\n\
        }";
    let (db, file) = fixture(source);

    let name_found = check(&db, file, AnnotationValueNameCheck);
    assert_eq!(kinds(&name_found), [K::UnresolvedName], "{name_found:?}");
    assert_eq!(name_found[0].args[0], "declaredLater");
    assert!(check(&db, file, AnnotationElementValueCheck).is_empty());
}

#[test]
fn local_kind_port_handles_array_elements_numeric_promotion_and_unknown_category_suppression() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    let source = "@interface IntArr { int[] value(); }\n\
        @interface ByteVal { byte value(); }\n\
        @interface LongVal { long value(); }\n\
        @interface StrVal { String value(); }\n\
        class C {\n\
            void m() {\n\
                int a = 1;\n\
                int b = 2;\n\
                byte narrow = 3;\n\
                Object mystery = null;\n\
                @IntArr({a, 10, b + 1}) int arrLocal;\n\
                @ByteVal(narrow) int directNarrow;\n\
                @ByteVal(+narrow) int promotedNarrowSuppressed;\n\
                @LongVal(a * 2L) int widenedLong;\n\
                @StrVal(\"tag:\" + mystery) int concatLocal;\n\
            }\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    let anns: Vec<_> = root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::ANNOTATION)
        .collect();
    assert_eq!(anns.len(), 5);

    let as_int = |_, _| Some(ValueKind::Primitive(P::Int));
    let mut out = Vec::new();
    check_annotation(&cx, &anns[0], Some(&as_int), &mut out);
    assert_eq!(kinds(&out), [K::NonConstantAnnotationValue; 2]);
    assert_eq!(
        out.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["a", "b + 1"]
    );

    // Direct `byte` local on `@ByteVal` reports NonConstantAnnotationValue, while `+narrow` promotes to `int` and skips!
    let as_byte = |_, _| Some(ValueKind::Primitive(P::Byte));
    let mut out_direct = Vec::new();
    check_annotation(&cx, &anns[1], Some(&as_byte), &mut out_direct);
    assert_eq!(kinds(&out_direct), [K::NonConstantAnnotationValue]);

    let mut out_promoted = Vec::new();
    check_annotation(&cx, &anns[2], Some(&as_byte), &mut out_promoted);
    assert!(out_promoted.is_empty());

    // `a * 2L` has leaves `[Int, Long]`, both widening to `long` -> reports NonConstantAnnotationValue!
    let mut out_long = Vec::new();
    check_annotation(&cx, &anns[3], Some(&as_int), &mut out_long);
    assert_eq!(kinds(&out_long), [K::NonConstantAnnotationValue]);
    assert_eq!(at(source, &out_long[0]), "a * 2L");

    // `"tag:" + mystery`: reports when `local_kind` returns `Reference`, and suppresses when `Other`!
    let as_ref = |_, _| Some(ValueKind::Reference);
    let mut out_concat_ref = Vec::new();
    check_annotation(&cx, &anns[4], Some(&as_ref), &mut out_concat_ref);
    assert_eq!(kinds(&out_concat_ref), [K::NonConstantAnnotationValue]);

    let as_other = |_, _| Some(ValueKind::Other);
    let mut out_concat_other = Vec::new();
    check_annotation(&cx, &anns[4], Some(&as_other), &mut out_concat_other);
    assert!(out_concat_other.is_empty());
}

#[test]
fn class_element_checks_nested_class_literals_multidimensional_primitives_and_nested_ternaries() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Class<T> {}");
    db.add_java("package java.lang; public class String {}");
    let source = "class Outer { static class Inner {} }\n\
        @interface ClassAnn { Class<?>[] value(); }\n\
        class C {\n\
            static boolean flag = true;\n\
            static final Class<?> TOKEN = Outer.Inner.class;\n\
            @ClassAnn({\n\
                Outer.Inner.class,\n\
                Outer.Inner[][].class,\n\
                boolean[][][].class,\n\
                void.class,\n\
                (flag ? (Outer.Inner.class) : TOKEN),\n\
                (flag ? Outer.Inner.class : \"notAClass\"),\n\
                null,\n\
                42\n\
            })\n\
            int target;\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(
        kinds(&found),
        [K::AnnotationValueNotClassLiteral],
        "{found:?}"
    );
    assert_eq!(
        at(source, &found[0]),
        "(flag ? (Outer.Inner.class) : TOKEN)"
    );
    assert_eq!(found[0].args[0], "value");
}

#[test]
fn component_type_messages_report_written_element_names_for_scalar_and_array_declarations() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    let source = "@interface Nested {}\n\
        @interface Schema {\n\
            boolean flag() default false;\n\
            byte[] bytes() default {};\n\
            short[] shorts() default {};\n\
            char[] chars() default {};\n\
            int[] ints() default {};\n\
            long[] longs() default {};\n\
            float[] floats() default {};\n\
            double[] doubles() default {};\n\
            java.lang.String[] labels() default {};\n\
        }\n\
        @Schema(\n\
            flag = @Nested,\n\
            bytes = {\"bad\"},\n\
            shorts = {\"bad\"},\n\
            chars = {\"bad\"},\n\
            ints = {\"bad\"},\n\
            longs = {\"bad\"},\n\
            floats = {\"bad\"},\n\
            doubles = {\"bad\"},\n\
            labels = {@Nested}\n\
        )\n\
        class C {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::AnnotationValueWrongType; 9]);
    assert_eq!(
        found
            .iter()
            .map(|d| (d.args[0].as_str(), d.args[1].as_str()))
            .collect::<Vec<_>>(),
        [
            ("flag", "boolean"),
            ("bytes", "byte"),
            ("shorts", "short"),
            ("chars", "char"),
            ("ints", "int"),
            ("longs", "long"),
            ("floats", "float"),
            ("doubles", "double"),
            ("labels", "String"),
        ]
    );
}

#[test]
fn unicode_escaped_float_double_and_boolean_literals_decode_at_java_boundaries() {
    for (ty, expr, valid) in [
        ("float", r"\u0031.5f", true),
        ("float", r"\u0031.5f + \u0032.5f", true),
        ("float", r"\u0031.5d", false),
        ("double", r"\u0031.5", true),
        ("double", r"\u0031.5 + \u0032.5d", true),
        ("int", r"\u0031.5f", false),
        ("boolean", r"\u0074rue", true),
        ("boolean", r"\u0074rue && !\u0066alse", true),
        ("int", r"\u0074rue", false),
        ("byte", r"(\u0074rue ? 127 : 128)", true),
        ("byte", r"(\u0066alse ? 127 : 128)", false),
        ("byte", r"(\u0031.5f + \u0030.5f == 2.0f ? 127 : 128)", true),
        (
            "byte",
            r"(\u0031.5d + \u0030.5d == 3.0d ? 127 : 128)",
            false,
        ),
    ] {
        let source = format!("@interface A {{ {ty} value(); }} @A({expr}) class C {{}}");
        let found = findings(&source, AnnotationElementValueCheck);
        assert_eq!(
            kinds(&found),
            if valid {
                vec![]
            } else {
                vec![K::AnnotationValueWrongType]
            },
            "{ty} <- {expr}: {found:?}"
        );
    }
}
