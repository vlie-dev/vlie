// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cell::Cell;
use vlie_analysis_annotations_java::annotation_values::{
    AnnotationElementValueCheck, ValueKind, check_annotation,
};
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_syntax_kind::SyntaxKind;
use vlie_test_mocks::{ClassFileSpec, TestDb, class_file_bytes, install_class_archive};

use super::{at, check, findings, fixture, kinds};

#[test]
fn class_element_values_must_be_literals_even_when_an_expression_has_class_type() {
    for (value, expected) in [
        ("C.class", false),
        ("int.class", false),
        ("(C.class)", true),
        ("TYPE", true),
        ("true ? C.class : C.class", true),
        ("missing", false),
    ] {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Class<T> {}");
        let source = format!(
            "@interface A {{ Class<?> value(); }} class C {{ static final Class<?> TYPE = C.class; @A({value}) void m() {{}} }}"
        );
        let (file, _) = db.add_java(&source);
        db.seal_workspace();
        let found = check(&db, file, AnnotationElementValueCheck);
        assert_eq!(
            kinds(&found),
            if expected {
                vec![K::AnnotationValueNotClassLiteral]
            } else {
                vec![]
            },
            "{source}"
        );
    }
}

#[test]
fn class_literal_arrays_are_valid_but_class_typed_fields_are_not_literals() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Class<T> {}");
    let source = "@interface A { Class<?>[] value(); } class C { static final Class<?> TYPE = C.class; @A({int[].class,void.class,C.class,TYPE}) void f() {} }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::AnnotationValueNotClassLiteral]);
    assert_eq!(at(source, &found[0]), "TYPE");
}

#[test]
fn class_element_ignores_non_class_typed_fields_and_mixed_ternary_branches() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Class<T> {}");
    let source = "@interface A { Class<?> value(); }\n\
        class C {\n\
            static final int NOT_A_CLASS = 1;\n\
            static final Class<?> CLASS_FIELD = C.class;\n\
            @A(NOT_A_CLASS) int wrongTypeHandledByInference;\n\
            @A(true ? C.class : NOT_A_CLASS) int mixedTernary;\n\
            @A(((CLASS_FIELD))) int parenthesizedClassField;\n\
            @A(C.CLASS_FIELD) int qualifiedClassField;\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::AnnotationValueNotClassLiteral; 2]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["((CLASS_FIELD))", "C.CLASS_FIELD"]
    );
}

#[test]
fn enum_element_values_require_enum_constants_not_fields_of_enum_type() {
    let source = "enum E { ON, OFF; static final E DEFAULT = ON; } @interface A { E value(); }\n\
                  class C { @A(E.ON) void good() {} @A(E.DEFAULT) void bad() {} }";
    let found = findings(source, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::AnnotationValueNotEnumConstant]);
    assert_eq!(at(source, &found[0]), "E.DEFAULT");
}

#[test]
fn enum_array_annotation_values_check_each_nonconstant_enum_field() {
    let source = "enum E { ONE, TWO; static final E DEFAULT = ONE; static E mutable = TWO; } @interface A { E[] value(); } @A({E.ONE,E.DEFAULT,E.TWO,E.mutable}) class C {}";
    let found = findings(source, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::AnnotationValueNotEnumConstant; 2]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["E.DEFAULT", "E.mutable"]
    );
    assert!(found.iter().all(|d| d.args[1] == "E"));
}

#[test]
fn enum_element_accepts_statically_imported_and_local_enum_constants_and_skips_other_types() {
    let source = "package p;\n\
        import static p.Mode.FAST;\n\
        enum Mode { FAST, SAFE; static final Mode MODE_ALIAS = FAST; static final int NUMBER = 1; }\n\
        enum Other { DIFFERENT; static final Other ALIAS = DIFFERENT; }\n\
        @interface A { Mode value(); }\n\
        class C {\n\
            @A(FAST) int importedConstant;\n\
            @A(Mode.NUMBER) int wrongFieldTypeLeftToInference;\n\
            @A(Other.ALIAS) int wrongEnumFieldLeftToInference;\n\
            void body() {\n\
                @A(Mode.FAST) int ok = 1;\n\
                @A(Mode.MODE_ALIAS) int bad = 2;\n\
            }\n\
        }";
    let found = findings(source, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::AnnotationValueNotEnumConstant]);
    assert_eq!(at(source, &found[0]), "Mode.MODE_ALIAS");
}

#[test]
fn annotation_enum_value_revalidates_when_a_constant_becomes_a_field() {
    let source = "@interface A { E value(); } @A(E.ONE) class C {}";
    let (mut db, file) = TestDb::single_java(source);
    let (enumeration, _) = db.add_java("enum E { ONE }");
    db.seal_workspace();
    assert!(check(&db, file, AnnotationElementValueCheck).is_empty());
    db.set_file_text(enumeration, "enum E { OTHER; static final E ONE = OTHER; }");
    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::AnnotationValueNotEnumConstant]);
    assert_eq!(at(source, &found[0]), "E.ONE");
    db.set_file_text(enumeration, "enum E { ONE }");
    assert!(check(&db, file, AnnotationElementValueCheck).is_empty());
}

