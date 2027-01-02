// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_annotations_java::annotation_values::AnnotationElementValueCheck;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_test_mocks::{
    ClassFileSpec, ClassMemberSpec, TestDb, class_file_bytes, install_class_archive,
};

use super::{at, check, findings, kinds};

#[test]
fn annotation_constants_distinguish_mutability_and_unknown_types() {
    for (field, value, expected) in [
        ("static final int N = 1;", "N", false),
        ("static int N = 1;", "N", true),
        ("static int N = 1;", "C.N", true),
        ("static int N = 1;", "N + 1", true),
        ("static int N = 1;", "(N)", true),
        ("static boolean N = true;", "N", false),
        ("static final int N = 1;", "missing", false),
        ("static final int N = 1;", "missing + N", false),
        ("static int N = 1;", "N > 1", false),
    ] {
        let source = format!(
            "@interface A {{ int value(); }} class C {{ {field} @A({value}) void m() {{}} }}"
        );
        let found = findings(&source, AnnotationElementValueCheck);
        assert_eq!(
            kinds(&found),
            if expected {
                vec![K::NonConstantAnnotationValue]
            } else {
                vec![]
            },
            "{source}"
        );
        if expected {
            assert_eq!(at(&source, &found[0]), value);
        }
    }
}

#[test]
fn literal_only_annotation_expressions_use_folded_values_for_narrowing() {
    let source = "@interface A { byte[] value(); } class C { @A({(127),63+64,~127,-128}) int good; @A({(128),127+1,~128,-1L}) int bad; void f() { @A(-129) int local; } }";
    let mut found = findings(source, AnnotationElementValueCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(kinds(&found), [K::AnnotationValueWrongType; 5], "{found:?}");
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["(128)", "127+1", "~128", "-1L", "-129"]
    );
}

#[test]
fn folded_literal_narrowing_works_on_local_anonymous_enum_constant_and_lambda_annotations() {
    let source = "import java.lang.annotation.*;\n\
        @Target({ElementType.FIELD, ElementType.METHOD, ElementType.PARAMETER, ElementType.RECORD_COMPONENT, ElementType.LOCAL_VARIABLE})\n\
        @interface ByteVal { byte value(); }\n\
        @interface ShortVal { short value(); }\n\
        @interface CharVal { char value(); }\n\
        enum E {\n\
            ONE {\n\
                @ByteVal(-128) int okEnumField;\n\
                @ByteVal(-129) int badEnumField;\n\
                @ShortVal(-32769) void badEnumMethod() {}\n\
            };\n\
        }\n\
        class Host {\n\
            interface Op { int apply(int x); }\n\
            Op okLambda = (@ByteVal(-128) int x) -> x;\n\
            Op badLambda = (@ByteVal(-129) int x) -> x;\n\
            Object anon = new Object() {\n\
                @ByteVal(100 + 27) int okAnonField;\n\
                @ByteVal(100 + 28) int badAnonField;\n\
                @CharVal(-1) void badAnonMethod() {}\n\
            };\n\
            void body() {\n\
                class Local {\n\
                    @ByteVal(-128) int okLocalField;\n\
                    @ByteVal(-129) int badLocalField;\n\
                    @ShortVal(32767 + 1) void badLocalMethod() {}\n\
                }\n\
                record LocalRec(@ByteVal(-129) int badComp, @ByteVal(-128) int okComp) {}\n\
            }\n\
        }";
    let found = findings(source, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::AnnotationValueWrongType; 8], "{found:?}");
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        [
            "-129",
            "-32769",
            "-129",
            "100 + 28",
            "-1",
            "-129",
            "32767 + 1",
            "-129",
        ]
    );
}

