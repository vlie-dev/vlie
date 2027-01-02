// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_annotations_java::deprecation::{
    DeprecatedAnnotationElementCheck, DeprecatedOverrideCheck, DeprecatedTypeUseCheck,
    IneffectiveDeprecatedAnnotationCheck, ProfileImportCheck,
};
use vlie_diagnostics::DiagnosticKind as K;
use vlie_salsa::Language;
use vlie_test_mocks::{
    ClassFileSpec, ClassMemberSpec, InnerClassSpec, class_file_bytes, install_class_archive,
};

use super::deprecation::{deprecated_use, standard_deprecated};
use super::{at, check, enable, kinds, set_java_release};

#[test]
fn local_and_anonymous_deprecated_methods_suppress_ordinary_override_warnings_but_not_removal() {
    let source = "interface LegacyApi {\n\
            @Deprecated void ordinary();\n\
            @Deprecated(forRemoval=true) void critical();\n\
        }\n\
        class Host {\n\
            void run() {\n\
                class AnnotatedLocal implements LegacyApi {\n\
                    @Deprecated public void ordinary() {}\n\
                    @Deprecated public void critical() {}\n\
                }\n\
                class DocCommentLocal implements LegacyApi {\n\
                    /** @deprecated legacy */ public void ordinary() {}\n\
                    /** @deprecated legacy */ public void critical() {}\n\
                }\n\
                LegacyApi annotatedAnon = new LegacyApi() {\n\
                    @Deprecated public void ordinary() {}\n\
                    @Deprecated public void critical() {}\n\
                };\n\
                LegacyApi docCommentAnon = new LegacyApi() {\n\
                    /** @deprecated legacy */ public void ordinary() {}\n\
                    public void critical() {}\n\
                };\n\
                class ShadowedLocal implements LegacyApi {\n\
                    @interface Deprecated {}\n\
                    @Deprecated public void ordinary() {}\n\
                    public void critical() {}\n\
                }\n\
            }\n\
        }";
    let (db, file) = deprecated_use(source);
    let mut found = check(&db, file, DeprecatedOverrideCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(
        kinds(&found),
        [
            K::ForRemovalApiUse,
            K::ForRemovalApiUse,
            K::ForRemovalApiUse,
            K::ForRemovalApiUse,
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
        ],
        "{found:?}"
    );
    let names: Vec<(&str, K)> = found.iter().map(|d| (at(source, d), d.kind)).collect();
    assert!(
        names
            .iter()
            .filter(|(_, k)| *k == K::DeprecatedApiUse)
            .all(|(n, _)| *n == "ordinary"),
        "{names:?}"
    );
    assert!(
        names
            .iter()
            .filter(|(_, k)| *k == K::ForRemovalApiUse)
            .all(|(n, _)| *n == "critical"),
        "{names:?}"
    );
}

#[test]
fn unread_permits_clause_before_java_seventeen_skips_deprecated_type_uses_until_java_seventeen() {
    let source = "@Deprecated final class OldSub extends Base {}\n\
        @Deprecated(forRemoval=true) final class GoneSub extends Base {}\n\
        sealed class Base permits OldSub, GoneSub {}";
    let (mut db, file) = deprecated_use(source);

    set_java_release(&mut db, 11, false);
    assert!(check(&db, file, DeprecatedTypeUseCheck).is_empty());

    set_java_release(&mut db, 15, false);
    assert!(check(&db, file, DeprecatedTypeUseCheck).is_empty());

    set_java_release(&mut db, 17, false);
    let found = check(&db, file, DeprecatedTypeUseCheck);
    assert_eq!(kinds(&found), [K::DeprecatedApiUse, K::ForRemovalApiUse]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["OldSub", "GoneSub"]
    );
}

#[test]
fn cross_package_same_simple_class_name_is_not_exempt_as_same_outermost_class() {
    let mut db = standard_deprecated();
    db.add_file_at(
        "p/Container.java",
        "package p;\n\
         public class Container {\n\
             @Deprecated public static class InnerType {}\n\
             @Deprecated(forRemoval=true) public @interface Ann {\n\
                 @Deprecated int elem() default 0;\n\
             }\n\
             public enum Mode { @Deprecated(forRemoval=true) GONE }\n\
             public @interface ModeAnn { Mode value(); }\n\
             public interface Api { @Deprecated void inheritedHook(); }\n\
             @Deprecated public void overridden() {}\n\
         }",
        Language::Java,
    );
    db.add_file_at(
        "p/SuperImpl.java",
        "package p; public class SuperImpl extends Container { public void inheritedHook() {} }",
        Language::Java,
    );
    let use_source = "package q;\n\
        public class Container extends p.SuperImpl implements p.Container.Api {\n\
            p.Container.InnerType field;\n\
            @p.Container.Ann(elem = 1)\n\
            @p.Container.ModeAnn(p.Container.Mode.GONE)\n\
            public void overridden() {}\n\
        }";
    let (use_file, _) = db.add_file_at("q/Container.java", use_source, Language::Java);
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse, K::ForRemovalApiUse]);

    let type_found = check(&db, use_file, DeprecatedTypeUseCheck);
    assert_eq!(
        kinds(&type_found),
        [K::DeprecatedApiUse, K::ForRemovalApiUse],
        "{type_found:?}"
    );
    assert_eq!(type_found[0].args[0], "p.Container.InnerType");
    assert_eq!(type_found[1].args[0], "p.Container.Ann");

    let elem_found = check(&db, use_file, DeprecatedAnnotationElementCheck);
    assert_eq!(
        kinds(&elem_found),
        [K::DeprecatedApiUse, K::ForRemovalApiUse],
        "{elem_found:?}"
    );
    assert_eq!(elem_found[0].args[0], "elem()");
    assert_eq!(elem_found[1].args[0], "GONE");

    let override_found = check(&db, use_file, DeprecatedOverrideCheck);
    assert_eq!(
        kinds(&override_found),
        [K::DeprecatedApiUse, K::DeprecatedApiUse],
        "{override_found:?}"
    );
    assert_eq!(
        override_found
            .iter()
            .map(|d| d.args[0].as_str())
            .collect::<Vec<_>>(),
        ["inheritedHook()", "overridden()"]
    );
}

