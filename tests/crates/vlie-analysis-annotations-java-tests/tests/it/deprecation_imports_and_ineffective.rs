// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_annotations_java::deprecation::{
    DeprecatedTypeUseCheck, IneffectiveDeprecatedAnnotationCheck, ProfileImportCheck,
};
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_salsa::Language;
use vlie_test_mocks::{
    ClassFileSpec, ClassMemberSpec, InnerClassSpec, class_file_bytes, install_class_archive,
};

use super::deprecation::{deprecated_use, standard_deprecated};
use super::{
    at, check, disable, enable, kinds, profile_class_bytes, set_java_release, set_javac_flags,
};

#[test]
fn import_and_ineffective_checks_expose_expected_names_and_codes() {
    assert_eq!(ProfileImportCheck.name(), "ProfileImportCheck");
    assert_eq!(
        ProfileImportCheck.codes(),
        &[
            K::NotInProfile,
            K::ForRemovalApiUse,
            K::DeprecatedApiUse,
            K::InternalProprietaryApiUse,
        ]
    );
    assert_eq!(
        IneffectiveDeprecatedAnnotationCheck.name(),
        "IneffectiveDeprecatedAnnotationCheck"
    );
    assert_eq!(
        IneffectiveDeprecatedAnnotationCheck.codes(),
        &[K::IneffectiveDeprecatedAnnotation]
    );
}

#[test]
fn profile_import_check_skips_when_profile_and_all_lints_are_disabled() {
    let mut db = standard_deprecated();
    db.add_java(
        "package p; /** @deprecated old. */ public class Old { public static class Inner {} }",
    );
    let (file, _) = db.add_java("import p.Old.Inner; class C {}");
    db.seal_workspace();
    disable(
        &mut db,
        &[
            K::ForRemovalApiUse,
            K::DeprecatedApiUse,
            K::InternalProprietaryApiUse,
        ],
    );
    assert!(check(&db, file, ProfileImportCheck).is_empty());
}

#[test]
fn import_qualifier_deprecation_is_distinct_from_imported_type_deprecation() {
    let mut db = standard_deprecated();
    db.add_java(
        "package p; /** @deprecated old. */ public class Old { public static class Inner {} }",
    );
    let (file, _) = db.add_java("import p.Old; import p.Old.Inner; class C {}");
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse]);
    let found = check(&db, file, ProfileImportCheck);
    assert_eq!(kinds(&found), [K::DeprecatedApiUse]);
    assert_eq!(found[0].args[0], "p.Old");
}

#[test]
fn deprecated_qualifiers_are_not_reported_in_imports_by_type_use_check() {
    let mut db = standard_deprecated();
    db.add_java(
        "package p; /** @deprecated Old. */ public class Old { public static class Nested {} }",
    );
    let source = "import p.Old.Nested; class C { Nested n; }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse]);
    assert!(check(&db, file, DeprecatedTypeUseCheck).is_empty());
    assert_eq!(
        kinds(&check(&db, file, ProfileImportCheck)),
        [K::DeprecatedApiUse]
    );
}

#[test]
fn deprecation_on_imported_types_is_elided_starting_at_java_nine() {
    let mut db = standard_deprecated();
    db.add_java("package p; /** @deprecated Old. */ public class Old { public static class Inner {} public static int X; }");
    let source =
        "import p.Old; import p.Old.Inner; import static p.Old.X; import p.Old.*; class C {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse]);
    for (java, count) in [(8, 5), (9, 3), (27, 3)] {
        set_java_release(&mut db, java, false);
        let found = check(&db, file, ProfileImportCheck);
        assert_eq!(
            kinds(&found),
            vec![K::DeprecatedApiUse; count],
            "Java {java}"
        );
        assert!(found.iter().all(|d| d.args[0] == "p.Old"));
    }
}

#[test]
fn source_class_deprecated_only_by_annotation_is_not_reported_on_imports_unlike_doc_tagged_or_binary()
 {
    let mut db = standard_deprecated();
    db.add_java(
        "package p; @Deprecated(forRemoval=true) public class SourceAnnotatedOnly {\n\
             public static class Nested {}\n\
             public static final int CONST = 1;\n\
         }",
    );
    db.add_java(
        "package p; /** @deprecated doc tag */ @Deprecated(forRemoval=true) public class DocAndRemoval {\n\
             public static class Nested {}\n\
         }",
    );
    let source = "import module java.base;\n\
        import p.SourceAnnotatedOnly;\n\
        import p.SourceAnnotatedOnly.Nested;\n\
        import static p.SourceAnnotatedOnly.CONST;\n\
        import p.DocAndRemoval.Nested;\n\
        class C {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    set_java_release(&mut db, 8, false);
    enable(&mut db, &[K::DeprecatedApiUse, K::ForRemovalApiUse]);

    // At Java 8, `import p.DocAndRemoval.Nested;` checks qualifier + whole path (twice for DocAndRemoval),
    // while `import module java.base;` and `SourceAnnotatedOnly` (lacking doc-comment `@deprecated`) emit 0!
    let found = check(&db, file, ProfileImportCheck);
    assert_eq!(kinds(&found), [K::ForRemovalApiUse; 2], "{found:?}");
    assert!(found.iter().all(|d| d.args[0] == "p.DocAndRemoval"));
}

