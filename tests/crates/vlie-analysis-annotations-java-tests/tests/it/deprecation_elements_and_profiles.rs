// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_annotations_java::deprecation::{
    DeprecatedAnnotationElementCheck, DeprecatedTypeUseCheck, ProfileImportCheck,
};
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_test_mocks::{ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive};

use super::deprecation::{deprecated_use, standard_deprecated};
use super::{
    at, check, disable, enable, kinds, profile_class_bytes, set_java_release, set_javac_flags,
};

#[test]
fn deprecated_annotation_element_check_exposes_name_and_codes() {
    assert_eq!(
        DeprecatedAnnotationElementCheck.name(),
        "DeprecatedAnnotationElementCheck"
    );
    assert_eq!(
        DeprecatedAnnotationElementCheck.codes(),
        &[K::ForRemovalApiUse, K::DeprecatedApiUse]
    );
}

#[test]
fn deprecated_annotation_element_check_skips_when_both_deprecation_lints_are_disabled() {
    let source = "@interface A { @Deprecated(forRemoval=true) int value(); } @A(1) class C {}";
    let (mut db, file) = deprecated_use(source);
    disable(&mut db, &[K::ForRemovalApiUse, K::DeprecatedApiUse]);
    assert!(check(&db, file, DeprecatedAnnotationElementCheck).is_empty());
}

#[test]
fn deprecated_annotation_element_is_reported_at_name_or_elided_value() {
    let source = "@interface A { @Deprecated int value(); @Deprecated(forRemoval=true) int old() default 0; }\n\
                  @A(1) class C {} @A(value=2, old=3) class D {}";
    let (db, file) = deprecated_use(source);
    let found = check(&db, file, DeprecatedAnnotationElementCheck);
    assert_eq!(
        kinds(&found),
        [
            K::DeprecatedApiUse,
            K::DeprecatedApiUse,
            K::ForRemovalApiUse
        ]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["1", "value", "old"]
    );
}

#[test]
fn deprecated_fields_and_enum_constants_in_annotation_values_are_reported() {
    let source = "enum E { @Deprecated OLD, NEW } @interface A { E value(); }\n\
                  class C { @A(E.OLD) void old() {} @A(E.NEW) void fresh() {} }";
    let (db, file) = deprecated_use(source);
    let found = check(&db, file, DeprecatedAnnotationElementCheck);
    assert_eq!(kinds(&found), [K::DeprecatedApiUse]);
    assert_eq!(found[0].args[0], "OLD");
}

#[test]
fn deprecated_static_fields_javadoc_elements_omitted_defaults_and_record_components_report_precisely()
 {
    let source = "package p;\n\
        import static p.Constants.OLD_CONST;\n\
        class Constants {\n\
            @Deprecated static final int OLD_CONST = 1;\n\
            @Deprecated(forRemoval=true) static final int GONE_CONST = 2;\n\
        }\n\
        class Plain {}\n\
        @interface A {\n\
            @Deprecated int FIELD_ON_ANN = 10;\n\
            /** @deprecated use replacement */ int value() default 0;\n\
        }\n\
        @A class OmittedDefaultIsSilent {}\n\
        @A(((Constants.GONE_CONST + OLD_CONST))) class ElidedParenAndConstants {}\n\
        @A(FIELD_ON_ANN = 1) class NamingFieldNotMethodIsSilent {}\n\
        @Plain(value = 1) class NonAnnotationTypeIsSilent {}\n\
        record Rec(@A(Constants.GONE_CONST) int x) {}";
    let (db, file) = deprecated_use(source);
    let found = check(&db, file, DeprecatedAnnotationElementCheck);
    assert_eq!(
        kinds(&found),
        [
            K::ForRemovalApiUse,
            K::DeprecatedApiUse,
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
            K::DeprecatedApiUse,
        ],
        "{found:?}"
    );
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        [
            "GONE_CONST",
            "OLD_CONST",
            "value()",
            "GONE_CONST",
            "value()"
        ]
    );
    assert_eq!(at(source, &found[0]), ".GONE_CONST");
    assert_eq!(at(source, &found[1]), "OLD_CONST");
}

#[test]
fn annotation_element_and_enum_value_deprecation_exempts_the_same_outermost_class() {
    let source = "class C { @interface A { @Deprecated(forRemoval=true) int value(); } enum E { @Deprecated(forRemoval=true) OLD } @interface UseEnum { E value(); } @A(1) int member; @UseEnum(E.OLD) int field; } @C.A(2) class D {} @C.UseEnum(C.E.OLD) class F {}";
    let (db, file) = deprecated_use(source);
    let found = check(&db, file, DeprecatedAnnotationElementCheck);
    assert_eq!(kinds(&found), [K::ForRemovalApiUse; 2]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["value()", "OLD"]
    );
}