#[test]
fn same_outermost_class_exemption_holds_at_deep_nesting_across_local_and_anonymous_classes() {
    let source = "class Root {\n\
            static class Definitions {\n\
                @Deprecated(forRemoval=true) static class GoneType {}\n\
                interface GoneApi { @Deprecated(forRemoval=true) void step(); }\n\
                static class SuperStep { public void step() {} }\n\
                enum Kind { @Deprecated(forRemoval=true) OLD_KIND }\n\
                @interface Tag {\n\
                    @Deprecated(forRemoval=true) Kind value() default Kind.OLD_KIND;\n\
                }\n\
            }\n\
            static class Consumers {\n\
                static class Deep {\n\
                    @Definitions.Tag(Definitions.Kind.OLD_KIND)\n\
                    Definitions.GoneType field;\n\
                    void body() {\n\
                        class LocalConsumer extends Definitions.SuperStep implements Definitions.GoneApi {\n\
                            @Definitions.Tag(Definitions.Kind.OLD_KIND)\n\
                            Definitions.GoneType localField;\n\
                        }\n\
                        Definitions.GoneApi anon = new Definitions.GoneApi() {\n\
                            public void step() {}\n\
                        };\n\
                    }\n\
                }\n\
            }\n\
        }";
    let (db, file) = deprecated_use(source);
    assert!(check(&db, file, DeprecatedTypeUseCheck).is_empty());
    assert!(check(&db, file, DeprecatedAnnotationElementCheck).is_empty());
    assert!(check(&db, file, DeprecatedOverrideCheck).is_empty());
}

#[test]
fn multi_level_deprecated_type_chain_reports_each_deprecated_segment_in_types_and_class_literals() {
    let mut db = standard_deprecated();
    db.add_java("package java.lang; public class Class<T> {}");
    db.add_java(
        "package demo;\n\
         @Deprecated public class L1 {\n\
             public static class L2 {\n\
                 @Deprecated(forRemoval=true) public static class L3 {\n\
                     @Deprecated public static class L4 {}\n\
                 }\n\
             }\n\
         }",
    );
    let source = "package app;\n\
        @interface TypeRef { Class<?> value(); }\n\
        @TypeRef(demo.L1.L2.L3.L4.class)\n\
        class Consumer {\n\
            demo.L1.L2.L3.L4 field;\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse, K::ForRemovalApiUse]);

    let found = check(&db, file, DeprecatedTypeUseCheck);
    assert_eq!(
        kinds(&found),
        [
            K::DeprecatedApiUse,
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
            "demo.L1",
            "demo.L1.L2.L3",
            "demo.L1.L2.L3.L4",
            "demo.L1",
            "demo.L1.L2.L3",
            "demo.L1.L2.L3.L4",
        ]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        [".L1", ".L3", ".L4", ".L1", ".L3", ".L4"]
    );
}