#[test]
fn division_by_zero_and_relational_or_conditional_operators_report_nonconstant_with_result_typing()
{
    let source = "@interface ByteVal { byte value(); }\n\
        @interface IntVal { int value(); }\n\
        @interface BoolVal { boolean value(); }\n\
        @interface DoubleVal { double value(); }\n\
        @interface StrVal { String value(); }\n\
        class C {\n\
            static int mutA = 1;\n\
            static int mutB = 2;\n\
            static byte mutByte = 1;\n\
            static boolean mutFlag = true;\n\
            static final int ZERO = 0;\n\
            @IntVal(1 / 0) int divZero;\n\
            @IntVal(1 % 0) int modZero;\n\
            @IntVal(1 / (1 - 1)) int divFoldedZero;\n\
            @IntVal(1 / ZERO) int divFinalZero;\n\
            @ByteVal(1 / 0) int byteDivZeroWrongType;\n\
            @DoubleVal(1.0 / 0.0) int doubleDivZeroConstant;\n\
            @BoolVal(mutA == mutB) int eqOp;\n\
            @BoolVal(mutA != mutB) int neOp;\n\
            @BoolVal(mutA < mutB) int ltOp;\n\
            @BoolVal(mutA <= mutB) int leOp;\n\
            @BoolVal(mutA > mutB) int gtOp;\n\
            @BoolVal(mutA >= mutB) int geOp;\n\
            @BoolVal(mutFlag && true) int andOp;\n\
            @BoolVal(mutFlag || false) int orOp;\n\
            @IntVal(mutFlag ? mutA : mutB) int ternaryOp;\n\
            @IntVal(true ? 1 : mutA) int ternaryShortCircuit;\n\
            @ByteVal(mutFlag ? mutByte : 1) int ternaryNarrowConst;\n\
            @IntVal((int) mutA) int castInt;\n\
            @ByteVal((byte) mutA) int castByte;\n\
            @ByteVal((int) mutA) int castIntToByteWrongType;\n\
            @IntVal(mutA == mutB) int eqToIntWrongType;\n\
            @StrVal(\"a\" + null) int strPlusNull;\n\
        }";
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public final class String {}");
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(
        kinds(&found),
        [K::NonConstantAnnotationValue; 18],
        "{found:?}"
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        [
            "1 / 0",
            "1 % 0",
            "1 / (1 - 1)",
            "1 / ZERO",
            "mutA == mutB",
            "mutA != mutB",
            "mutA < mutB",
            "mutA <= mutB",
            "mutA > mutB",
            "mutA >= mutB",
            "mutFlag && true",
            "mutFlag || false",
            "mutFlag ? mutA : mutB",
            "true ? 1 : mutA",
            "mutFlag ? mutByte : 1",
            "(int) mutA",
            "(byte) mutA",
            "\"a\" + null",
        ]
    );

    let conversions = concat!(
        "@interface IntVal { int value(); }\n",
        "@interface BoolVal { boolean value(); }\n",
        "@interface StrVal { String value(); }\n",
        "class D {\n",
        "    static boolean flag;\n",
        "    static Object obj;\n",
        "    static Number num;\n",
        "    static Integer boxed;\n",
        "    static Boolean bobj;\n",
        "    static StringBuilder sb;\n",
        "    static CharSequence cs;\n",
        "    @IntVal((int) \"s\") int badStrToInt;\n",
        "    @IntVal((int) sb) int badSbToInt;\n",
        "    @IntVal((int) bobj) int badBoolObjToInt;\n",
        "    @IntVal((int) (Integer) \"s\") int badNestedCast;\n",
        "    @BoolVal((boolean) boxed) int badIntObjToBool;\n",
        "    @BoolVal((boolean) num) int badNumToBool;\n",
        "    @StrVal((String) 1) int badPrimToStr;\n",
        "    @StrVal((String) boxed) int badIntObjToStr;\n",
        "    @BoolVal(\"a\" == boxed) int badIncomparableStrInt;\n",
        "    @BoolVal(sb == boxed) int badIncomparableSbInt;\n",
        "    @IntVal((int) obj) int okObjToInt;\n",
        "    @IntVal((int) num) int okNumToInt;\n",
        "    @IntVal((int) boxed) int okBoxedToInt;\n",
        "    @IntVal((int) (Object) 1) int okNestedObjToInt;\n",
        "    @IntVal((int) (Integer) 1) int okNestedIntToInt;\n",
        "    @BoolVal((boolean) obj) int okObjToBool;\n",
        "    @BoolVal((boolean) bobj) int okBobjToBool;\n",
        "    @StrVal((String) obj) int okObjToStr;\n",
        "    @StrVal((String) cs) int okCsToStr;\n",
        "    @BoolVal(\"a\" == obj) int okStrEqObj;\n",
        "    @BoolVal(obj == boxed) int okObjEqBoxed;\n",
        "    @IntVal(flag ? 1 : boxed) int okUnboxedTernary;\n",
        "}\n",
    );
    let mut db = TestDb::new();
    for stub in [
        "package java.lang; public class Object {}",
        "package java.lang; public interface CharSequence {}",
        "package java.lang; public final class String implements CharSequence {}",
        "package java.lang; public abstract class Number {}",
        "package java.lang; public final class Integer extends Number {}",
        "package java.lang; public final class Boolean {}",
        "package java.lang; public final class StringBuilder implements CharSequence {}",
    ] {
        db.add_java(stub);
    }
    let (conv_file, _) = db.add_java(conversions);
    db.seal_workspace();
    let found = check(&db, conv_file, AnnotationElementValueCheck);
    assert_eq!(
        kinds(&found),
        [K::NonConstantAnnotationValue; 12],
        "{found:?}"
    );
    assert_eq!(
        found.iter().map(|d| at(conversions, d)).collect::<Vec<_>>(),
        [
            "(int) obj",
            "(int) num",
            "(int) boxed",
            "(int) (Object) 1",
            "(int) (Integer) 1",
            "(boolean) obj",
            "(boolean) bobj",
            "(String) obj",
            "(String) cs",
            "\"a\" == obj",
            "obj == boxed",
            "flag ? 1 : boxed",
        ]
    );

    // Deeply nested expressions evaluate iteratively without overflowing the
    // Rust call stack (REQ-9889).
    let mut deep =
        String::from("@interface IntVal { int value(); } class Deep { static int n = 1; @IntVal(");
    for _ in 0..512 {
        deep.push_str("1 + ");
    }
    deep.push_str("n) int x; }");
    let deep_found = findings(&deep, AnnotationElementValueCheck);
    assert_eq!(
        kinds(&deep_found),
        [K::NonConstantAnnotationValue],
        "{deep_found:?}"
    );
}

