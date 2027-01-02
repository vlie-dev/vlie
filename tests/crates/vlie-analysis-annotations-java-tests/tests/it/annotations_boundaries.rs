// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_annotations_java::annotations::{
    AnnotationDeclarationCheck, AnnotationElementShapeCheck, AnnotationMissingElementCheck,
    AnnotationTargetCheck, AnnotationUseCheck, NotAnAnnotationTypeCheck, RepeatableAnnotationCheck,
    RepeatableContainerCheck, TypeAnnotationCheck, annotation_type_ref,
};
use vlie_diagnostics::DiagnosticKind as K;
use vlie_item_tree::TypeRef;
use vlie_salsa::Language;
use vlie_syntax_kind::SyntaxKind;
use vlie_test_mocks::{ClassFileSpec, TestDb, class_file_bytes, install_class_archive};

use super::{at, check, findings, fixture, kinds};

#[test]
fn annotation_type_ref_extracts_deeply_qualified_names_and_nested_element_annotations() {
    let source = "@a.b.c.Outer.Inner(nested = @x.y.Child(flag = 1), arr = {@z.Leaf, @Bare})\n\
        class Target {}";
    let (db, file) = fixture(source);
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let extracted: Vec<(Vec<String>, String)> = root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::ANNOTATION)
        .filter_map(|n| match annotation_type_ref(&n)? {
            TypeRef::Named {
                qualifier, name, ..
            } => Some((
                qualifier.iter().map(|q| q.as_str().to_string()).collect(),
                name.as_str().to_string(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        extracted,
        vec![
            (
                vec![
                    "a".to_string(),
                    "b".to_string(),
                    "c".to_string(),
                    "Outer".to_string()
                ],
                "Inner".to_string()
            ),
            (vec!["x".to_string(), "y".to_string()], "Child".to_string()),
            (vec!["z".to_string()], "Leaf".to_string()),
            (vec![], "Bare".to_string()),
        ]
    );
}

#[test]
fn unicode_identifiers_and_multibyte_comments_preserve_exact_annotation_diagnostic_ranges() {
    let source = "/* αβγ 🚀 multibyte header */\n\
        class ΩPlain {}\n\
        @interface ΔGeneric<Τ> {\n\
            ΩPlain αBadMember();\n\
            int hashCode();\n\
        }\n\
        @interface ΣRequired { int βElem(); }\n\
        /* λ comment */ @ΩPlain @ΣRequired class Consumer {}";
    let (db, file) = fixture(source);

    let decl_found = check(&db, file, AnnotationDeclarationCheck);
    assert_eq!(
        kinds(&decl_found),
        [
            K::AnnotationInterfaceTypeParameters,
            K::InvalidAnnotationMemberType,
            K::AnnotationMemberClash,
        ]
    );
    assert_eq!(at(source, &decl_found[0]), "<Τ>");
    assert_eq!(at(source, &decl_found[1]), "ΩPlain");
    assert_eq!(decl_found[1].args[0], "αBadMember");
    assert_eq!(at(source, &decl_found[2]), "hashCode");

    let kind_found = check(&db, file, NotAnAnnotationTypeCheck);
    assert_eq!(kinds(&kind_found), [K::NotAnAnnotationType]);
    assert!(at(source, &kind_found[0]).ends_with("@ΩPlain"));
    assert_eq!(
        usize::from(kind_found[0].range.end()),
        source.find(" @ΣRequired").unwrap()
    );
    assert_eq!(kind_found[0].args[0], "ΩPlain");

    let missing_found = check(&db, file, AnnotationMissingElementCheck);
    assert_eq!(kinds(&missing_found), [K::AnnotationMissingElementValue]);
    assert_eq!(at(source, &missing_found[0]), "@ΣRequired");
    assert_eq!(missing_found[0].args[0], "ΣRequired");
    assert_eq!(missing_found[0].args[1], "βElem");
}

#[test]
fn compact_constructors_interface_default_methods_and_deep_enum_constants_reject_local_annotations()
{
    let source = "enum Phase {\n\
            INIT {\n\
                class Helper {\n\
                    @interface DeepEnumLocal {}\n\
                }\n\
            };\n\
        }\n\
        interface Service {\n\
            default void run() {\n\
                @interface DefaultMethodLocal {}\n\
            }\n\
            static void boot() {\n\
                @interface StaticMethodLocal {}\n\
            }\n\
        }\n\
        record Point(int x) {\n\
            Point {\n\
                @interface CompactConstructorLocal {}\n\
            }\n\
        }";
    let found = findings(source, AnnotationDeclarationCheck);
    assert_eq!(kinds(&found), [K::LocalAnnotationInterface; 4], "{found:?}");
    for (diag, expected_name) in found.iter().zip([
        "DeepEnumLocal",
        "DefaultMethodLocal",
        "StaticMethodLocal",
        "CompactConstructorLocal",
    ]) {
        assert!(at(source, diag).contains(expected_name), "{diag:?}");
    }
}

#[test]
fn shadowed_string_and_class_namesakes_are_rejected_as_member_types_while_platform_fqns_pass() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    db.add_java("package java.lang; public class Class<T> {}");
    let source = "package custom;\n\
        class String {}\n\
        class Class<T> {}\n\
        @interface Meta {\n\
            String shadowedString();\n\
            String[] shadowedStringArray();\n\
            Class<?> shadowedClass();\n\
            Class<?>[] shadowedClassArray();\n\
            java.lang.String platformString();\n\
            java.lang.String[] platformStringArray();\n\
            java.lang.Class<?> platformClass();\n\
            java.lang.Class<?>[] platformClassArray();\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    let found = check(&db, file, AnnotationDeclarationCheck);
    assert_eq!(kinds(&found), [K::InvalidAnnotationMemberType; 4]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        [
            "shadowedString",
            "shadowedStringArray",
            "shadowedClass",
            "shadowedClassArray",
        ]
    );
}

#[test]
fn parameterized_object_and_annotation_method_names_report_shape_without_member_clash() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    db.add_java("package java.lang; public class Class<T> {}");
    let source = "@interface Custom {\n\
        int hashCode(int seed);\n\
        String toString(int indent);\n\
        Class<?> annotationType(boolean raw);\n\
        int clone(int depth);\n\
        int finalize(long timeout);\n\
        boolean equals();\n\
        int getClass(int tag);\n\
    }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    assert!(check(&db, file, AnnotationDeclarationCheck).is_empty());
    let shape_found = check(&db, file, AnnotationElementShapeCheck);
    assert_eq!(kinds(&shape_found), [K::InvalidAnnotationElementShape; 6]);
    assert_eq!(
        shape_found
            .iter()
            .map(|d| d.args[0].as_str())
            .collect::<Vec<_>>(),
        [
            "hashCode",
            "toString",
            "annotationType",
            "clone",
            "finalize",
            "getClass",
        ]
    );
}

#[test]
fn duplicate_named_elements_and_shorthand_beside_named_value_follow_supplied_element_rules() {
    let source = "@interface Pair { int value(); int second() default 0; }\n\
        @Pair(value = 1, second = 2, value = 3, second = 4) class DuplicateNamed {}\n\
        @Pair(1, value = 2) class ShorthandBesideNamed {}";
    let (db, file) = fixture(source);

    let use_found = check(&db, file, AnnotationUseCheck);
    assert_eq!(kinds(&use_found), [K::DuplicateAnnotationMemberValue; 2]);
    assert_eq!(
        use_found
            .iter()
            .map(|d| d.args[0].as_str())
            .collect::<Vec<_>>(),
        ["value", "second"]
    );
    assert!(check(&db, file, AnnotationMissingElementCheck).is_empty());
}

#[test]
fn functional_interface_handles_reabstracted_defaults_and_covariant_generic_overrides() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class String {}");
    db.add_java("package java.lang; public @interface FunctionalInterface {}");
    let source = "interface DefaultBase { default void execute() {} }\n\
        @FunctionalInterface interface StillDefaultOnly extends DefaultBase {}\n\
        @FunctionalInterface interface Reabstracted extends DefaultBase { void execute(); }\n\
        interface GenericProducer<T> { T produce(); }\n\
        @FunctionalInterface interface CovariantStringProducer extends GenericProducer<String> {\n\
            String produce();\n\
        }\n\
        @FunctionalInterface interface ExtraMethodProducer extends GenericProducer<String> {\n\
            String produce();\n\
            int count();\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    let found = check(&db, file, AnnotationUseCheck);
    assert_eq!(kinds(&found), [K::InvalidFunctionalInterfaceAnnotation; 2]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["StillDefaultOnly", "ExtraMethodProducer"]
    );
}

