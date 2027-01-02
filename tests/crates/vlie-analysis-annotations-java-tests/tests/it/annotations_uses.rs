// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_annotations_java::annotations::{
    AnnotationMissingElementCheck, AnnotationUseCheck, NotAnAnnotationTypeCheck,
    RepeatableAnnotationCheck,
};
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_test_mocks::{
    ClassFileSpec, ClassMemberSpec, TestDb, class_file_bytes, install_class_archive,
};

use super::{at, check, findings, fixture, kinds};

#[test]
fn use_and_kind_checks_expose_expected_names_and_diagnostic_codes() {
    assert_eq!(AnnotationUseCheck.name(), "AnnotationUseCheck");
    assert_eq!(
        AnnotationUseCheck.codes(),
        &[
            K::DuplicateAnnotationMemberValue,
            K::RepeatedAnnotationTarget,
            K::InvalidFunctionalInterfaceAnnotation,
            K::UnresolvedTypeRef,
        ]
    );
    assert_eq!(
        AnnotationMissingElementCheck.name(),
        "AnnotationMissingElementCheck"
    );
    assert_eq!(
        AnnotationMissingElementCheck.codes(),
        &[K::AnnotationMissingElementValue]
    );
    assert_eq!(NotAnAnnotationTypeCheck.name(), "NotAnAnnotationTypeCheck");
    assert_eq!(NotAnAnnotationTypeCheck.codes(), &[K::NotAnAnnotationType]);
}

#[test]
fn qualified_and_unqualified_annotation_names_use_their_lexical_scope() {
    let source = "class Mark {} class Outer { @interface Mark {} @Mark int ok; }\n\
                  @Outer.Mark class A {} @Mark class B {} @Unknown class C {}";
    let found = findings(source, NotAnAnnotationTypeCheck);
    assert_eq!(kinds(&found), [K::NotAnAnnotationType]);
    assert_eq!(found[0].args[0], "Mark");
    assert_eq!(at(source, &found[0]), "@Mark");
    assert_eq!(
        usize::from(found[0].range.end()),
        source.find(" class B").unwrap()
    );
}

#[test]
fn not_an_annotation_type_reports_classes_interfaces_enums_records_and_nested_uses() {
    let source = "class PlainClass {}\n\
        interface PlainIface {}\n\
        enum PlainEnum { ONE }\n\
        record PlainRec(int x) {}\n\
        class Outer { static class NestedClass {} }\n\
        @interface Holder { Holder[] items() default {}; }\n\
        @PlainClass class A {}\n\
        @PlainIface class B {}\n\
        @PlainEnum class C {}\n\
        @PlainRec class D {}\n\
        @Outer.NestedClass class E {}\n\
        @Holder(items = {@PlainClass}) class F {}";
    let found = findings(source, NotAnAnnotationTypeCheck);
    assert_eq!(kinds(&found), [K::NotAnAnnotationType; 6]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        [
            "PlainClass",
            "PlainIface",
            "PlainEnum",
            "PlainRec",
            "NestedClass",
            "PlainClass",
        ]
    );
}

#[test]
fn type_parameters_and_local_classifiers_used_as_annotations_report_wrong_kind_not_unresolved() {
    let source = "class Base {}\n\
        class Host<@T T, @T U> extends @T Base {\n\
            @T int field;\n\
            <@M M> @M void generic() {}\n\
            void body() {\n\
                class LocalClass {}\n\
                interface LocalIface {}\n\
                enum LocalEnum { A }\n\
                record LocalRec(int v) {}\n\
                @interface LocalAnn {}\n\
                @LocalClass int a = 1;\n\
                @LocalIface int b = 2;\n\
                @LocalEnum int c = 3;\n\
                @LocalRec int d = 4;\n\
                @LocalAnn int e = 5;\n\
            }\n\
        }";
    let (db, file) = fixture(source);
    assert!(
        check(&db, file, AnnotationUseCheck)
            .iter()
            .all(|d| d.kind != K::UnresolvedTypeRef),
        "type parameters and local types must not trigger UnresolvedTypeRef"
    );
    let found = check(&db, file, NotAnAnnotationTypeCheck);
    assert_eq!(kinds(&found), [K::NotAnAnnotationType; 10], "{found:?}");
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        [
            "T",
            "T",
            "T",
            "T",
            "M",
            "M",
            "LocalClass",
            "LocalIface",
            "LocalEnum",
            "LocalRec",
        ]
    );
}