#[test]
fn nonconstant_numeric_promotion_suppresses_narrow_targets_on_unary_and_binary_operators() {
    let source = "@interface ByteVal { byte value(); }\n\
        @interface ShortVal { short value(); }\n\
        @interface CharVal { char value(); }\n\
        @interface IntVal { int value(); }\n\
        @interface LongVal { long value(); }\n\
        @interface FloatVal { float value(); }\n\
        @interface DoubleVal { double value(); }\n\
        class C {\n\
            static byte b = 1;\n\
            static short s = 2;\n\
            static char c = 'a';\n\
            static int i = 3;\n\
            @ByteVal(b) int directByte;\n\
            @ByteVal(+b) int promotedUnaryByte;\n\
            @ByteVal(-b) int negatedByte;\n\
            @ShortVal(s) int directShort;\n\
            @ShortVal(s + 1) int promotedShort;\n\
            @CharVal(c) int directChar;\n\
            @CharVal(c + 1) int promotedChar;\n\
            @IntVal(+b) int promotedToInt;\n\
            @LongVal(i + 1L) int promotedToLong;\n\
            @FloatVal(i + 1.0f) int promotedToFloat;\n\
            @DoubleVal(i + 1.0) int promotedToDouble;\n\
        }";
    let found = findings(source, AnnotationElementValueCheck);
    assert_eq!(
        kinds(&found),
        [K::NonConstantAnnotationValue; 7],
        "{found:?}"
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["b", "s", "c", "+b", "i + 1L", "i + 1.0f", "i + 1.0"]
    );
}

#[test]
fn annotation_nonconstant_parameters_respect_primitive_widening_and_promotion() {
    for (element, param, value, warned) in [
        ("byte", "byte", "n", true),
        ("byte", "int", "n", false),
        ("byte", "byte", "n + n", false),
        ("char", "char", "n", true),
        ("char", "byte", "n", false),
        ("int", "long", "n", false),
        ("int", "char", "n", true),
        ("float", "double", "n", false),
        ("double", "long", "n", true),
        ("boolean", "int", "n", false),
    ] {
        let source = format!(
            "@interface A {{ {element} value(); }} class C {{ @A({value}) void f({param} n) {{}} }}"
        );
        let found = findings(&source, AnnotationElementValueCheck);
        assert_eq!(
            kinds(&found),
            if warned {
                vec![K::NonConstantAnnotationValue]
            } else {
                vec![]
            },
            "{source}"
        );
    }
}

#[test]
fn string_annotation_values_require_string_literals_or_constant_expressions() {
    for (value, expected) in [
        ("\"text\"", None),
        ("\"\"\"\nblock\n\"\"\"", None),
        ("\"a\" + 1", None),
        ("1", Some(K::AnnotationValueWrongType)),
        ("true", Some(K::AnnotationValueWrongType)),
        ("null", Some(K::NonConstantAnnotationValue)),
        ("C.name", Some(K::NonConstantAnnotationValue)),
    ] {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class String {}");
        let source = format!(
            "@interface A {{ String value(); }} class C {{ static String name; @A({value}) void m() {{}} }}"
        );
        let (file, _) = db.add_java(&source);
        db.seal_workspace();
        assert_eq!(
            kinds(&check(&db, file, AnnotationElementValueCheck)),
            expected.into_iter().collect::<Vec<_>>(),
            "{source}"
        );
    }
}

#[test]
fn annotation_nonconstant_string_concatenation_accepts_only_compatible_operand_kinds() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    let source = "@interface A { String value(); } class C { static int count; static boolean flag; static String label; @A(\"n\"+count) int a; @A(label+flag) int b; @A(\"n\"+missing) int c; @A(count) int d; }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::NonConstantAnnotationValue; 2]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["\"n\"+count", "label+flag"]
    );
}