#[test]
fn nested_annotations_array_values_and_binary_constants_respect_individual_deprecation_lint_gates()
{
    let mut db = standard_deprecated();
    db.add_java(
        "package p;\n\
         public @interface Item {\n\
             @Deprecated int value() default 0;\n\
             @Deprecated(forRemoval=true) int legacy() default 0;\n\
         }",
    );
    db.add_java(
        "package p;\n\
         public @interface Group { Item[] items(); }",
    );
    let source = "import p.*;\n\
        @Group(items = {\n\
            @Item(api.Consts.BIN_OLD + api.Consts.BIN_GONE),\n\
            @Item(legacy = api.Consts.BIN_OLD)\n\
        })\n\
        class C {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();

    let consts = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Consts",
        fields: &[
            ClassMemberSpec {
                name: "BIN_OLD",
                descriptor: "I",
                access_flags: 0x0019,
                constant_int: Some(1),
                deprecated: Some(false),
                ..Default::default()
            },
            ClassMemberSpec {
                name: "BIN_GONE",
                descriptor: "I",
                access_flags: 0x0019,
                constant_int: Some(2),
                deprecated: Some(true),
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    install_class_archive(&mut db, "consts-jar", &[("api/Consts.class", &consts)]);

    // Only removal enabled (`enable(&mut db, &[])` leaves mandatory `ForRemovalApiUse` on and ordinary off).
    enable(&mut db, &[]);
    let removal_only = check(&db, file, DeprecatedAnnotationElementCheck);
    assert_eq!(kinds(&removal_only), [K::ForRemovalApiUse; 2]);
    assert_eq!(
        removal_only
            .iter()
            .map(|d| d.args[0].as_str())
            .collect::<Vec<_>>(),
        ["BIN_GONE", "legacy()"]
    );

    // Both ordinary and removal enabled: BIN_OLD, BIN_GONE, value(), BIN_OLD, legacy() all report!
    enable(&mut db, &[K::DeprecatedApiUse, K::ForRemovalApiUse]);
    let all_found = check(&db, file, DeprecatedAnnotationElementCheck);
    assert_eq!(
        kinds(&all_found),
        [
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
            K::DeprecatedApiUse,
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
        ]
    );
    assert_eq!(
        all_found
            .iter()
            .map(|d| d.args[0].as_str())
            .collect::<Vec<_>>(),
        ["BIN_OLD", "BIN_GONE", "value()", "BIN_OLD", "legacy()"]
    );
}

#[test]
fn deeply_nested_import_qualifiers_distinguish_named_static_and_star_imports_across_java_releases()
{
    let mut db = standard_deprecated();
    db.add_java(
        "package p;\n\
         /** @deprecated old outer */ public class L1 {\n\
             public static class L2 {\n\
                 /** @deprecated gone inner */ @Deprecated(forRemoval=true) public static class L3 {\n\
                     public static final int K = 1;\n\
                 }\n\
             }\n\
         }",
    );
    let source = "import p.L1.L2.L3;\n\
        import static p.L1.L2.L3.K;\n\
        import p.L1.L2.L3.*;\n\
        class C {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse, K::ForRemovalApiUse]);

    // Java 9+: named import checks qualifier `p.L1.L2` (`L1` only), while static & star check `p.L1.L2.L3` (`L1` + `L3`).
    set_java_release(&mut db, 9, false);
    let j9 = check(&db, file, ProfileImportCheck);
    assert_eq!(
        kinds(&j9),
        [
            K::DeprecatedApiUse,
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
        ],
        "{j9:?}"
    );

    // Java 8: named import ALSO checks whole path `p.L1.L2.L3` (`L1` + `L3`), adding 2 findings on the first import!
    set_java_release(&mut db, 8, false);
    let j8 = check(&db, file, ProfileImportCheck);
    assert_eq!(
        kinds(&j8),
        [
            K::DeprecatedApiUse,
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
        ],
        "{j8:?}"
    );
}

#[test]
fn ineffective_deprecation_handles_varargs_multiple_try_resources_and_root_package_info() {
    let mut db = standard_deprecated();
    db.add_java("package java.lang; public @interface SuppressWarnings { String[] value(); }");
    db.add_java(
        "package java.lang; public interface AutoCloseable { void close() throws Exception; }",
    );
    db.add_java("package java.lang; public class Exception {}");
    db.add_java("package java.lang; public class String {}");
    db.add_java("package p; public @interface CustomMark {}");

    let (root_pkg_info, _) = db.add_file_at(
        "package-info.java",
        "@Deprecated package top;",
        Language::Java,
    );
    let (clean_pkg_info, _) = db.add_file_at(
        "p/package-info.java",
        "@CustomMark package p;",
        Language::Java,
    );
    let body_source = "class C {\n\
        void m(final @SuppressWarnings(\"all\") @Deprecated String... items) throws Exception {\n\
            try (@SuppressWarnings(\"all\") @java.lang.Deprecated AutoCloseable r1 = null;\n\
                 @Deprecated AutoCloseable r2 = null) {}\n\
        }\n\
    }";
    let (body_file, _) = db.add_file_at("C.java", body_source, Language::Java);
    db.seal_workspace();
    enable(&mut db, &[K::IneffectiveDeprecatedAnnotation]);

    let root_found = check(&db, root_pkg_info, IneffectiveDeprecatedAnnotationCheck);
    assert_eq!(kinds(&root_found), [K::IneffectiveDeprecatedAnnotation]);
    assert_eq!(root_found[0].args[0], "package declaration");
    assert_eq!(at("@Deprecated package top;", &root_found[0]), "top");

    assert!(check(&db, clean_pkg_info, IneffectiveDeprecatedAnnotationCheck).is_empty());

    let body_found = check(&db, body_file, IneffectiveDeprecatedAnnotationCheck);
    assert_eq!(kinds(&body_found), [K::IneffectiveDeprecatedAnnotation; 3]);
    assert_eq!(
        body_found
            .iter()
            .map(|d| (at(body_source, d), d.args[0].as_str()))
            .collect::<Vec<_>>(),
        [
            ("items", "parameter"),
            ("r1", "local variable"),
            ("r2", "local variable"),
        ]
    );
}

#[test]
fn inherited_interface_implementation_and_binary_inner_qualifier_revalidate_across_edits() {
    let mut db = standard_deprecated();
    let (api_file, _) = db.add_file_at(
        "p/Api.java",
        "package p; public interface Api { void hook(); }",
        Language::Java,
    );
    let (super_file, _) = db.add_file_at(
        "p/Super.java",
        "package p; public class Super { public void hook() {} }",
        Language::Java,
    );
    let derived_source = "import p.*;\n\
        class Derived extends Super implements Api {\n\
            api.Outer.Inner binaryNested;\n\
        }";
    let (derived_file, _) = db.add_file_at("Derived.java", derived_source, Language::Java);
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse, K::ForRemovalApiUse]);

    let inner_specs = &[InnerClassSpec {
        internal_name: "api/Outer$Inner",
        outer_internal: Some("api/Outer"),
        inner_simple: Some("Inner"),
        access_flags: 0x0009,
    }];
    let make_archive = |outer_dep: Option<bool>, inner_dep: Option<bool>| {
        let outer = class_file_bytes(&ClassFileSpec {
            internal_name: "api/Outer",
            deprecated: outer_dep,
            inner_classes: inner_specs,
            ..Default::default()
        });
        let inner = class_file_bytes(&ClassFileSpec {
            internal_name: "api/Outer$Inner",
            deprecated: inner_dep,
            inner_classes: inner_specs,
            ..Default::default()
        });
        (outer, inner)
    };

    let (o0, i0) = make_archive(Some(false), Some(true));
    install_class_archive(
        &mut db,
        "nested-dep",
        &[("api/Outer.class", &o0), ("api/Outer$Inner.class", &i0)],
    );
    let type_found = check(&db, derived_file, DeprecatedTypeUseCheck);
    assert_eq!(
        kinds(&type_found),
        [K::DeprecatedApiUse, K::ForRemovalApiUse]
    );
    assert_eq!(type_found[0].args[0], "api.Outer");
    assert_eq!(type_found[1].args[0], "api.Outer.Inner");

    let (o1, i1) = make_archive(None, None);
    install_class_archive(
        &mut db,
        "nested-dep",
        &[("api/Outer.class", &o1), ("api/Outer$Inner.class", &i1)],
    );
    assert!(check(&db, derived_file, DeprecatedTypeUseCheck).is_empty());

    // Now step `Api.hook` and `Super.hook` through deprecation transitions!
    assert!(check(&db, derived_file, DeprecatedOverrideCheck).is_empty());

    db.set_file_text(
        api_file,
        "package p; public interface Api { @Deprecated void hook(); }",
    );
    assert_eq!(
        kinds(&check(&db, derived_file, DeprecatedOverrideCheck)),
        [K::DeprecatedApiUse]
    );

    // Deprecating `Super.hook` suppresses ordinary `DeprecatedApiUse` on `Derived`.
    db.set_file_text(
        super_file,
        "package p; public class Super { @Deprecated public void hook() {} }",
    );
    assert!(check(&db, derived_file, DeprecatedOverrideCheck).is_empty());

    // Upgrading `Api.hook` to `forRemoval = true` reports `ForRemovalApiUse` even when `Super.hook` is `@Deprecated`!
    db.set_file_text(
        api_file,
        "package p; public interface Api { @Deprecated(forRemoval=true) void hook(); }",
    );
    assert_eq!(
        kinds(&check(&db, derived_file, DeprecatedOverrideCheck)),
        [K::ForRemovalApiUse]
    );
}

