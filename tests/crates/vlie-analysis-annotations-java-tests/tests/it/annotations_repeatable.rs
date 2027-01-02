// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_annotations_java::annotations::{
    AnnotationTargetCheck, RepeatableAnnotationCheck, RepeatableContainerCheck,
};
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_test_mocks::{ClassFileSpec, TestDb, class_file_bytes, install_class_archive};

use super::{at, check, findings, fixture, kinds, set_java_release};

#[test]
fn repeatable_checks_expose_expected_names_and_diagnostic_codes() {
    assert_eq!(RepeatableContainerCheck.name(), "RepeatableContainerCheck");
    assert_eq!(
        RepeatableContainerCheck.codes(),
        &[
            K::RepeatableContainerWithoutValue,
            K::RepeatableContainerValueType,
            K::RepeatableContainerElementWithoutDefault,
            K::RepeatableContainerRetention,
            K::RepeatableContainerTarget,
            K::RepeatableContainerNotDocumented,
            K::RepeatableContainerNotInherited,
        ]
    );
    assert_eq!(
        RepeatableAnnotationCheck.name(),
        "RepeatableAnnotationCheck"
    );
    assert_eq!(
        RepeatableAnnotationCheck.codes(),
        &[
            K::InvalidRepeatableAnnotation,
            K::RepeatableContainerWithoutValue,
            K::RepeatableContainerValueType,
            K::RepeatedAnnotationWithContainer,
            K::RepeatableContainerNotApplicable,
        ]
    );
}

#[test]
fn nonrepeatable_annotation_reports_second_and_later_occurrences_only() {
    let source = "@interface A {} @A @A @A class C {} @A class D {}";
    let found = findings(source, RepeatableAnnotationCheck);
    assert_eq!(kinds(&found), [K::InvalidRepeatableAnnotation; 2]);
    let before = usize::from(found[0].range.start());
    let raw = &source[found[0].range];
    assert_eq!(
        before + raw.len() - raw.trim_start().len(),
        source.find("@A @A class C").unwrap()
    );
    assert_eq!(at(source, &found[1]), "@A");
}

#[test]
fn repeated_annotations_compare_type_identity_and_place() {
    let source = "class One { @interface A {} } class Two { @interface A {} }\n\
                  @One.A @Two.A class C {} @One.A class D {}";
    assert!(findings(source, RepeatableAnnotationCheck).is_empty());
}

#[test]
fn repeatable_container_must_have_a_matching_value_and_other_defaults() {
    for (container, expected) in [
        (
            "@interface Many {}",
            Some(K::RepeatableContainerWithoutValue),
        ),
        (
            "@interface Many { A value(); }",
            Some(K::RepeatableContainerValueType),
        ),
        (
            "@interface Many { int[] value(); }",
            Some(K::RepeatableContainerValueType),
        ),
        (
            "@interface Many { A[] value(); int n(); }",
            Some(K::RepeatableContainerElementWithoutDefault),
        ),
        ("@interface Many { A[] value(); int n() default 1; }", None),
    ] {
        let source = format!(
            "import java.lang.annotation.Repeatable; @Repeatable(Many.class) @interface A {{}} {container}"
        );
        let found = findings(&source, RepeatableContainerCheck);
        assert_eq!(
            kinds(&found),
            expected.into_iter().collect::<Vec<_>>(),
            "{container}"
        );
    }
}

#[test]
fn repeatable_container_names_last_nondefault_element_and_ignores_constants_or_nested_types() {
    let source = "import java.lang.annotation.Repeatable;\n\
        @Repeatable(BrokenMany.class) @interface A {}\n\
        @interface BrokenMany {\n\
            int CONSTANT = 1;\n\
            @interface Helper {}\n\
            A[] value();\n\
            int firstMissing();\n\
            String lastMissing();\n\
            int hasDefault() default 7;\n\
        }\n\
        @Repeatable(CleanMany.class) @interface B {}\n\
        @interface CleanMany {\n\
            int CONSTANT = 2;\n\
            class Helper {}\n\
            B[] value();\n\
        }";
    let found = findings(source, RepeatableContainerCheck);
    assert_eq!(kinds(&found), [K::RepeatableContainerElementWithoutDefault]);
    assert_eq!(found[0].args[0], "BrokenMany");
    assert_eq!(found[0].args[1], "lastMissing");
}