#[test]
fn local_annotation_declared_in_body_class_does_not_trigger_unresolved_or_wrong_kind() {
    let source = "class Host {\n\
        void f() {\n\
            class LocalOwner {\n\
                @interface InnerAnn {}\n\
                @InnerAnn int ok;\n\
            }\n\
        }\n\
    }";
    let (db, file) = fixture(source);
    assert!(check(&db, file, AnnotationUseCheck).is_empty());
    assert!(check(&db, file, NotAnAnnotationTypeCheck).is_empty());
}

#[test]
fn enclosing_type_variables_in_static_contexts_do_not_cascade_into_not_an_annotation_type() {
    let source = "class Outer<T> {\n\
        @T static int staticField;\n\
        @T static void staticMethod() {}\n\
        static <U> @U void ownStaticMethodTypeParam() {}\n\
        static class StaticNested { @T int x; }\n\
        class InnerNested { @T int y; }\n\
    }";
    let (db, file) = fixture(source);
    assert!(check(&db, file, AnnotationUseCheck).is_empty());
    let found = check(&db, file, NotAnAnnotationTypeCheck);
    assert_eq!(kinds(&found), [K::NotAnAnnotationType; 2], "{found:?}");
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["U", "T"]
    );
}

#[test]
fn unresolved_simple_annotation_name_does_not_consume_a_qualified_annotation() {
    let source = "@Unknown class A {} @p.Unknown class B {} @interface Known {} @Known class C {}";
    let found = findings(source, AnnotationUseCheck);
    assert_eq!(kinds(&found), [K::UnresolvedTypeRef]);
    assert_eq!(at(source, &found[0]), "Unknown");
}

#[test]
fn unresolved_simple_annotations_report_across_all_attributed_positions_and_skip_dangling_recovery()
{
    let source = "class Box<T> {}\n\
        @interface Inner {}\n\
        @interface Wrapper {\n\
            Inner value() default @MissingDefault;\n\
        }\n\
        record R(@MissingRec int x, int @MissingRecVarargs ... y) {\n\
            void f(Object @MissingVarargs ... xs) {\n\
                Box<@MissingWildcard ?> b = null;\n\
                int[][] arr = new int @MissingDim1 [1] @MissingDim2 [];\n\
            }\n\
            @Wrapper(@MissingNested)\n\
            int value() { return 0; }\n\
        }";
    let found = findings(source, AnnotationUseCheck);
    assert_eq!(kinds(&found), [K::UnresolvedTypeRef; 8], "{found:?}");
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        [
            "MissingDefault",
            "MissingRec",
            "MissingRecVarargs",
            "MissingVarargs",
            "MissingWildcard",
            "MissingDim1",
            "MissingDim2",
            "MissingNested",
        ]
    );

    // Dangling recovery annotations in class bodies and at EOF are not attributed by javac.
    for dangling in [
        "class Plain {} @Plain",
        "@MissingAtEof",
        "class Plain {} class C { @Plain }",
        "class C { @MissingInBody }",
    ] {
        let (db, file) = fixture(dangling);
        assert!(
            check(&db, file, AnnotationUseCheck).is_empty(),
            "{dangling}"
        );
        assert!(
            check(&db, file, NotAnAnnotationTypeCheck).is_empty(),
            "{dangling}"
        );
    }
}

#[test]
fn required_elements_are_reported_together_in_declaration_order() {
    let source = "@interface A { int value(); int other(); int optional() default 0; }\n\
                  @A class X {} @A(1) class Y {} @A(other=2, value=1) class Z {}";
    let found = findings(source, AnnotationMissingElementCheck);
    assert_eq!(kinds(&found), [K::AnnotationMissingElementValue; 2]);
    assert_eq!(
        found
            .iter()
            .map(|d| (at(source, d), d.args[1].as_str()))
            .collect::<Vec<_>>(),
        [("@A", "value, other"), ("@A(1)", "other")]
    );
}

#[test]
fn bare_value_beside_named_elements_does_not_satisfy_required_value_element() {
    let source = "@interface Config { int value(); int other(); }\n\
                  @interface AllOptional { int a() default 1; int b() default 2; }\n\
                  @Config(1, other = 2) class Bad {}\n\
                  @AllOptional class Good {}";
    let found = findings(source, AnnotationMissingElementCheck);
    assert_eq!(kinds(&found), [K::AnnotationMissingElementValue]);
    assert_eq!(found[0].args[0], "Config");
    assert_eq!(found[0].args[1], "value");
    assert_eq!(at(source, &found[0]), "@Config(1, other = 2)");
}