#[test]
fn binary_annotation_elements_and_enum_values_read_member_deprecation() {
    let mut db = standard_deprecated();
    let source = "import api.Mark; import api.E; @Mark(value=E.OLD, count=1) class C {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse, K::ForRemovalApiUse]);
    let annotation = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Mark",
        access_flags: 0x2601,
        interfaces: &["java/lang/annotation/Annotation"],
        methods: &[
            ClassMemberSpec {
                name: "value",
                descriptor: "()Lapi/E;",
                access_flags: 0x0401,
                deprecated: Some(true),
                ..Default::default()
            },
            ClassMemberSpec {
                name: "count",
                descriptor: "()I",
                access_flags: 0x0401,
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    let enum_class = class_file_bytes(&ClassFileSpec {
        internal_name: "api/E",
        access_flags: 0x4021,
        fields: &[ClassMemberSpec {
            name: "OLD",
            descriptor: "Lapi/E;",
            access_flags: 0x4019,
            deprecated: Some(false),
            ..Default::default()
        }],
        ..Default::default()
    });
    install_class_archive(
        &mut db,
        "annotations",
        &[
            ("api/Mark.class", &annotation),
            ("api/E.class", &enum_class),
        ],
    );
    let mut found = check(&db, file, DeprecatedAnnotationElementCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(kinds(&found), [K::ForRemovalApiUse, K::DeprecatedApiUse]);
    assert_eq!(found[0].args[0], "value()");
    assert_eq!(found[1].args[0], "OLD");
}

#[test]
fn deprecation_lint_options_gate_each_usage_kind_independently() {
    let source = "@Deprecated class Old {} @Deprecated(forRemoval=true) class Gone {} class C { Old a; Gone b; }";
    let (mut db, file) = deprecated_use(source);
    // Ordinary deprecation is off by default; removal is mandatory by default.
    enable(&mut db, &[]);
    assert_eq!(
        kinds(&check(&db, file, DeprecatedTypeUseCheck)),
        [K::ForRemovalApiUse]
    );
    enable(&mut db, &[K::DeprecatedApiUse]);
    assert_eq!(
        kinds(&check(&db, file, DeprecatedTypeUseCheck)),
        [K::DeprecatedApiUse, K::ForRemovalApiUse]
    );
}

#[test]
fn javac_xlint_flags_toggle_deprecation_and_removal_warnings_without_diagnostics_config_overrides()
{
    let mut db = standard_deprecated();
    let source = "@Deprecated class Old {}\n\
        @Deprecated(forRemoval=true) class Gone {}\n\
        class C { Old a; Gone b; }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    set_javac_flags(&mut db, &["-Xlint:none"]);
    assert!(check(&db, file, DeprecatedTypeUseCheck).is_empty());

    set_javac_flags(&mut db, &["-Xlint:none", "-Xlint:removal"]);
    assert_eq!(
        kinds(&check(&db, file, DeprecatedTypeUseCheck)),
        [K::ForRemovalApiUse]
    );

    set_javac_flags(&mut db, &["-Xlint:deprecation", "-Xlint:-removal"]);
    assert_eq!(
        kinds(&check(&db, file, DeprecatedTypeUseCheck)),
        [K::DeprecatedApiUse]
    );
}

#[test]
fn binary_type_uses_report_invalid_class_constants_and_preview_markers() {
    let mut db = standard_deprecated();
    let source = "class C { api.Bad bad; api.Preview feature; api.Good good; }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::ClassFileUnreadable, K::PreviewApiDisabled]);
    let bad = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Bad",
        fields: &[ClassMemberSpec {
            name: "X",
            descriptor: "Z",
            access_flags: 0x0019,
            constant_int: Some(2),
            ..Default::default()
        }],
        ..Default::default()
    });
    let preview = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Preview",
        annotations: &["Ljdk/internal/javac/PreviewFeature;"],
        ..Default::default()
    });
    let good = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Good",
        ..Default::default()
    });
    install_class_archive(
        &mut db,
        "types",
        &[
            ("api/Bad.class", &bad),
            ("api/Preview.class", &preview),
            ("api/Good.class", &good),
        ],
    );
    let found = check(&db, file, DeprecatedTypeUseCheck);
    assert_eq!(
        kinds(&found),
        [K::ClassFileUnreadable, K::PreviewApiDisabled]
    );
    assert_eq!(found[0].args[0], "api.Bad");
    assert_eq!(found[1].args[0], "api.Preview");
}