#[test]
fn repeatable_container_meta_annotations_must_preserve_the_repeated_annotation_contract() {
    for (own, container, expected) in [
        (
            "@Retention(RetentionPolicy.RUNTIME)",
            "",
            Some(K::RepeatableContainerRetention),
        ),
        ("@Retention(RetentionPolicy.SOURCE)", "", None),
        ("", "@Retention(RetentionPolicy.RUNTIME)", None),
        ("@Documented", "", Some(K::RepeatableContainerNotDocumented)),
        ("@Documented", "@Documented", None),
        ("@Inherited", "", Some(K::RepeatableContainerNotInherited)),
        ("@Inherited", "@Inherited", None),
        (
            "@Target(ElementType.METHOD)",
            "@Target(ElementType.FIELD)",
            Some(K::RepeatableContainerTarget),
        ),
        (
            "@Target(ElementType.TYPE)",
            "@Target(ElementType.ANNOTATION_TYPE)",
            None,
        ),
        (
            "@Target(ElementType.TYPE_USE)",
            "@Target(ElementType.TYPE_PARAMETER)",
            None,
        ),
    ] {
        let source = format!(
            "import java.lang.annotation.*; {own} @Repeatable(Many.class) @interface A {{}} {container} @interface Many {{ A[] value(); }}"
        );
        let found = findings(&source, RepeatableContainerCheck);
        assert_eq!(
            kinds(&found),
            expected.into_iter().collect::<Vec<_>>(),
            "{source}"
        );
    }
}

#[test]
fn repeatable_container_retention_matrix_covers_explicit_source_class_default_and_runtime() {
    let policies = [
        ("@Retention(RetentionPolicy.SOURCE)", 0u8),
        ("@Retention(RetentionPolicy.CLASS)", 1u8),
        ("", 1u8),
        ("@Retention(RetentionPolicy.RUNTIME)", 2u8),
    ];
    for (own_meta, own_rank) in policies {
        for (container_meta, container_rank) in policies {
            let source = format!(
                "import java.lang.annotation.*;\n\
                 {own_meta} @Repeatable(Many.class) @interface A {{}}\n\
                 {container_meta} @interface Many {{ A[] value(); }}"
            );
            let found = findings(&source, RepeatableContainerCheck);
            let expected = if container_rank < own_rank {
                vec![K::RepeatableContainerRetention]
            } else {
                vec![]
            };
            assert_eq!(
                kinds(&found),
                expected,
                "own={own_meta:?}, container={container_meta:?}"
            );
        }
    }
}

#[test]
fn repeatable_container_target_subset_rules_cover_default_targets_and_type_use_expansions() {
    for (own_target, container_target, valid) in [
        (
            "",
            "@Target({ElementType.TYPE, ElementType.FIELD, ElementType.RECORD_COMPONENT})",
            true,
        ),
        ("", "@Target(ElementType.TYPE_PARAMETER)", false),
        ("", "@Target(ElementType.TYPE_USE)", false),
        ("", "@Target({})", true),
        (
            "@Target(ElementType.TYPE_USE)",
            "@Target({ElementType.TYPE, ElementType.ANNOTATION_TYPE, ElementType.TYPE_PARAMETER, ElementType.TYPE_USE})",
            true,
        ),
        (
            "@Target(ElementType.TYPE_USE)",
            "@Target(ElementType.FIELD)",
            false,
        ),
        (
            "@Target(ElementType.ANNOTATION_TYPE)",
            "@Target(ElementType.TYPE)",
            false,
        ),
        (
            "@Target(ElementType.TYPE)",
            "@Target({ElementType.TYPE, ElementType.ANNOTATION_TYPE})",
            true,
        ),
    ] {
        let source = format!(
            "import java.lang.annotation.*;\n\
             {own_target} @Repeatable(Many.class) @interface A {{}}\n\
             {container_target} @interface Many {{ A[] value(); }}"
        );
        let found = findings(&source, RepeatableContainerCheck);
        assert_eq!(
            kinds(&found),
            if valid {
                vec![]
            } else {
                vec![K::RepeatableContainerTarget]
            },
            "{source}"
        );
    }
}

