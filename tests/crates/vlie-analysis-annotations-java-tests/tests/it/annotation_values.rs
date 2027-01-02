// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_annotations_java::annotation_values::{AnnotationElementValueCheck, ValueKind};
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext};
use vlie_diagnostics::DiagnosticKind as K;
use vlie_item_tree::{Name, TypeRef};
use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, PrimitiveType as P, Type, TypeKind};

use super::{at, findings, kinds};

#[test]
fn annotation_element_value_check_exposes_name_and_all_nine_codes() {
    assert_eq!(
        AnnotationElementValueCheck.name(),
        "AnnotationElementValueCheck"
    );
    assert_eq!(
        AnnotationElementValueCheck.codes(),
        &[
            K::AnnotationValueWrongType,
            K::NonConstantAnnotationValue,
            K::AnnotationValueNotAllowed,
            K::AnnotationValueNotClassLiteral,
            K::AnnotationValueNotEnumConstant,
            K::AnnotationValueNotAnnotation,
            K::ArrayCreationInAnnotation,
            K::AnnotationArrayForNonArrayElement,
            K::UnknownAnnotationElement,
        ]
    );
}

#[test]
fn value_kind_of_type_classifies_primitives_platform_string_references_arrays_and_sentinels() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    db.add_java("package java.lang; public class Class<T> {}");
    db.add_java("package custom; public class String {}");
    let (file, _) = db.add_java("enum Mode { ON } @interface Tag {} class Host {}");
    db.seal_workspace();

    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    let resolve = |qualifier: &[&str], simple: &str| {
        let q: Vec<Name> = qualifier.iter().map(|s| Name::new(*s)).collect();
        cx.resolve_type_ref_at(&root, &TypeRef::named(q, Name::new(simple)))
            .expect("resolved fixture type")
    };

    for prim in [
        P::Boolean,
        P::Byte,
        P::Short,
        P::Char,
        P::Int,
        P::Long,
        P::Float,
        P::Double,
    ] {
        let ty = Type::new_primitive(db.db(), prim);
        assert_eq!(ValueKind::of_type(db.db(), ty), ValueKind::Primitive(prim));
    }

    let jl_string_id = resolve(&["java", "lang"], "String");
    let jl_string = Type::new(
        db.db(),
        TypeKind::Applied {
            base: jl_string_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    );
    assert_eq!(ValueKind::of_type(db.db(), jl_string), ValueKind::Str);

    // ParameterizedApplied on java.lang.String (malformed generic args) falls back to Reference.
    let parameterized_string = Type::new(
        db.db(),
        TypeKind::Applied {
            base: jl_string_id,
            args: Box::new([vlie_type_model::TypeArg::Invariant(Type::new_primitive(
                db.db(),
                P::Int,
            ))]),
            outer: None,
        },
        Nullability::Unknown,
    );
    assert_eq!(
        ValueKind::of_type(db.db(), parameterized_string),
        ValueKind::Reference
    );

    for non_string_id in [
        resolve(&["custom"], "String"),
        resolve(&["java", "lang"], "Class"),
        resolve(&[], "Mode"),
        resolve(&[], "Tag"),
        resolve(&[], "Host"),
    ] {
        let applied = Type::new(
            db.db(),
            TypeKind::Applied {
                base: non_string_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        assert_eq!(ValueKind::of_type(db.db(), applied), ValueKind::Reference);
    }

    let string_array = Type::new(db.db(), TypeKind::Array(jl_string), Nullability::NotNull);
    let int_array = Type::new(
        db.db(),
        TypeKind::Array(Type::new_primitive(db.db(), P::Int)),
        Nullability::NotNull,
    );
    assert_eq!(
        ValueKind::of_type(db.db(), string_array),
        ValueKind::Reference
    );
    assert_eq!(ValueKind::of_type(db.db(), int_array), ValueKind::Reference);

    assert_eq!(
        ValueKind::of_type(db.db(), Type::new_error(db.db())),
        ValueKind::Other
    );
    assert_eq!(
        ValueKind::of_type(db.db(), Type::new_never(db.db(), Nullability::NotNull)),
        ValueKind::Other
    );
    assert_eq!(
        ValueKind::of_type(db.db(), Type::new_unit(db.db())),
        ValueKind::Other
    );
}

#[test]
fn annotation_literal_assignment_conversion_covers_all_primitive_kinds() {
    for (ty, value, valid) in [
        ("boolean", "true", true),
        ("boolean", "0", false),
        ("int", "false", false),
        ("int", "'x'", true),
        ("int", "1L", false),
        ("int", "1.0F", false),
        ("int", "1.0", false),
        ("long", "1", true),
        ("long", "1L", true),
        ("long", "1.0F", false),
        ("float", "1", true),
        ("float", "1L", true),
        ("float", "'x'", true),
        ("float", "1.0F", true),
        ("float", "1.0", false),
        ("double", "1", true),
        ("double", "1L", true),
        ("double", "1.0F", true),
        ("double", "1.0", true),
        ("double", "true", false),
        ("byte", "127", true),
        ("byte", "128", false),
        ("byte", "0xFFFF_FFFF", true),
        ("byte", "0b1111111", true),
        ("byte", "0b10000000", false),
        ("byte", "0177", true),
        ("byte", "0200", false),
        ("byte", "'a'", true),
        ("byte", "'é'", false),
        ("short", "32767", true),
        ("short", "32768", false),
        ("short", "'a'", true),
        ("char", "65535", true),
        ("char", "65536", false),
        ("char", "'x'", true),
        ("char", "0xffffffff", false),
        ("char", "1L", false),
        ("int", "\"text\"", false),
    ] {
        let source = format!("@interface A {{ {ty} value(); }} @A({value}) class C {{}}");
        let found = findings(&source, AnnotationElementValueCheck);
        assert_eq!(
            kinds(&found),
            if valid {
                vec![]
            } else {
                vec![K::AnnotationValueWrongType]
            },
            "{ty} <- {value}"
        );
        if !valid {
            assert_eq!(at(&source, &found[0]), value);
            assert_eq!(found[0].args[0], "value");
            assert_eq!(found[0].args[1], ty);
        }
    }
}

#[test]
fn primitive_literal_boundaries_cover_uppercase_radices_char_escapes_text_blocks_and_cross_rejections()
 {
    for (ty, value, valid) in [
        ("boolean", "false", true),
        ("boolean", "'x'", false),
        ("boolean", "1L", false),
        ("boolean", "1.0f", false),
        ("boolean", "1.0", false),
        ("boolean", "\"true\"", false),
        ("byte", "0", true),
        ("byte", "0X7F", true),
        ("byte", "0X80", false),
        ("byte", "0XFFFF_FF80", true),
        ("byte", "0XFFFF_FF7F", false),
        ("byte", "0B0111_1111", true),
        ("byte", "0B1000_0000", false),
        ("byte", "'\\u0000'", true),
        ("byte", "'\\u007f'", true),
        ("byte", "'\\u0080'", false),
        ("short", "0", true),
        ("short", "0X7FFF", true),
        ("short", "0X8000", false),
        ("short", "0XFFFF_8000", true),
        ("short", "0XFFFF_7FFF", false),
        ("short", "'\\u7fff'", true),
        ("short", "'\\u8000'", false),
        ("short", "1L", false),
        ("short", "1.0f", false),
        ("short", "1.0", false),
        ("char", "0", true),
        ("char", "0XFFFF", true),
        ("char", "0X1_0000", false),
        ("char", "0177777", true),
        ("char", "0200000", false),
        ("char", "1.0f", false),
        ("char", "1.0", false),
        ("char", "false", false),
        ("long", "'z'", true),
        ("long", "1.0", false),
        ("long", "true", false),
        ("double", "'z'", true),
        ("int", "\"\"\"\ntext\n\"\"\"", false),
        ("byte", "99999999999999999999", true),
    ] {
        let source = format!("@interface A {{ {ty} value(); }} @A({value}) class C {{}}");
        let found = findings(&source, AnnotationElementValueCheck);
        assert_eq!(
            kinds(&found),
            if valid {
                vec![]
            } else {
                vec![K::AnnotationValueWrongType]
            },
            "{ty} <- {value}"
        );
    }
}

#[test]
fn array_annotation_values_accept_braces_and_single_elements_not_array_creation() {
    for (element, value, expected) in [
        ("int[]", "1", vec![]),
        ("int[]", "{1, 2}", vec![]),
        ("int[]", "{}", vec![]),
        (
            "int[]",
            "{1, true, 2, false}",
            vec![K::AnnotationValueWrongType; 2],
        ),
        ("int[]", "new int[]{1}", vec![K::ArrayCreationInAnnotation]),
        ("int", "{1}", vec![K::AnnotationArrayForNonArrayElement]),
        (
            "int",
            "new int[]{1}",
            vec![
                K::AnnotationArrayForNonArrayElement,
                K::ArrayCreationInAnnotation,
            ],
        ),
    ] {
        let source = format!("@interface A {{ {element} value(); }} @A({value}) class C {{}}");
        assert_eq!(
            kinds(&findings(&source, AnnotationElementValueCheck)),
            expected,
            "{source}"
        );
    }
}

#[test]
fn array_creation_ranges_target_the_created_element_type_for_primitive_class_and_multidim_arrays() {
    let source = "@interface A { int[] ints(); String[] strings(); }\n\
        @A(\n\
            ints = new int[]{1},\n\
            strings = new String[][] {{\"x\"}}\n\
        )\n\
        class C {}";
    let found = findings(source, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::ArrayCreationInAnnotation; 2]);
    assert_eq!(at(source, &found[0]), "int");
    assert_eq!(at(source, &found[1]), "String");
}

#[test]
fn non_array_elements_report_braced_initializers_from_the_opening_brace() {
    let source = "@interface A { int scalar(); boolean flag(); }\n\
        @A(scalar = {}, flag = {true, false}) class C {}";
    let found = findings(source, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::AnnotationArrayForNonArrayElement; 2]);
    assert_eq!(found[0].args[0], "scalar");
    assert_eq!(at(source, &found[0]), "{}");
    assert_eq!(found[1].args[0], "flag");
    assert_eq!(at(source, &found[1]), "{true, false}");
}