#[test]
fn nonconstant_string_concatenation_handles_null_references_arrays_and_rejects_non_string_pairs() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class String {}");
    let source = "@interface Label { String value(); }\n\
        class C {\n\
            static Object refObj;\n\
            static int[] intArr;\n\
            static final String CONST_PREFIX = \"item:\";\n\
            @Label(CONST_PREFIX + \"ok\") int constantConcat;\n\
            @Label(CONST_PREFIX + null) int stringPlusNull;\n\
            @Label(refObj + CONST_PREFIX) int refPlusString;\n\
            @Label(intArr + CONST_PREFIX) int arrayPlusString;\n\
            @Label(refObj) int bareRefNotString;\n\
            @Label(intArr) int bareArrayNotString;\n\
            @Label(null + null) int nullPlusNullInvalid;\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(
        kinds(&found),
        [K::NonConstantAnnotationValue; 3],
        "{found:?}"
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        [
            "CONST_PREFIX + null",
            "refObj + CONST_PREFIX",
            "intArr + CONST_PREFIX",
        ]
    );
}

#[test]
fn annotation_string_values_read_resolved_field_types_instead_of_spelling() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    let source = "@interface Label { java.lang.String value(); } class C { static class String {} static String wrong; static java.lang.String right; @Label(wrong) void a() {} @Label(right) void b() {} @Label(\"\" + wrong) void c() {} }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::NonConstantAnnotationValue; 2]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["right", "\"\" + wrong"]
    );
}

#[test]
fn binary_constants_and_mutable_fields_in_annotation_values_use_declared_metadata() {
    use vlie_analysis_annotations_java::annotation_values::AnnotationValueNameCheck;

    let mut db = TestDb::new();
    let source = "import api.Numbers; @interface A { int value(); } @A(Numbers.CONSTANT) class C {} @A(Numbers.MUTABLE) class D {} @A(Numbers.MISSING) class E {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let numbers = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Numbers",
        fields: &[
            ClassMemberSpec {
                name: "CONSTANT",
                descriptor: "I",
                access_flags: 0x0019,
                constant_int: Some(7),
                ..Default::default()
            },
            ClassMemberSpec {
                name: "MUTABLE",
                descriptor: "I",
                access_flags: 9,
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    install_class_archive(&mut db, "numbers", &[("api/Numbers.class", &numbers)]);
    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::NonConstantAnnotationValue]);
    assert_eq!(at(source, &found[0]), "Numbers.MUTABLE");
    let found = check(&db, file, AnnotationValueNameCheck);
    assert_eq!(kinds(&found), [K::UnresolvedField]);
    assert_eq!(at(source, &found[0]), "MISSING");
}

#[test]
fn annotation_constness_revalidates_after_a_binary_constant_attribute_changes() {
    let source = "@interface A { int value(); } @A(api.Numbers.N) class C {}";
    let (mut db, file) = super::fixture(source);
    for (constant_int, access_flags, expected) in [
        (Some(127), 0x0019, vec![]),
        (None, 0x0019, vec![K::NonConstantAnnotationValue]),
        (None, 0x0009, vec![K::NonConstantAnnotationValue]),
        (Some(127), 0x0019, vec![]),
    ] {
        let bytes = class_file_bytes(&ClassFileSpec {
            internal_name: "api/Numbers",
            fields: &[ClassMemberSpec {
                name: "N",
                descriptor: "I",
                access_flags,
                constant_int,
                ..Default::default()
            }],
            ..Default::default()
        });
        install_class_archive(
            &mut db,
            "annotation-constant-edit",
            &[("api/Numbers.class", &bytes)],
        );
        let found = check(&db, file, AnnotationElementValueCheck);
        assert_eq!(kinds(&found), expected, "{constant_int:?}: {found:?}");
        assert!(found.iter().all(|d| at(source, d) == "api.Numbers.N"));
    }
}

#[test]
fn binary_string_constant_value_revalidates_when_constant_string_is_removed_and_restored() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    let source = "@interface Tag { String value(); } @Tag(api.Labels.TITLE) class C {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    for (constant_string, expected) in [
        (Some("v1"), vec![]),
        (None, vec![K::NonConstantAnnotationValue]),
        (Some("v2"), vec![]),
    ] {
        let bytes = class_file_bytes(&ClassFileSpec {
            internal_name: "api/Labels",
            fields: &[ClassMemberSpec {
                name: "TITLE",
                descriptor: "Ljava/lang/String;",
                access_flags: 0x0019,
                constant_string,
                ..Default::default()
            }],
            ..Default::default()
        });
        install_class_archive(&mut db, "labels-jar", &[("api/Labels.class", &bytes)]);
        assert_eq!(
            kinds(&check(&db, file, AnnotationElementValueCheck)),
            expected
        );
    }
}