#[test]
fn annotation_value_types_resolve_in_the_annotation_declaring_file() {
    let mut db = TestDb::new();
    db.add_java("package p; public enum Mode { X }");
    db.add_java("package q; public enum Mode { Y }");
    db.add_java("package p; public @interface A { Mode value(); }");
    let source = "import p.A; import q.Mode; class C { static final p.Mode NOT_CONSTANT=p.Mode.X; @A(p.Mode.X) int good; @A(C.NOT_CONSTANT) int bad; }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::AnnotationValueNotEnumConstant]);
    assert_eq!(at(source, &found[0]), "C.NOT_CONSTANT");
}

#[test]
fn nested_annotation_element_value_and_scalar_forms_are_distinct() {
    for (ty, value, expected) in [
        ("Nested", "@Nested", None),
        ("Nested", "1", Some(K::AnnotationValueNotAnnotation)),
        ("Nested[]", "{@Nested,@Nested}", None),
        ("Nested[]", "{1}", Some(K::AnnotationValueNotAnnotation)),
        ("int", "@Nested", Some(K::AnnotationValueWrongType)),
        ("int[]", "{@Nested}", Some(K::AnnotationValueWrongType)),
    ] {
        let source = format!(
            "@interface Nested {{}} @interface A {{ {ty} value(); }} @A({value}) class C {{}}"
        );
        assert_eq!(
            kinds(&findings(&source, AnnotationElementValueCheck)),
            expected.into_iter().collect::<Vec<_>>(),
            "{source}"
        );
    }
}

#[test]
fn nested_annotation_supplied_to_class_enum_or_string_elements_reports_expected_type_name() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    db.add_java("package java.lang; public class Class<T> {}");
    let source = "enum Mode { ON }\n\
        @interface Nested {}\n\
        @interface Holder {\n\
            String text() default \"\";\n\
            Class<?> clazz() default Object.class;\n\
            Mode mode() default Mode.ON;\n\
            Nested ann() default @Nested;\n\
        }\n\
        @Holder(text = @Nested, clazz = @Nested, mode = @Nested, ann = Mode.ON)\n\
        class C {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(
        kinds(&found),
        [
            K::AnnotationValueWrongType,
            K::AnnotationValueWrongType,
            K::AnnotationValueWrongType,
            K::AnnotationValueNotAnnotation,
        ]
    );
    assert_eq!(
        found.iter().map(|d| d.args[1].as_str()).collect::<Vec<_>>(),
        ["String", "Class", "Mode", "Nested"]
    );
}

#[test]
fn unknown_named_elements_are_reported_but_unresolved_interfaces_are_not() {
    let source = "@interface A { int existing(); } @A(existing=1, typo=2) class B {} @Unknown(typo=2) class C {}";
    let found = findings(source, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::UnknownAnnotationElement]);
    assert_eq!(at(source, &found[0]), "typo");
    assert_eq!(found[0].args[0], "typo");
    assert_eq!(found[0].args[1], "A");
}

#[test]
fn implicit_lone_value_on_interface_without_value_element_does_not_report_unknown_named_element() {
    let source = "class Plain {}\n\
        @interface NoValue { int count(); }\n\
        @NoValue(1) class BareShorthand {}\n\
        @NoValue(value = 1) class ExplicitValueName {}\n\
        @Plain(typo = 1) class NonAnnotation {}\n\
        @api.BinAnn(typo = 1) class BinaryAnnotation {}";
    let mut db = TestDb::new();
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let bin_ann = class_file_bytes(&ClassFileSpec {
        internal_name: "api/BinAnn",
        access_flags: 0x2601,
        interfaces: &["java/lang/annotation/Annotation"],
        ..Default::default()
    });
    install_class_archive(&mut db, "bin-val", &[("api/BinAnn.class", &bin_ann)]);
    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::UnknownAnnotationElement]);
    assert_eq!(found[0].args[0], "value");
    assert_eq!(found[0].args[1], "NoValue");
}

#[test]
fn named_annotation_elements_invalidate_on_declaration_and_field_edits() {
    let mut db = TestDb::new();
    let (annotation, _) = db.add_java("@interface A { int value(); }");
    let (owner, _) = db.add_java("class Owner { static int N=1; }");
    let (file, _) = db.add_java("@A(value=Owner.N) class C {}");
    db.seal_workspace();
    assert_eq!(
        kinds(&check(&db, file, AnnotationElementValueCheck)),
        [K::NonConstantAnnotationValue]
    );
    db.set_file_text(owner, "class Owner { static final int N=1; }");
    assert!(check(&db, file, AnnotationElementValueCheck).is_empty());
    db.set_file_text(annotation, "@interface A { int other(); }");
    let found = check(&db, file, AnnotationElementValueCheck);
    assert_eq!(kinds(&found), [K::UnknownAnnotationElement]);
    assert_eq!(found[0].args[0], "value");
}

