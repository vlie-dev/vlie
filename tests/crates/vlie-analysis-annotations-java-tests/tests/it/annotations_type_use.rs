// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_annotations_java::annotations::{RepeatableAnnotationCheck, TypeAnnotationCheck};
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_test_mocks::{
    ClassFileSpec, InnerClassSpec, TestDb, class_file_bytes, install_class_archive,
};

use super::{at, check, findings, fixture, kinds};

#[test]
fn type_annotation_check_exposes_name_and_codes() {
    assert_eq!(TypeAnnotationCheck.name(), "TypeAnnotationCheck");
    assert_eq!(
        TypeAnnotationCheck.codes(),
        &[
            K::TypeAnnotationNotApplicable,
            K::InadmissibleTypeAnnotation,
        ]
    );
}

#[test]
fn type_annotation_requires_type_use_target() {
    for (target, expected) in [("METHOD", true), ("TYPE_USE", false), ("FIELD", true)] {
        let source = format!(
            "import java.lang.annotation.Target; import java.lang.annotation.ElementType; @Target(ElementType.{target}) @interface A {{}} class C {{ int @A [] values; }}"
        );
        let found = findings(&source, TypeAnnotationCheck);
        assert_eq!(
            kinds(&found),
            if expected {
                vec![K::TypeAnnotationNotApplicable]
            } else {
                vec![]
            },
            "{source}"
        );
    }
}

#[test]
fn type_annotations_across_supertypes_throws_casts_creations_wildcards_varargs_and_patterns_require_type_use()
 {
    let source = "import java.lang.annotation.*;\n\
        @interface NoTarget {}\n\
        @Target(ElementType.TYPE_USE) @interface Tu {}\n\
        class Base {}\n\
        interface Api {}\n\
        class Ex extends Exception {}\n\
        class Box<T> {}\n\
        record Rec(int @NoTarget ... badRecVarargs, int @Tu ... okRecVarargs) {}\n\
        class C extends @NoTarget Base implements @NoTarget Api {\n\
            Box<@NoTarget String> typeArg;\n\
            Box<@NoTarget ?> wildcardHead;\n\
            Box<? extends @NoTarget Base> wildcardBound;\n\
            void m(String @NoTarget ... varargs) throws @NoTarget Ex {\n\
                Object created = new @NoTarget Base();\n\
                int[] arr = new int @NoTarget [1];\n\
                Object cast = (@NoTarget Base) created;\n\
                boolean check = created instanceof @NoTarget Base;\n\
                Box<@Tu ?> okWild = null;\n\
                int[] okArr = new int @Tu [1];\n\
            }\n\
        }";
    let found = findings(source, TypeAnnotationCheck);
    assert_eq!(
        kinds(&found),
        [K::TypeAnnotationNotApplicable; 12],
        "{found:?}"
    );
    assert!(found.iter().all(|d| d.args[0] == "NoTarget"));
}

#[test]
fn annotations_as_element_values_or_defaults_are_not_type_annotations() {
    let source = "@interface Nested {} @interface Wrapper { Nested value() default @Nested; Nested[] array() default {@Nested,@Nested}; } @Wrapper(value=@Nested,array={@Nested,@Nested}) class C {}";
    let (db, file) = fixture(source);
    assert!(check(&db, file, TypeAnnotationCheck).is_empty());
    assert!(check(&db, file, RepeatableAnnotationCheck).is_empty());
}

#[test]
fn type_only_annotation_cannot_qualify_static_member_but_can_qualify_inner_member() {
    let source = "import java.lang.annotation.Target; import java.lang.annotation.ElementType;\n\
                  @Target(ElementType.TYPE_USE) @interface A {}\n\
                  class Outer { static class Static {} class Inner {} }\n\
                  class C { @A Outer.Static bad; @A Outer.Inner good; Outer.@A Static good2; }";
    let found = findings(source, TypeAnnotationCheck);
    assert_eq!(kinds(&found), [K::InadmissibleTypeAnnotation]);
    assert_eq!(found[0].args[0], "Outer");
    assert_eq!(found[0].args[1], "Static");
}