#[test]
fn reflective_preview_annotation_payload_and_configuration_are_independent() {
    let mut db = standard_deprecated();
    let source = "import api.Reflective; import api.Preview; class C { Reflective reflected; Preview guarded; }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let reflective = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Reflective",
        boolean_annotations: &[("Ljdk/internal/javac/PreviewFeature;", "reflective", true)],
        ..Default::default()
    });
    let preview = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Preview",
        boolean_annotations: &[("Ljdk/internal/javac/PreviewFeature;", "reflective", false)],
        ..Default::default()
    });
    install_class_archive(
        &mut db,
        "preview",
        &[
            ("api/Reflective.class", &reflective),
            ("api/Preview.class", &preview),
        ],
    );
    for (preview_enabled, expected) in [
        (
            false,
            &[K::PreviewApiReflectiveUse, K::PreviewApiDisabled][..],
        ),
        (true, &[K::PreviewApiReflectiveUse][..]),
    ] {
        set_java_release(&mut db, 27, preview_enabled);
        enable(&mut db, &[K::PreviewApiReflectiveUse]);
        let found = check(&db, file, DeprecatedTypeUseCheck);
        assert_eq!(kinds(&found), expected);
        assert_eq!(at(source, &found[0]), "Reflective");
        if !preview_enabled {
            assert_eq!(at(source, &found[1]), "Preview");
        }
        assert!(check(&db, file, ProfileImportCheck).is_empty());
    }
}

#[test]
fn compact_profile_violations_report_on_type_uses_and_annotation_class_literals_at_java_eight_only()
{
    let mut db = standard_deprecated();
    db.add_java("package java.lang; public class Class<T> {}");
    let source = "@interface Use { Class<?> value(); }\n\
        @Use(api.Tier3.class)\n\
        class C {\n\
            api.Tier1 p1;\n\
            api.Tier2 p2;\n\
            api.Tier3 p3;\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    let tier1 = profile_class_bytes("api/Tier1", 1);
    let tier2 = profile_class_bytes("api/Tier2", 2);
    let tier3 = profile_class_bytes("api/Tier3", 3);
    install_class_archive(
        &mut db,
        "profiles",
        &[
            ("api/Tier1.class", &tier1),
            ("api/Tier2.class", &tier2),
            ("api/Tier3.class", &tier3),
        ],
    );

    // Java 8 + compact1: Tier2 and Tier3 (both type uses + class literal) exceed compact1!
    set_java_release(&mut db, 8, false);
    set_javac_flags(&mut db, &["-profile", "compact1"]);
    let found = check(&db, file, DeprecatedTypeUseCheck);
    assert_eq!(kinds(&found), [K::NotInProfile; 3], "{found:?}");
    assert_eq!(
        found
            .iter()
            .map(|d| (d.args[0].as_str(), d.args[1].as_str()))
            .collect::<Vec<_>>(),
        [
            ("api.Tier3", "compact1"),
            ("api.Tier2", "compact1"),
            ("api.Tier3", "compact1"),
        ]
    );

    // Java 8 + compact2: only Tier3 exceeds compact2!
    set_javac_flags(&mut db, &["-profile", "compact2"]);
    let found = check(&db, file, DeprecatedTypeUseCheck);
    assert_eq!(kinds(&found), [K::NotInProfile; 2]);
    assert!(
        found
            .iter()
            .all(|d| d.args[0] == "api.Tier3" && d.args[1] == "compact2")
    );

    // Java 8 + compact3: Tier1..=Tier3 all fit compact3!
    set_javac_flags(&mut db, &["-profile", "compact3"]);
    assert!(check(&db, file, DeprecatedTypeUseCheck).is_empty());

    // Java 9+ ignores `-profile` completely!
    set_javac_flags(&mut db, &["-profile", "compact1"]);
    set_java_release(&mut db, 9, false);
    assert!(check(&db, file, DeprecatedTypeUseCheck).is_empty());
}

#[test]
fn annotation_element_deprecation_revalidates_across_source_and_doc_comment_edits() {
    let mut db = standard_deprecated();
    let (ann_file, _) =
        db.add_java("package p; public @interface Config { int timeout() default 1; }");
    let source = "import p.Config; @Config(timeout = 5) class Service {}";
    let (use_file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse, K::ForRemovalApiUse]);

    assert!(check(&db, use_file, DeprecatedAnnotationElementCheck).is_empty());

    db.set_file_text(
        ann_file,
        "package p; public @interface Config { /** @deprecated old */ int timeout() default 1; }",
    );
    assert_eq!(
        kinds(&check(&db, use_file, DeprecatedAnnotationElementCheck)),
        [K::DeprecatedApiUse]
    );

    db.set_file_text(
        ann_file,
        "package p; public @interface Config { @Deprecated(forRemoval=true) int timeout() default 1; }",
    );
    assert_eq!(
        kinds(&check(&db, use_file, DeprecatedAnnotationElementCheck)),
        [K::ForRemovalApiUse]
    );
}