#[test]
fn required_elements_are_read_from_the_resolved_nested_annotation() {
    let source = "class A { @interface Mark { int x(); } } class B { @interface Mark { int x() default 0; } }\n\
                  @A.Mark class X {} @B.Mark class Y {}";
    let found = findings(source, AnnotationMissingElementCheck);
    assert_eq!(kinds(&found), [K::AnnotationMissingElementValue]);
    assert_eq!(at(source, &found[0]), "@A.Mark");
    assert_eq!(found[0].args[1], "x");
}

#[test]
fn required_elements_are_checked_on_nested_annotations_and_default_clauses() {
    let source = "@interface Inner { int id(); String tag(); }\n\
        @interface Outer {\n\
            Inner single() default @Inner(id = 1);\n\
            Inner[] many() default {@Inner, @Inner(id = 1, tag = \"ok\")};\n\
        }\n\
        @Outer(single = @Inner(tag = \"x\")) class Use {}";
    let found = findings(source, AnnotationMissingElementCheck);
    assert_eq!(kinds(&found), [K::AnnotationMissingElementValue; 3]);
    assert_eq!(
        found.iter().map(|d| d.args[1].as_str()).collect::<Vec<_>>(),
        ["tag", "id, tag", "id"]
    );
}

#[test]
fn required_annotation_elements_follow_changes_to_the_annotation_declaration() {
    let mut db = TestDb::new();
    let (definition, _) =
        db.add_java("package p; public @interface Mark { int value(); int optional() default 1; }");
    let source = "import p.Mark; @Mark class C {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = check(&db, file, AnnotationMissingElementCheck);
    assert_eq!(kinds(&found), [K::AnnotationMissingElementValue]);
    assert_eq!(at(source, &found[0]), "@Mark");
    db.set_file_text(
        definition,
        "package p; public @interface Mark { int value() default 0; int optional() default 1; }",
    );
    assert!(check(&db, file, AnnotationMissingElementCheck).is_empty());
    db.set_file_text(
        definition,
        "package p; public @interface Mark { int value() default 0; int optional(); }",
    );
    let found = check(&db, file, AnnotationMissingElementCheck);
    assert_eq!(kinds(&found), [K::AnnotationMissingElementValue]);
    assert_eq!(found[0].args[1], "optional");
}

#[test]
fn annotation_required_elements_revalidate_when_default_is_added() {
    let source = "@Mark class C {}";
    let (mut db, file) = fixture(source);
    let (target, _) = db.add_java("@interface Mark { int value(); }");
    db.seal_workspace();
    let found = check(&db, file, AnnotationMissingElementCheck);
    assert_eq!(found.len(), 1);
    db.set_file_text(target, "@interface Mark { int value() default 1; }");
    assert!(check(&db, file, AnnotationMissingElementCheck).is_empty());
}

#[test]
fn inherited_member_annotation_in_a_local_class_uses_its_declared_required_elements() {
    let source = "class Parent { @interface Mark { int value(); } } class Use { void f() { class Local extends Parent { @Mark int bad; @Mark(value=1) int good; } } }";
    let found = findings(source, AnnotationMissingElementCheck);
    assert_eq!(kinds(&found), [K::AnnotationMissingElementValue]);
    assert_eq!(at(source, &found[0]), "@Mark");
    assert_eq!(found[0].args[1], "value");
}

#[test]
fn binary_annotation_kind_is_read_but_source_only_member_requirements_are_skipped() {
    let mut db = TestDb::new();
    let source = "@api.Mark class A {} @api.Plain class B {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let mark = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Mark",
        access_flags: 0x2601,
        interfaces: &["java/lang/annotation/Annotation"],
        methods: &[ClassMemberSpec {
            name: "value",
            descriptor: "()I",
            access_flags: 0x0401,
            ..Default::default()
        }],
        ..Default::default()
    });
    let plain = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Plain",
        ..Default::default()
    });
    install_class_archive(
        &mut db,
        "annotations",
        &[("api/Mark.class", &mark), ("api/Plain.class", &plain)],
    );
    let found = check(&db, file, NotAnAnnotationTypeCheck);
    assert_eq!(kinds(&found), [K::NotAnAnnotationType]);
    assert_eq!(at(source, &found[0]), "@api.Plain");
    assert!(check(&db, file, AnnotationMissingElementCheck).is_empty());
}

#[test]
fn repeated_element_names_are_reported_at_later_occurrences() {
    let source = "@interface A { int x(); int y(); } @A(x=1,y=2,x=3,x=4) class C {}";
    let found = findings(source, AnnotationUseCheck);
    assert_eq!(kinds(&found), [K::DuplicateAnnotationMemberValue; 2]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["x", "x"]
    );
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("x=3").unwrap()
    );
    assert_eq!(
        usize::from(found[1].range.start()),
        source.find("x=4").unwrap()
    );
}