#[test]
fn repeatable_container_accumulates_multiple_independent_contract_faults_on_one_declaration() {
    let source = "import java.lang.annotation.*;\n\
        @Documented\n\
        @Inherited\n\
        @Retention(RetentionPolicy.RUNTIME)\n\
        @Target(ElementType.TYPE)\n\
        @Repeatable(Many.class)\n\
        @interface A {}\n\
        @Retention(RetentionPolicy.SOURCE)\n\
        @Target(ElementType.METHOD)\n\
        @interface Many {}";
    let found = findings(source, RepeatableContainerCheck);
    assert_eq!(
        kinds(&found),
        [
            K::RepeatableContainerWithoutValue,
            K::RepeatableContainerRetention,
            K::RepeatableContainerNotDocumented,
            K::RepeatableContainerNotInherited,
            K::RepeatableContainerTarget,
        ]
    );
}

#[test]
fn repeatable_container_check_skips_non_annotation_unresolved_or_primitive_containers() {
    let source = "import java.lang.annotation.Repeatable;\n\
        class Plain {}\n\
        @Repeatable(Plain.class) @interface UsingClass {}\n\
        @Repeatable(Missing.class) @interface UsingMissing {}\n\
        @Repeatable(int.class) @interface UsingPrimitive {}\n\
        @Repeatable() @interface UsingEmpty {}";
    assert!(findings(source, RepeatableContainerCheck).is_empty());
}

#[test]
fn custom_retention_inherited_and_documented_do_not_constrain_a_real_repeatable_type() {
    let source = "@interface Documented {} @interface Inherited {} enum Policy { RUNTIME } @interface Retention { Policy value(); } @java.lang.annotation.Repeatable(Many.class) @Documented @Inherited @Retention(Policy.RUNTIME) @interface One {} @interface Many { One[] value(); } @One @One class C {}";
    assert!(findings(source, RepeatableContainerCheck).is_empty());
    assert!(findings(source, RepeatableAnnotationCheck).is_empty());
}

#[test]
fn repeating_with_explicit_container_reports_at_that_container() {
    let prefix = "import java.lang.annotation.Repeatable; @Repeatable(Many.class) @interface A {} @interface Many { A[] value(); } ";
    let valid = format!("{prefix}@A @A class C {{}}");
    assert!(findings(&valid, RepeatableAnnotationCheck).is_empty());
    let invalid = format!("{prefix}@A @Many({{@A}}) @A class C {{}}");
    let found = findings(&invalid, RepeatableAnnotationCheck);
    assert_eq!(kinds(&found), [K::RepeatedAnnotationWithContainer]);
    assert_eq!(at(&invalid, &found[0]), "@Many({@A})");
}

#[test]
fn repeated_annotation_requires_container_that_applies_to_the_usage() {
    let source = "import java.lang.annotation.*; @Target({ElementType.FIELD, ElementType.METHOD})\n\
                  @Repeatable(Many.class) @interface A {} @Target(ElementType.METHOD) @interface Many { A[] value(); }\n\
                  class C { @A @A int field; @A @A void f() {} }";
    let found = findings(source, RepeatableAnnotationCheck);
    assert_eq!(kinds(&found), [K::RepeatableContainerNotApplicable]);
    assert_eq!(at(source, &found[0]), "@A");
}

#[test]
fn repeatable_container_faults_are_checked_at_repeated_uses() {
    for (declaration, expected) in [
        (
            "@interface Many {}",
            vec![K::RepeatableContainerWithoutValue; 2],
        ),
        (
            "@interface Many { A value(); }",
            vec![K::RepeatableContainerValueType; 2],
        ),
        (
            "@interface Many { A[] value(); int other(); }",
            vec![K::InvalidRepeatableAnnotation],
        ),
        (
            "@interface Many { A[] value(); int other() default 1; }",
            vec![],
        ),
        ("class Many {}", vec![]),
    ] {
        let source = format!(
            "import java.lang.annotation.Repeatable; @Repeatable(Many.class) @interface A {{}} {declaration} @A @A class C {{}}"
        );
        let found = findings(&source, RepeatableAnnotationCheck);
        assert_eq!(kinds(&found), expected, "{source}");
        assert!(found.iter().all(|d| at(&source, d) == "@A"));
    }
}