#[test]
fn functional_interface_revalidates_across_declaration_kind_and_method_edits() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public @interface FunctionalInterface {}");
    let (file, _) = db.add_java("@FunctionalInterface class Task { public void run() {} }");
    db.seal_workspace();

    assert_eq!(
        kinds(&check(&db, file, AnnotationUseCheck)),
        [K::InvalidFunctionalInterfaceAnnotation]
    );

    db.set_file_text(file, "@FunctionalInterface interface Task { void run(); }");
    assert!(check(&db, file, AnnotationUseCheck).is_empty());

    db.set_file_text(file, "@FunctionalInterface interface Task {}");
    assert_eq!(
        kinds(&check(&db, file, AnnotationUseCheck)),
        [K::InvalidFunctionalInterfaceAnnotation]
    );

    db.set_file_text(
        file,
        "@FunctionalInterface interface Task { void run(); default void noop() {} }",
    );
    assert!(check(&db, file, AnnotationUseCheck).is_empty());
}

#[test]
fn not_an_annotation_type_revalidates_across_source_and_binary_declaration_kind_transitions() {
    let mut db = TestDb::new();
    let (dep, _) = db.add_file_at(
        "p/SourceTag.java",
        "package p; public class SourceTag {}",
        Language::Java,
    );
    let source = "import p.SourceTag;\n\
        @SourceTag @api.BinTag class Subject {}";
    let (use_file, _) = db.add_file_at("Subject.java", source, Language::Java);
    db.seal_workspace();

    let bin_class = class_file_bytes(&ClassFileSpec {
        internal_name: "api/BinTag",
        ..Default::default()
    });
    install_class_archive(&mut db, "tag-jar", &[("api/BinTag.class", &bin_class)]);

    let initial = check(&db, use_file, NotAnAnnotationTypeCheck);
    assert_eq!(kinds(&initial), [K::NotAnAnnotationType; 2]);
    assert_eq!(
        initial
            .iter()
            .map(|d| d.args[0].as_str())
            .collect::<Vec<_>>(),
        ["SourceTag", "BinTag"]
    );

    // Flip SourceTag to `@interface`: only BinTag remains invalid.
    db.set_file_text(dep, "package p; public @interface SourceTag {}");
    let after_src = check(&db, use_file, NotAnAnnotationTypeCheck);
    assert_eq!(kinds(&after_src), [K::NotAnAnnotationType]);
    assert_eq!(after_src[0].args[0], "BinTag");

    // Flip BinTag in archive to `ACC_ANNOTATION`: zero diagnostics remain.
    let bin_ann = class_file_bytes(&ClassFileSpec {
        internal_name: "api/BinTag",
        access_flags: 0x2601,
        interfaces: &["java/lang/annotation/Annotation"],
        ..Default::default()
    });
    install_class_archive(&mut db, "tag-jar", &[("api/BinTag.class", &bin_ann)]);
    assert!(check(&db, use_file, NotAnAnnotationTypeCheck).is_empty());

    // Flip SourceTag to `enum`: SourceTag reports NotAnAnnotationType again.
    db.set_file_text(dep, "package p; public enum SourceTag { ONE }");
    let after_enum = check(&db, use_file, NotAnAnnotationTypeCheck);
    assert_eq!(kinds(&after_enum), [K::NotAnAnnotationType]);
    assert_eq!(after_enum[0].args[0], "SourceTag");
}