#[test]
fn repeated_annotation_value_names_are_independent_across_nested_annotation_expressions() {
    let source = "@interface Inner { int a(); int b() default 0; } @interface Outer { Inner[] value(); } @Outer({@Inner(a=1,a=2),@Inner(a=3,b=4),@Inner(a=5,b=6,b=7)}) class C {}";
    let found = findings(source, AnnotationUseCheck);
    assert_eq!(kinds(&found), [K::DuplicateAnnotationMemberValue; 2]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["a", "b"]
    );
}

#[test]
fn duplicated_target_constants_are_reported_on_second_and_later_occurrences() {
    let mut db = TestDb::new();
    db.add_java("package java.lang.annotation; public enum ElementType { TYPE, METHOD }");
    db.add_java(
        "package java.lang.annotation; public @interface Target { ElementType[] value(); }",
    );
    let source = "import java.lang.annotation.*; @Target({ElementType.TYPE, ElementType.METHOD, ElementType.TYPE, ElementType.TYPE}) @interface A {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = check(&db, file, AnnotationUseCheck);
    assert_eq!(kinds(&found), [K::RepeatedAnnotationTarget; 2]);
    assert!(found.iter().all(|d| d.args[0] == "TYPE"));
}

#[test]
fn target_duplicates_are_detected_across_static_imports_named_value_and_empty_target_forms() {
    let mut db = TestDb::new();
    db.add_java("package java.lang.annotation; public enum ElementType { TYPE, FIELD, METHOD }");
    db.add_java(
        "package java.lang.annotation; public @interface Target { ElementType[] value(); }",
    );
    let source = "import java.lang.annotation.*;\n\
        import static java.lang.annotation.ElementType.*;\n\
        @Target(value = {ElementType.FIELD, FIELD, METHOD, ElementType.METHOD}) @interface Mixed {}\n\
        @Target(ElementType.TYPE) @interface Single {}\n\
        @Target({}) @interface Empty {}\n\
        @Target() @interface NoArgs {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = check(&db, file, AnnotationUseCheck);
    assert_eq!(kinds(&found), [K::RepeatedAnnotationTarget; 2]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["FIELD", "METHOD"]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["FIELD", "ElementType.METHOD"]
    );
}

#[test]
fn unnamed_pattern_annotations_are_discarded_before_name_and_value_checks() {
    use vlie_analysis_annotations_java::annotation_values::AnnotationElementValueCheck;

    let source = "@interface A { int value(); } class Ordinary {} record Box(Object x) {} class C { boolean m(Object o) { return o instanceof Box(@A _) || o instanceof Box(@A(\"bad\") _) || o instanceof Box(@Ordinary _) || o instanceof Box(@A(1) @A(2) _); } }";
    let (db, file) = fixture(source);
    assert!(check(&db, file, AnnotationMissingElementCheck).is_empty());
    assert!(check(&db, file, AnnotationElementValueCheck).is_empty());
    assert!(check(&db, file, NotAnAnnotationTypeCheck).is_empty());
    assert!(check(&db, file, RepeatableAnnotationCheck).is_empty());
}

#[test]
fn functional_interface_annotation_on_noninterface_has_wrong_kind() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public @interface FunctionalInterface {}");
    let (file, _) = db.add_java(
        "@FunctionalInterface class C {} @FunctionalInterface interface I { void run(); }",
    );
    db.seal_workspace();
    let found = check(&db, file, AnnotationUseCheck);
    assert_eq!(kinds(&found), [K::InvalidFunctionalInterfaceAnnotation]);
    assert_eq!(found[0].args[0], "C");
}

#[test]
fn functional_interface_annotation_rejects_enums_records_annotations_and_object_only_interfaces() {
    let mut db = TestDb::new();
    db.add_java(
        "package java.lang; public class Object {\n\
            public int hashCode() { return 0; }\n\
            public boolean equals(Object o) { return false; }\n\
            public String toString() { return \"\"; }\n\
            protected Object clone() { return this; }\n\
        }",
    );
    db.add_java("package java.lang; public class String {}");
    db.add_java("package java.lang; public @interface FunctionalInterface {}");
    let source = "@FunctionalInterface enum BadEnum { ONE }\n\
        @FunctionalInterface record BadRec(int x) {}\n\
        @FunctionalInterface @interface BadAnn {}\n\
        @FunctionalInterface interface OnlyObject { int hashCode(); boolean equals(Object o); String toString(); }\n\
        @FunctionalInterface interface ValidWithHelpers {\n\
            void execute();\n\
            boolean equals(Object o);\n\
            String toString();\n\
            default void after() {}\n\
            static void utility() {}\n\
            private void secret() {}\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = check(&db, file, AnnotationUseCheck);
    assert_eq!(kinds(&found), [K::InvalidFunctionalInterfaceAnnotation; 4]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["BadEnum", "BadRec", "BadAnn", "OnlyObject"]
    );
}