#[test]
fn type_use_repetitions_do_not_cross_array_dimensions_and_require_type_use_container() {
    let prefix = "import java.lang.annotation.*; @Target(ElementType.TYPE_USE) @interface A {} ";
    for (ty, expected) in [("int @A [] @A []", false), ("int @A @A []", true)] {
        let source = format!("{prefix}class C {{ {ty} values; }}");
        let found = findings(&source, RepeatableAnnotationCheck);
        assert_eq!(
            kinds(&found),
            if expected {
                vec![K::InvalidRepeatableAnnotation]
            } else {
                vec![]
            },
            "{source}"
        );
    }
    let source = "import java.lang.annotation.*; @Target({ElementType.TYPE_USE,ElementType.METHOD}) @Repeatable(Many.class) @interface A {} @Target(ElementType.METHOD) @interface Many { A[] value(); } class List<T> {} class C { List<@A @A String> fields; }";
    let found = findings(source, RepeatableAnnotationCheck);
    assert_eq!(kinds(&found), [K::RepeatableContainerNotApplicable]);
    assert_eq!(at(source, &found[0]), "@A");
}

#[test]
fn repeated_annotations_across_generic_method_headers_wildcards_new_arrays_and_varargs() {
    let source = "import java.lang.annotation.*;\n\
        @Target({ElementType.METHOD, ElementType.TYPE_USE}) @interface Tag {}\n\
        class Box<T> {}\n\
        record Rec(int @Tag @Tag ... badRecVarargs) {}\n\
        class C {\n\
            <T> @Tag @Tag void afterTypeParams() {}\n\
            @Tag <T> @Tag int splitAcrossTypeParams() { return 0; }\n\
            void varargs(String @Tag @Tag ... xs) {\n\
                Box<@Tag @Tag ?> wild = null;\n\
                int[][] arr = new int @Tag @Tag [1] @Tag [];\n\
            }\n\
        }";
    let found = findings(source, RepeatableAnnotationCheck);
    assert_eq!(
        kinds(&found),
        [K::InvalidRepeatableAnnotation; 6],
        "{found:?}"
    );
}

#[test]
fn repeatable_type_use_container_must_apply_to_void_methods_and_inferred_variables() {
    let source = "import java.lang.annotation.*; @Target({ElementType.TYPE_USE, ElementType.METHOD, ElementType.LOCAL_VARIABLE, ElementType.PARAMETER}) @Repeatable(Many.class) @interface A {} @Target(ElementType.TYPE_USE) @interface Many { A[] value(); } class C { @A @A void f() {} @A @A int g() { return 1; } void m() { @A @A var i = 0; @A @A int j = 0; } interface Task { int apply(int x); } Task f = (@A @A var i) -> i; Task g = (@A @A int i) -> i; }";
    let found = findings(source, RepeatableAnnotationCheck);
    assert_eq!(
        kinds(&found),
        [K::RepeatableContainerNotApplicable; 3],
        "{found:?}"
    );
    assert_eq!(
        found
            .iter()
            .map(|d| usize::from(d.range.start()) + source[d.range].find('@').unwrap())
            .collect::<Vec<_>>(),
        [
            source.find("@A @A void").unwrap(),
            source.find("@A @A var").unwrap(),
            source.rfind("@A @A var").unwrap()
        ]
    );
    assert!(findings(source, AnnotationTargetCheck).is_empty());
}

#[test]
fn repeated_annotations_on_type_parameters_and_record_components_are_checked_per_declaration() {
    let source = "import java.lang.annotation.*; @Target(ElementType.TYPE_PARAMETER) @interface A {} @Target(ElementType.RECORD_COMPONENT) @interface B {} class C<@A @A T,@A U> { <@A @A V> void f() {} } record R(@B @B int n,@B int m) {}";
    let found = findings(source, RepeatableAnnotationCheck);
    assert_eq!(
        kinds(&found),
        [K::InvalidRepeatableAnnotation; 3],
        "{found:?}"
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["@A", "@A", "@B"]
    );
}