#[test]
fn annotation_array_values_check_each_element_and_scalar_shorthand() {
    let source = "@interface A { byte[] value(); } class C { @A(1) int scalar; @A({1,127,-128}) int valid; @A({128,-129,1L}) int invalid; @A({}) int empty; }";
    let mut found = findings(source, AnnotationElementValueCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(kinds(&found), [K::AnnotationValueWrongType; 3]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["128", "-129", "1L"]
    );
}

#[test]
fn annotation_value_cannot_contain_nonconstant_expression_forms() {
    for value in ["f()", "1 + f()", "a[0]", "n++", "++n", "(n = 1)", "new A()"] {
        let source = format!(
            "@interface Count {{ int value(); }} class C {{ static int n; static int[] a; @Count({value}) void m() {{}} }}"
        );
        let found = findings(&source, AnnotationElementValueCheck);
        assert_eq!(kinds(&found), [K::AnnotationValueNotAllowed], "{value}");
        assert_eq!(at(&source, &found[0]), value);
    }
}

#[test]
fn disallowed_expression_forms_cover_lambdas_method_refs_switches_instanceof_and_decrements() {
    for value in [
        "n--",
        "--n",
        "(n += 1)",
        "(() -> 1)",
        "C::helper",
        "(o instanceof C ? 1 : 0)",
        "switch (1) { default -> 1; }",
        "(1 + new int[]{1}[0])",
        "{1, helper(), 2}",
    ] {
        let source = format!(
            "@interface A {{ int[] value(); }}\n\
             class C {{\n\
                 static int n;\n\
                 static Object o;\n\
                 static int helper() {{ return 1; }}\n\
                 @A({value}) void m() {{}}\n\
             }}"
        );
        let found = findings(&source, AnnotationElementValueCheck);
        assert_eq!(kinds(&found), [K::AnnotationValueNotAllowed], "{value}");
    }
}

#[test]
fn marker_annotations_without_arguments_skip_element_value_checking_quickly() {
    let source = "@interface Marker { int optional() default 1; }\n\
        @Marker class C { @Marker int f; @Marker void m() {} }";
    assert!(findings(source, AnnotationElementValueCheck).is_empty());
}