#[test]
fn elements_with_unknown_void_plain_class_or_multidimensional_types_recover_gracefully() {
    let source = "class Plain {}\n\
        @interface Mark {}\n\
        @interface Broken {\n\
            Missing unresolved();\n\
            Plain plain();\n\
            void nothing();\n\
            <T> @Mark void annotatedVoid();\n\
            int[][] matrix();\n\
        }\n\
        @Broken(\n\
            unresolved = {1, 2},\n\
            plain = \"anything\",\n\
            nothing = 1,\n\
            annotatedVoid = 1,\n\
            matrix = {@Mark}\n\
        )\n\
        class C {}";
    let found = findings(source, AnnotationElementValueCheck);
    assert!(
        found.is_empty(),
        "malformed element declarations must recover cleanly: {found:?}"
    );
}

#[test]
fn local_annotation_value_is_checked_only_by_the_inferred_category_port() {
    let source = "@interface A { int value(); } class C { void m() { int n=2; @A(n) int x; } }";
    let (db, file) = fixture(source);
    let context = SemanticContext::new(db.db(), file);
    let root = context.cst_root();
    let annotation = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::ANNOTATION)
        .unwrap();
    let mut found = Vec::new();
    check_annotation(&context, &annotation, None, &mut found);
    assert!(found.is_empty());

    let reads = Cell::new(0);
    let local_kind = |_, _| {
        reads.set(reads.get() + 1);
        Some(ValueKind::Primitive(vlie_type_model::PrimitiveType::Int))
    };
    check_annotation(&context, &annotation, Some(&local_kind), &mut found);
    assert_eq!(reads.get(), 1);
    assert_eq!(kinds(&found), [K::NonConstantAnnotationValue]);
    assert_eq!(at(source, &found[0]), "n");

    let incompatible = |_, _| {
        Some(ValueKind::Primitive(
            vlie_type_model::PrimitiveType::Boolean,
        ))
    };
    let mut found = Vec::new();
    check_annotation(&context, &annotation, Some(&incompatible), &mut found);
    assert!(found.is_empty());
}

#[test]
fn local_kind_port_distinguishes_final_locals_mutable_locals_parameters_and_unknown_categories() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    let source = "@interface IntAnn { int value(); }\n\
        @interface StrAnn { String value(); }\n\
        class C {\n\
            void m(final int finalParam) {\n\
                final int finalLocal = 1;\n\
                int mutableLocal = 2;\n\
                Object localRef = null;\n\
                @IntAnn(finalLocal) int a;\n\
                @IntAnn(finalParam) int b;\n\
                @IntAnn(mutableLocal + 1) int c;\n\
                @StrAnn(\"prefix:\" + localRef) int d;\n\
            }\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    let annotations: Vec<_> = root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::ANNOTATION)
        .collect();
    assert_eq!(annotations.len(), 4);

    // Semantic tier (`local_kind = None`) reports none of the local-reading values.
    for ann in &annotations {
        let mut out = Vec::new();
        check_annotation(&cx, ann, None, &mut out);
        assert!(out.is_empty());
    }

    let as_int = |_, _| Some(ValueKind::Primitive(vlie_type_model::PrimitiveType::Int));
    let as_ref = |_, _| Some(ValueKind::Reference);
    let as_none = |_, _| None;

    // `finalLocal` has Constness::Unknown in semantic/HIR check (not flagged as nonconstant).
    let mut out = Vec::new();
    check_annotation(&cx, &annotations[0], Some(&as_int), &mut out);
    assert!(out.is_empty());

    // Even a `final` method parameter inside the body is nonconstant!
    let mut out = Vec::new();
    check_annotation(&cx, &annotations[1], Some(&as_int), &mut out);
    assert_eq!(kinds(&out), [K::NonConstantAnnotationValue]);
    assert_eq!(at(source, &out[0]), "finalParam");

    // `mutableLocal + 1` reports NonConstantAnnotationValue when typed Int, and skips when port returns None.
    let mut out = Vec::new();
    check_annotation(&cx, &annotations[2], Some(&as_int), &mut out);
    assert_eq!(kinds(&out), [K::NonConstantAnnotationValue]);
    assert_eq!(at(source, &out[0]), "mutableLocal + 1");

    let mut out = Vec::new();
    check_annotation(&cx, &annotations[2], Some(&as_none), &mut out);
    assert!(out.is_empty());

    // `"prefix:" + localRef` concatenates Str + Reference -> Str, reporting NonConstantAnnotationValue!
    let mut out = Vec::new();
    check_annotation(&cx, &annotations[3], Some(&as_ref), &mut out);
    assert_eq!(kinds(&out), [K::NonConstantAnnotationValue]);
    assert_eq!(at(source, &out[0]), "\"prefix:\" + localRef");
}