#[test]
fn compact_profile_violations_report_on_named_static_and_star_imports_at_java_eight() {
    let mut db = standard_deprecated();
    let source = "import api.Outer;\n\
        import api.Outer.*;\n\
        import static api.Outer.VALUE;\n\
        import static api.Outer.*;\n\
        import api.CompactOneOk;\n\
        class C {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    // Build `api.Outer` with profile 2 + static constant `VALUE` + nested class, and `api.CompactOneOk` with profile 1.
    let outer_profile2 = profile_class_bytes("api/Outer", 2);
    let ok_profile1 = profile_class_bytes("api/CompactOneOk", 1);
    let inner_specs = &[InnerClassSpec {
        internal_name: "api/Outer$Inner",
        outer_internal: Some("api/Outer"),
        inner_simple: Some("Inner"),
        access_flags: 0x0009,
    }];
    let inner = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Outer$Inner",
        inner_classes: inner_specs,
        fields: &[ClassMemberSpec {
            name: "VALUE",
            descriptor: "I",
            access_flags: 0x0019,
            constant_int: Some(1),
            ..Default::default()
        }],
        ..Default::default()
    });
    install_class_archive(
        &mut db,
        "import-profiles",
        &[
            ("api/Outer.class", &outer_profile2),
            ("api/Outer$Inner.class", &inner),
            ("api/CompactOneOk.class", &ok_profile1),
        ],
    );

    set_java_release(&mut db, 8, false);
    set_javac_flags(&mut db, &["-profile", "compact1"]);
    disable(&mut db, &[K::ForRemovalApiUse, K::DeprecatedApiUse]);

    let found = check(&db, file, ProfileImportCheck);
    assert_eq!(kinds(&found), [K::NotInProfile; 4], "{found:?}");
    assert!(
        found
            .iter()
            .all(|d| d.args[0] == "api.Outer" && d.args[1] == "compact1")
    );

    // Increasing profile to compact2 clears all four import profile errors!
    set_javac_flags(&mut db, &["-profile", "compact2"]);
    assert!(check(&db, file, ProfileImportCheck).is_empty());
}

#[test]
fn deprecated_import_qualifier_revalidates_after_platform_annotation_value_changes() {
    let mut db = standard_deprecated();
    let (library, _) = db.add_java(
        "package p; /** @deprecated old. */ @Deprecated public class Outer { public static class Inner {} }",
    );
    let (file, _) = db.add_java("import p.Outer.Inner; class C {}");
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse, K::ForRemovalApiUse]);
    assert_eq!(
        kinds(&check(&db, file, ProfileImportCheck)),
        [K::DeprecatedApiUse]
    );
    db.set_file_text(
        library,
        "package p; /** @deprecated old. */ @Deprecated(forRemoval=true) public class Outer { public static class Inner {} }",
    );
    assert_eq!(
        kinds(&check(&db, file, ProfileImportCheck)),
        [K::ForRemovalApiUse]
    );
    db.set_file_text(
        library,
        "package p; public class Outer { public static class Inner {} }",
    );
    assert!(check(&db, file, ProfileImportCheck).is_empty());
}

#[test]
fn ineffective_deprecated_annotation_rejects_actual_java_annotation_on_variables() {
    let source = "class C { @Deprecated int field; void m(@Deprecated int param) { @Deprecated int a=1,b=2; } }";
    let (db, file) = deprecated_use(source);
    let found = check(&db, file, IneffectiveDeprecatedAnnotationCheck);
    assert_eq!(kinds(&found), [K::IneffectiveDeprecatedAnnotation; 3]);
    assert_eq!(
        found
            .iter()
            .map(|d| (at(source, d), d.args[0].as_str()))
            .collect::<Vec<_>>(),
        [
            ("param", "parameter"),
            ("a", "local variable"),
            ("b", "local variable")
        ]
    );
}