#[test]
fn inadmissible_type_annotation_reports_first_type_only_modifier_for_each_declaration() {
    let source = "import java.lang.annotation.*; @Target(ElementType.FIELD) @interface Mark {} @Target(ElementType.TYPE_USE) @interface X {} @Target(ElementType.TYPE_USE) @interface Y {} interface Outer { interface Inner {} } class C { @Mark @X @Y Outer.Inner field; @Y @X Outer.Inner[] array; Outer.@X Inner valid; }";
    let found = findings(source, TypeAnnotationCheck);
    assert_eq!(kinds(&found), [K::InadmissibleTypeAnnotation; 2]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["@X", "@Y"]
    );
}

#[test]
fn inadmissible_type_annotation_covers_fields_methods_parameters_locals_and_deep_nesting() {
    let source = "import java.lang.annotation.*;\n\
        @Target(ElementType.TYPE_USE) @interface Tu {}\n\
        class Top { static class Mid { static class Leaf {} class InnerLeaf {} } }\n\
        class C {\n\
            @Tu Top.Mid.Leaf badField;\n\
            @Tu Top.Mid.Leaf[][] badArrayMethod() { return null; }\n\
            void call(@Tu Top.Mid.Leaf badParam, @Tu Top.Mid.InnerLeaf okInnerParam) {\n\
                @Tu Top.Mid.Leaf badLocal = null;\n\
                @Tu Top.Mid.InnerLeaf okInnerLocal = null;\n\
            }\n\
        }";
    let found = findings(source, TypeAnnotationCheck);
    assert_eq!(
        kinds(&found),
        [K::InadmissibleTypeAnnotation; 4],
        "{found:?}"
    );
    for diagnostic in &found {
        assert_eq!(diagnostic.args[0], "Mid");
        assert_eq!(diagnostic.args[1], "Leaf");
        assert_eq!(at(source, diagnostic), "@Tu");
    }
    let dot_positions = [
        source.find(".Leaf badField").unwrap(),
        source.find(".Leaf[][] badArrayMethod").unwrap(),
        source.find(".Leaf badParam").unwrap(),
        source.find(".Leaf badLocal").unwrap(),
    ];
    assert_eq!(
        found
            .iter()
            .map(|d| usize::from(d.reported_at()))
            .collect::<Vec<_>>(),
        dot_positions
    );
}

#[test]
fn inadmissible_type_annotation_shifts_reported_offset_to_inner_annotation_when_both_segments_annotated()
 {
    let source = "import java.lang.annotation.*;\n\
        @Target(ElementType.TYPE_USE) @interface OuterTu {}\n\
        @Target(ElementType.TYPE_USE) @interface InnerTu {}\n\
        class Outer { static class Static {} }\n\
        class C {\n\
            @OuterTu Outer.@InnerTu Static bothAnnotated;\n\
        }";
    let found = findings(source, TypeAnnotationCheck);
    assert_eq!(kinds(&found), [K::InadmissibleTypeAnnotation]);
    assert_eq!(at(source, &found[0]), "@OuterTu");
    assert_eq!(
        usize::from(found[0].reported_at()),
        source.find("@InnerTu Static").unwrap()
    );
}

#[test]
fn inadmissible_type_annotation_exempts_parameterized_outers_dual_targets_packages_and_primitives()
{
    let mut db = TestDb::new();
    db.add_file_at(
        "pkg/Top.java",
        "package pkg; public class Top {}",
        vlie_salsa::Language::Java,
    );
    let source = "import java.lang.annotation.*;\n\
        @Target(ElementType.TYPE_USE) @interface Tu {}\n\
        @Target({ElementType.TYPE_USE, ElementType.FIELD}) @interface DualField {}\n\
        @Target({ElementType.TYPE_USE, ElementType.METHOD}) @interface DualMethod {}\n\
        @Target({ElementType.TYPE_USE, ElementType.PARAMETER}) @interface DualParam {}\n\
        @Target({ElementType.TYPE_USE, ElementType.LOCAL_VARIABLE}) @interface DualLocal {}\n\
        class GenericOuter<T> { class Member {} }\n\
        class StaticOuter { static class Nested {} }\n\
        class C {\n\
            @Tu int primitiveField;\n\
            @Tu int[] primitiveArrayField;\n\
            @Tu pkg.Top packageQualified;\n\
            @Tu StaticOuter.Missing unresolvedInner;\n\
            @Tu MissingOuter.Nested unresolvedOuter;\n\
            @Tu GenericOuter<String>.Member parameterizedOuter;\n\
            @DualField StaticOuter.Nested allowedField;\n\
            @DualMethod StaticOuter.Nested allowedMethod() { return null; }\n\
            void m(@DualParam StaticOuter.Nested allowedParam) {\n\
                @DualLocal StaticOuter.Nested allowedLocal = null;\n\
            }\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    assert!(check(&db, file, TypeAnnotationCheck).is_empty());
}