#[test]
fn deprecated_annotation_uses_and_qualifiers_report_across_attributed_positions_and_package_info() {
    let mut db = standard_deprecated();
    db.add_file_at(
        "p/Defs.java",
        "package p;\n\
         @Deprecated public @interface OldAnn { int value() default 0; }\n\
         @Deprecated(forRemoval=true) public @interface GoneAnn {}\n\
         @Deprecated public class OldOuter {\n\
             public @interface CleanInner {}\n\
             @Deprecated(forRemoval=true) public @interface GoneInner {}\n\
         }\n\
         public @interface Wrapper { OldAnn value(); }",
        Language::Java,
    );
    let use_source = "package q;\n\
        import p.*;\n\
        record Box(Object x) {}\n\
        @OldAnn\n\
        @p.GoneAnn\n\
        @OldOuter.CleanInner\n\
        @p.OldOuter.GoneInner\n\
        @Wrapper(@OldAnn(1))\n\
        @api.BinPreviewAnn\n\
        class Use {\n\
            boolean checkUnnamedPattern(Object o) {\n\
                return o instanceof Box(@p.GoneAnn _);\n\
            }\n\
        }";
    let (use_file, _) = db.add_file_at("q/Use.java", use_source, Language::Java);
    let (pkg_info, _) = db.add_file_at(
        "q/package-info.java",
        "@p.OldAnn @p.GoneAnn package q;",
        Language::Java,
    );
    let (non_pkg_info, _) = db.add_file_at(
        "q/Regular.java",
        "@p.OldAnn @p.GoneAnn package q; class Regular {}",
        Language::Java,
    );
    let (dangling_eof, _) = db.add_file_at("q/Dangling.java", "@p.GoneAnn", Language::Java);
    db.seal_workspace();

    let bin_preview = class_file_bytes(&ClassFileSpec {
        internal_name: "api/BinPreviewAnn",
        access_flags: 0x2601,
        interfaces: &["java/lang/annotation/Annotation"],
        annotations: &["Ljdk/internal/javac/PreviewFeature;"],
        ..Default::default()
    });
    install_class_archive(
        &mut db,
        "preview-ann",
        &[("api/BinPreviewAnn.class", &bin_preview)],
    );
    set_java_release(&mut db, 25, false);
    enable(
        &mut db,
        &[
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
            K::PreviewApiDisabled,
        ],
    );

    let found = check(&db, use_file, DeprecatedTypeUseCheck);
    assert_eq!(
        kinds(&found),
        [
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
            K::DeprecatedApiUse,
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
            K::DeprecatedApiUse,
            K::PreviewApiDisabled,
        ],
        "{found:?}"
    );
    assert_eq!(
        found.iter().map(|d| at(use_source, d)).collect::<Vec<_>>(),
        [
            "OldAnn",
            ".GoneAnn",
            "OldOuter",
            ".OldOuter",
            ".GoneInner",
            "OldAnn",
            ".BinPreviewAnn",
        ]
    );

    let pkg_found = check(&db, pkg_info, DeprecatedTypeUseCheck);
    assert_eq!(
        kinds(&pkg_found),
        [K::DeprecatedApiUse, K::ForRemovalApiUse]
    );
    assert!(check(&db, non_pkg_info, DeprecatedTypeUseCheck).is_empty());
    assert!(check(&db, dangling_eof, DeprecatedTypeUseCheck).is_empty());
}