#[test]
fn repeatable_container_value_element_rejects_mismatched_component_and_multidimensional_arrays() {
    let source = "import java.lang.annotation.Repeatable;\n\
        @interface Other {}\n\
        @Repeatable(OtherArrayContainer.class) @interface First {}\n\
        @interface OtherArrayContainer { Other[] value(); }\n\
        @Repeatable(MatrixContainer.class) @interface Second {}\n\
        @interface MatrixContainer { Second[][] value(); }\n\
        class Scope {\n\
            @Repeatable(Scope.NestedContainer.class) @interface Third {}\n\
            @interface NestedContainer { Third[] value(); }\n\
        }";
    let found = findings(source, RepeatableContainerCheck);
    assert_eq!(kinds(&found), [K::RepeatableContainerValueType; 2]);
    assert_eq!(
        found
            .iter()
            .map(|d| (d.args[0].as_str(), d.args[1].as_str()))
            .collect::<Vec<_>>(),
        [
            ("OtherArrayContainer", "First"),
            ("MatrixContainer", "Second"),
        ]
    );
}

#[test]
fn explicit_container_beside_repeated_annotations_reports_on_declarations_and_type_positions() {
    let source = "import java.lang.annotation.*;\n\
        @Target({ElementType.TYPE, ElementType.FIELD, ElementType.TYPE_USE})\n\
        @Repeatable(Many.class)\n\
        @interface Tag {}\n\
        @Target({ElementType.TYPE, ElementType.FIELD, ElementType.TYPE_USE})\n\
        @interface Many { Tag[] value(); }\n\
        class Box<T> {}\n\
        @Many({@Tag}) @Tag @Tag class ContainerFirst {\n\
            @Tag @Tag @Many({@Tag}) int containerLast;\n\
            Box<@Many({@Tag}) @Tag @Tag String> onTypeArgument;\n\
            int @Tag @Tag @Many({@Tag}) [] onArrayDimension;\n\
        }";
    let found = findings(source, RepeatableAnnotationCheck);
    assert_eq!(
        kinds(&found),
        [K::RepeatedAnnotationWithContainer; 4],
        "{found:?}"
    );
    assert!(found.iter().all(|d| at(source, d) == "@Many({@Tag})"));
    assert!(found.iter().all(|d| d.args[0] == "Many"));
}