#[test]
fn functional_interface_check_distinguishes_zero_one_and_multiple_abstract_methods() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public @interface FunctionalInterface {}");
    let source = "@FunctionalInterface interface Empty {} @FunctionalInterface interface Single { void run(); default void done() {} } @FunctionalInterface interface Many { void run(); void stop(); }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = check(&db, file, AnnotationUseCheck);
    assert_eq!(kinds(&found), [K::InvalidFunctionalInterfaceAnnotation; 2]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["Empty", "Many"]
    );
}

#[test]
fn custom_functional_interface_annotation_does_not_invoke_platform_checks() {
    let source = "@interface FunctionalInterface {} @FunctionalInterface interface Empty {} @FunctionalInterface class C {}";
    assert!(findings(source, AnnotationUseCheck).is_empty());
}

#[test]
fn functional_interface_annotation_reads_merged_abstract_signatures_and_default_methods() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object { public int hashCode(){return 0;} public boolean equals(Object other){return false;} }");
    db.add_java("package java.lang; public @interface FunctionalInterface {}");
    let source = "interface A<T> { T run(T x); } interface B { C run(C x); } @FunctionalInterface interface Merged extends A<C>, B { default void helper() {} } @FunctionalInterface interface Extra extends A<C>, B { void extra(); } @FunctionalInterface interface Empty { default void run() {} } class C {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = check(&db, file, AnnotationUseCheck);
    assert_eq!(kinds(&found), [K::InvalidFunctionalInterfaceAnnotation; 2]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["Extra", "Empty"]
    );
}

#[test]
fn functional_interface_annotation_reads_local_interface_abstract_methods() {
    let source = "class Host { void f() { @FunctionalInterface interface Empty {} @FunctionalInterface interface Good { void run(); } @FunctionalInterface interface Several { void run(); void stop(); } @FunctionalInterface class Ordinary {} interface Parent { void run(); } @FunctionalInterface interface Child extends Parent { boolean equals(Object other); } } }";
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public @interface FunctionalInterface {}");
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = check(&db, file, AnnotationUseCheck);
    assert_eq!(kinds(&found), [K::InvalidFunctionalInterfaceAnnotation; 3]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["Empty", "Several", "Ordinary"]
    );
}

#[test]
fn binary_functional_interface_methods_count_only_abstract_instance_signatures() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public @interface FunctionalInterface {}");
    let source = "@FunctionalInterface interface Good extends api.Base {} @FunctionalInterface interface Bad extends api.Base { void other(); }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let base = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Base",
        access_flags: 0x0601,
        methods: &[
            ClassMemberSpec {
                name: "take",
                descriptor: "(I)V",
                access_flags: 0x0401,
                ..Default::default()
            },
            ClassMemberSpec {
                name: "helper",
                descriptor: "()V",
                access_flags: 0x0009,
                ..Default::default()
            },
            ClassMemberSpec {
                name: "defaulted",
                descriptor: "()V",
                access_flags: 0x0001,
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    install_class_archive(&mut db, "base", &[("api/Base.class", &base)]);
    let found = check(&db, file, AnnotationUseCheck);
    assert_eq!(kinds(&found), [K::InvalidFunctionalInterfaceAnnotation]);
    assert_eq!(found[0].args[0], "Bad");
}

#[test]
fn functional_interface_revalidates_when_superinterface_gains_or_loses_abstract_method() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public @interface FunctionalInterface {}");
    let (base, _) = db.add_java("package p; public interface Base { void run(); }");
    let (sub, _) = db.add_java("import p.Base; @FunctionalInterface interface Sub extends Base {}");
    db.seal_workspace();

    assert!(check(&db, sub, AnnotationUseCheck).is_empty());

    db.set_file_text(
        base,
        "package p; public interface Base { void run(); void second(); }",
    );
    assert_eq!(
        kinds(&check(&db, sub, AnnotationUseCheck)),
        [K::InvalidFunctionalInterfaceAnnotation]
    );

    db.set_file_text(
        base,
        "package p; public interface Base { void run(); default void second() {} }",
    );
    assert!(check(&db, sub, AnnotationUseCheck).is_empty());
}