#[test]
fn repeatable_container_checks_type_parameters_but_defers_record_components() {
    let source = "import java.lang.annotation.*; @Target({ElementType.TYPE_PARAMETER,ElementType.RECORD_COMPONENT,ElementType.TYPE}) @Repeatable(Many.class) @interface A {} @Target(ElementType.TYPE) @interface Many { A[] value(); } @A @A class C<@A @A T> {} record R(@A @A int n) {}";
    let found = findings(source, RepeatableAnnotationCheck);
    assert_eq!(
        kinds(&found),
        [K::RepeatableContainerNotApplicable],
        "{found:?}"
    );
    assert_eq!(at(source, &found[0]), "@A");
    assert_eq!(
        usize::from(found[0].range.start()) + source[found[0].range].find('@').unwrap(),
        source.find("<@A @A T>").unwrap() + 1
    );
}

#[test]
fn targetless_repeatable_container_on_type_parameter_depends_on_java_fourteen_release() {
    let source = "import java.lang.annotation.*;\n\
        @Target(ElementType.TYPE_PARAMETER)\n\
        @Repeatable(Many.class)\n\
        @interface A {}\n\
        @interface Many { A[] value(); }\n\
        class C<@A @A T> {}";
    let (mut db, file) = fixture(source);
    for (java, expected) in [
        (8, vec![K::RepeatableContainerNotApplicable]),
        (13, vec![K::RepeatableContainerNotApplicable]),
        (14, vec![]),
        (25, vec![]),
        (13, vec![K::RepeatableContainerNotApplicable]),
    ] {
        set_java_release(&mut db, java, false);
        let found = check(&db, file, RepeatableAnnotationCheck);
        assert_eq!(kinds(&found), expected, "Java {java}: {found:?}");
    }
}

#[test]
fn repeated_binary_or_non_annotation_types_do_not_emit_duplicate_repeatability_errors() {
    let mut db = TestDb::new();
    let source = "class Plain {}\n\
        @Plain @Plain class UsingPlain {}\n\
        @api.BinAnn @api.BinAnn class UsingBinary {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let bin_ann = class_file_bytes(&ClassFileSpec {
        internal_name: "api/BinAnn",
        access_flags: 0x2601,
        interfaces: &["java/lang/annotation/Annotation"],
        ..Default::default()
    });
    install_class_archive(&mut db, "bin-rep", &[("api/BinAnn.class", &bin_ann)]);
    assert!(check(&db, file, RepeatableAnnotationCheck).is_empty());
}

#[test]
fn repeatable_container_and_repeated_uses_revalidate_across_file_edits() {
    let mut db = TestDb::new();
    let (ann_file, _) = db.add_java(
        "package p; import java.lang.annotation.*;\n\
         @Repeatable(Many.class) public @interface Tag {}",
    );
    let (container_file, _) = db.add_java("package p; public @interface Many {}");
    let (use_file, _) = db.add_java("import p.*; @Tag @Tag class Use {}");
    db.seal_workspace();

    assert_eq!(
        kinds(&check(&db, ann_file, RepeatableContainerCheck)),
        [K::RepeatableContainerWithoutValue]
    );
    assert_eq!(
        kinds(&check(&db, use_file, RepeatableAnnotationCheck)),
        [K::RepeatableContainerWithoutValue; 2]
    );

    db.set_file_text(
        container_file,
        "package p; public @interface Many { Tag[] value(); }",
    );
    assert!(check(&db, ann_file, RepeatableContainerCheck).is_empty());
    assert!(check(&db, use_file, RepeatableAnnotationCheck).is_empty());

    db.set_file_text(ann_file, "package p; public @interface Tag {}");
    assert_eq!(
        kinds(&check(&db, use_file, RepeatableAnnotationCheck)),
        [K::InvalidRepeatableAnnotation]
    );
}