#[test]
fn type_annotations_on_intersection_bounds_intersection_casts_and_constructor_type_args_check_type_use()
 {
    let source = "import java.lang.annotation.*;\n\
        @Target(ElementType.METHOD) @interface MethodOnly {}\n\
        @Target(ElementType.TYPE_USE) @interface Tu {}\n\
        class Base { <E> Base(E item) {} }\n\
        interface Marker {}\n\
        class Generic<T extends @MethodOnly Base & @MethodOnly Marker,\n\
                      U extends @Tu Base & @Tu Marker> {\n\
            Object build(Object raw) {\n\
                Object badNew = new <@MethodOnly String> @MethodOnly Base(\"\");\n\
                Object okNew = new <@Tu String> @Tu Base(\"\");\n\
                Object okCast = (@Tu Base & @Tu Marker) raw;\n\
                return (@MethodOnly Base & @MethodOnly Marker) badNew;\n\
            }\n\
        }";
    let (db, file) = fixture(source);
    let type_found = check(&db, file, TypeAnnotationCheck);
    assert_eq!(
        kinds(&type_found),
        [K::TypeAnnotationNotApplicable; 6],
        "{type_found:?}"
    );
    assert!(type_found.iter().all(|d| d.args[0] == "MethodOnly"));
    assert!(check(&db, file, AnnotationTargetCheck).is_empty());
}

#[test]
fn multi_file_declaration_and_use_checks_converge_after_simultaneous_edits() {
    let mut db = TestDb::new();
    let (meta_file, _) = db.add_file_at(
        "p/Audit.java",
        "package p;\n\
         import java.lang.annotation.*;\n\
         @Target(ElementType.METHOD)\n\
         public @interface Audit {\n\
             int code();\n\
             String tag();\n\
         }",
        Language::Java,
    );
    let use_src = "import p.Audit;\n\
        class Service {\n\
            @Audit(code = 1) int wrongTargetAndMissingTag;\n\
            @Audit(code = 1, tag = \"ok\") void cleanMethod() {}\n\
        }";
    let (use_file, _) = db.add_file_at("Service.java", use_src, Language::Java);
    db.seal_workspace();

    assert_eq!(
        kinds(&check(&db, use_file, AnnotationTargetCheck)),
        [K::AnnotationNotApplicable]
    );
    let missing = check(&db, use_file, AnnotationMissingElementCheck);
    assert_eq!(kinds(&missing), [K::AnnotationMissingElementValue]);
    assert_eq!(missing[0].args[1], "tag");

    // Expand `@Target` to include `FIELD` and give `tag()` a default value: both errors vanish.
    db.set_file_text(
        meta_file,
        "package p;\n\
         import java.lang.annotation.*;\n\
         @Target({ElementType.METHOD, ElementType.FIELD})\n\
         public @interface Audit {\n\
             int code();\n\
             String tag() default \"auto\";\n\
         }",
    );
    assert!(check(&db, use_file, AnnotationTargetCheck).is_empty());
    assert!(check(&db, use_file, AnnotationMissingElementCheck).is_empty());
}