#[test]
fn ineffective_deprecation_reports_catch_and_enhanced_for_bindings() {
    let source = "class C { void m(int[] values) { try {} catch (@java.lang.Deprecated RuntimeException ex) {} for (@Deprecated int x : values) {} } }";
    let (db, file) = deprecated_use(source);
    let found = check(&db, file, IneffectiveDeprecatedAnnotationCheck);
    assert_eq!(kinds(&found), [K::IneffectiveDeprecatedAnnotation; 2]);
    assert_eq!(
        found
            .iter()
            .map(|d| (at(source, d), d.args[0].as_str()))
            .collect::<Vec<_>>(),
        [("ex", "catch parameter"), ("x", "local variable")]
    );
}

#[test]
fn ineffective_deprecation_covers_basic_for_try_resources_var_and_lambda_parameters_and_respects_disable()
 {
    let source = "class C {\n\
        interface Op { int apply(int x); }\n\
        Op typedLambda = (@Deprecated int x) -> x;\n\
        Op varLambda = (@Deprecated var y) -> y;\n\
        void m() throws Exception {\n\
            @Deprecated var inferredLocal = 1;\n\
            for (@Deprecated int i = 0, j = 1; i < 1; i++) {}\n\
            try (@Deprecated AutoCloseable res = null) {}\n\
        }\n\
    }";
    let (mut db, file) = deprecated_use(source);
    let found = check(&db, file, IneffectiveDeprecatedAnnotationCheck);
    assert_eq!(
        kinds(&found),
        [K::IneffectiveDeprecatedAnnotation; 6],
        "{found:?}"
    );
    assert_eq!(
        found
            .iter()
            .map(|d| (at(source, d), d.args[0].as_str()))
            .collect::<Vec<_>>(),
        [
            ("x", "parameter"),
            ("y", "parameter"),
            ("inferredLocal", "local variable"),
            ("i", "local variable"),
            ("j", "local variable"),
            ("res", "local variable"),
        ]
    );

    disable(&mut db, &[K::IneffectiveDeprecatedAnnotation]);
    assert!(check(&db, file, IneffectiveDeprecatedAnnotationCheck).is_empty());
}

#[test]
fn shadowed_deprecated_annotation_is_not_the_java_platform_annotation() {
    let source = "@interface Deprecated {} class C { void m(@Deprecated int param) {} }";
    let (db, file) = deprecated_use(source);
    assert!(check(&db, file, IneffectiveDeprecatedAnnotationCheck).is_empty());
}

#[test]
fn body_local_class_named_deprecated_shadows_platform_annotation_in_ineffective_check() {
    let source = "class C {\n\
        void m() {\n\
            class Deprecated {}\n\
            @Deprecated int localAfterShadow = 1;\n\
            @java.lang.Deprecated int explicitPlatform = 2;\n\
        }\n\
    }";
    let (db, file) = deprecated_use(source);
    let found = check(&db, file, IneffectiveDeprecatedAnnotationCheck);
    assert_eq!(kinds(&found), [K::IneffectiveDeprecatedAnnotation]);
    assert_eq!(at(source, &found[0]), "explicitPlatform");
}

#[test]
fn ineffective_package_deprecation_applies_only_to_package_info() {
    let mut db = standard_deprecated();
    let source = "@Deprecated package p;";
    let (info, _) = db.add_file_at("p/package-info.java", source, Language::Java);
    let (other, _) = db.add_file_at("p/Other.java", source, Language::Java);
    db.seal_workspace();
    enable(&mut db, &[K::IneffectiveDeprecatedAnnotation]);
    let found = check(&db, info, IneffectiveDeprecatedAnnotationCheck);
    assert_eq!(kinds(&found), [K::IneffectiveDeprecatedAnnotation]);
    assert_eq!(found[0].args[0], "package declaration");
    assert!(check(&db, other, IneffectiveDeprecatedAnnotationCheck).is_empty());
}

#[test]
fn qualified_package_info_deprecation_reports_at_last_member_selection_and_revalidates() {
    let mut db = standard_deprecated();
    let source = "@Deprecated package com.example.feature;";
    let (info, _) = db.add_file_at(
        "com/example/feature/package-info.java",
        source,
        Language::Java,
    );
    db.seal_workspace();
    enable(&mut db, &[K::IneffectiveDeprecatedAnnotation]);

    let found = check(&db, info, IneffectiveDeprecatedAnnotationCheck);
    assert_eq!(kinds(&found), [K::IneffectiveDeprecatedAnnotation]);
    assert_eq!(at(source, &found[0]), ".feature");
    assert_eq!(found[0].args[0], "package declaration");

    db.set_file_text(info, "package com.example.feature;");
    assert!(check(&db, info, IneffectiveDeprecatedAnnotationCheck).is_empty());
}