#[test]
fn binary_nested_classes_distinguish_static_and_inner_members_in_inadmissible_type_check() {
    let mut db = TestDb::new();
    let source = "import java.lang.annotation.*;\n\
        @Target(ElementType.TYPE_USE) @interface Tu {}\n\
        class C {\n\
            @Tu api.Outer.StaticMember badStatic;\n\
            @Tu api.Outer.InnerMember goodInner;\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    let inner_specs = &[
        InnerClassSpec {
            internal_name: "api/Outer$StaticMember",
            outer_internal: Some("api/Outer"),
            inner_simple: Some("StaticMember"),
            access_flags: 0x0009, // ACC_PUBLIC | ACC_STATIC
        },
        InnerClassSpec {
            internal_name: "api/Outer$InnerMember",
            outer_internal: Some("api/Outer"),
            inner_simple: Some("InnerMember"),
            access_flags: 0x0001, // ACC_PUBLIC (non-static inner class)
        },
    ];
    let outer = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Outer",
        inner_classes: inner_specs,
        ..Default::default()
    });
    let static_member = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Outer$StaticMember",
        access_flags: 0x0021,
        inner_classes: inner_specs,
        ..Default::default()
    });
    let inner_member = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Outer$InnerMember",
        access_flags: 0x0021,
        inner_classes: inner_specs,
        ..Default::default()
    });
    install_class_archive(
        &mut db,
        "binary-nesting",
        &[
            ("api/Outer.class", &outer),
            ("api/Outer$StaticMember.class", &static_member),
            ("api/Outer$InnerMember.class", &inner_member),
        ],
    );

    let found = check(&db, file, TypeAnnotationCheck);
    assert_eq!(kinds(&found), [K::InadmissibleTypeAnnotation]);
    assert_eq!(found[0].args[0], "Outer");
    assert_eq!(found[0].args[1], "StaticMember");
}

#[test]
fn type_annotation_checks_revalidate_when_nested_class_switches_between_static_and_inner() {
    let mut db = TestDb::new();
    let (outer, _) = db.add_java("package p; public class Outer { public static class Member {} }");
    let (ann, _) = db.add_java(
        "package p; import java.lang.annotation.*; @Target(ElementType.TYPE_USE) public @interface Tu {}",
    );
    let source = "import p.*; class Use { @Tu Outer.Member field; int @Tu [] arr; }";
    let (use_file, _) = db.add_java(source);
    db.seal_workspace();

    assert_eq!(
        kinds(&check(&db, use_file, TypeAnnotationCheck)),
        [K::InadmissibleTypeAnnotation]
    );

    // Turning Member into a non-static inner class makes `@Tu Outer.Member` admissible!
    db.set_file_text(
        outer,
        "package p; public class Outer { public class Member {} }",
    );
    assert!(check(&db, use_file, TypeAnnotationCheck).is_empty());

    // Changing `@Tu`'s `@Target` from TYPE_USE to FIELD makes `int @Tu [] arr` fail J15040.
    db.set_file_text(
        ann,
        "package p; import java.lang.annotation.*; @Target(ElementType.FIELD) public @interface Tu {}",
    );
    let found = check(&db, use_file, TypeAnnotationCheck);
    assert_eq!(kinds(&found), [K::TypeAnnotationNotApplicable]);
    assert_eq!(at(source, &found[0]), "@Tu");
}

#[test]
fn dangling_and_binary_type_annotations_do_not_produce_false_type_annotation_errors() {
    let mut db = TestDb::new();
    let source = "class C {\n\
        int @api.BinMark [] binaryTypeAnn;\n\
        @Missing }\n\
    ";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let bin_mark = class_file_bytes(&ClassFileSpec {
        internal_name: "api/BinMark",
        access_flags: 0x2601,
        interfaces: &["java/lang/annotation/Annotation"],
        ..Default::default()
    });
    install_class_archive(&mut db, "bin-mark", &[("api/BinMark.class", &bin_mark)]);
    assert!(check(&db, file, TypeAnnotationCheck).is_empty());
}
