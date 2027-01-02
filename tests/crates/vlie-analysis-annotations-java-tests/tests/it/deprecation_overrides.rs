// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_annotations_java::deprecation::DeprecatedOverrideCheck;
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_test_mocks::{ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive};

use super::deprecation::{deprecated_use, standard_deprecated};
use super::{at, check, disable, enable, kinds};

#[test]
fn deprecated_override_check_exposes_name_and_codes() {
    assert_eq!(DeprecatedOverrideCheck.name(), "DeprecatedOverrideCheck");
    assert_eq!(
        DeprecatedOverrideCheck.codes(),
        &[K::ForRemovalApiUse, K::DeprecatedApiUse]
    );
}

#[test]
fn deprecated_override_check_skips_when_both_deprecation_lints_are_disabled() {
    let source = "interface Base { @Deprecated(forRemoval=true) void gone(); }\n\
        class Sub implements Base { public void gone() {} }\n\
        class Anon { Base b = new Base() { public void gone() {} }; }";
    let (mut db, file) = deprecated_use(source);
    disable(&mut db, &[K::ForRemovalApiUse, K::DeprecatedApiUse]);
    assert!(check(&db, file, DeprecatedOverrideCheck).is_empty());
}

#[test]
fn deprecated_override_matches_signature_and_skips_overloads() {
    let source = "interface Base { @Deprecated void old(int n); void fresh(); }\n\
                  abstract class C implements Base { public void old(int n) {} public void old(long n) {} public void fresh() {} }";
    let (db, file) = deprecated_use(source);
    let found = check(&db, file, DeprecatedOverrideCheck);
    assert_eq!(kinds(&found), [K::DeprecatedApiUse]);
    assert_eq!(at(source, &found[0]), "old");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("old(int n) {}").unwrap()
    );
}

#[test]
fn deprecated_override_warns_for_removal_even_if_overriding_method_is_deprecated() {
    let source = "interface Base { @Deprecated void old(); @Deprecated(forRemoval=true) void gone(); } class C implements Base { @Deprecated public void old() {} @Deprecated public void gone() {} }";
    let (db, file) = deprecated_use(source);
    let found = check(&db, file, DeprecatedOverrideCheck);
    assert_eq!(kinds(&found), [K::ForRemovalApiUse]);
    assert_eq!(at(source, &found[0]), "gone");
}

#[test]
fn deprecated_override_ignores_methods_of_the_same_outermost_class() {
    let source = "class Outer { interface Base { @Deprecated(forRemoval=true) void gone(); } static class C implements Base { public void gone() {} } }";
    let (db, file) = deprecated_use(source);
    assert!(check(&db, file, DeprecatedOverrideCheck).is_empty());
}

#[test]
fn static_methods_do_not_override_deprecated_methods() {
    let source = "class Base { @Deprecated static void old() {} } class C extends Base { static void old() {} }";
    let (db, file) = deprecated_use(source);
    assert!(check(&db, file, DeprecatedOverrideCheck).is_empty());
}

#[test]
fn enum_zero_arg_finalize_is_skipped_by_deprecated_override_check_while_overloaded_finalize_is_checked()
 {
    let mut db = standard_deprecated();
    db.add_java(
        "package java.lang; public class Enum<E extends Enum<E>> {\n\
            @Deprecated(forRemoval=true) protected final void finalize() {}\n\
        }",
    );
    let source = "interface Hook {\n\
            @Deprecated(forRemoval=true) void finalize(int code);\n\
            @Deprecated void legacy();\n\
            @Deprecated default void constantHook() {}\n\
        }\n\
        enum Lifecycle implements Hook {\n\
            ACTIVE {\n\
                public void constantHook() {}\n\
            };\n\
            protected void finalize() {}\n\
            public void finalize(int code) {}\n\
            public void legacy() {}\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse, K::ForRemovalApiUse]);

    let mut found = check(&db, file, DeprecatedOverrideCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(
        kinds(&found),
        [
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
            K::DeprecatedApiUse,
        ],
        "{found:?}"
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["constantHook", "finalize", "legacy"]
    );
    assert_eq!(
        usize::from(found[1].range.start()),
        source.find("finalize(int code) {}").unwrap()
    );
}

#[test]
fn record_and_subinterface_overrides_of_deprecated_methods_report_at_method_names() {
    let source = "interface Api {\n\
            @Deprecated int x();\n\
            @Deprecated(forRemoval=true) void stop();\n\
        }\n\
        interface SubApi extends Api {\n\
            void stop();\n\
        }\n\
        record Point(int x) implements Api {\n\
            public int x() { return this.x; }\n\
            public void stop() {}\n\
        }";
    let (db, file) = deprecated_use(source);
    let found = check(&db, file, DeprecatedOverrideCheck);
    assert_eq!(
        kinds(&found),
        [
            K::ForRemovalApiUse,
            K::DeprecatedApiUse,
            K::ForRemovalApiUse
        ]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["stop", "x", "stop"]
    );
}

#[test]
fn deprecated_interface_method_implemented_by_superclass_reports_at_derived_class() {
    let source = "interface Base { @Deprecated void old(); @Deprecated(forRemoval=true) void gone(); } class Super { public void old() {} public void gone() {} } class C extends Super implements Base {}";
    let (db, file) = deprecated_use(source);
    let found = check(&db, file, DeprecatedOverrideCheck);
    assert_eq!(found.len(), 2);
    assert!(kinds(&found).contains(&K::DeprecatedApiUse));
    assert!(kinds(&found).contains(&K::ForRemovalApiUse));
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["class", "class"]
    );
    assert!(
        found
            .iter()
            .all(|d| usize::from(d.range.start()) == source.find("class C").unwrap())
    );
}

#[test]
fn inherited_deprecated_interface_implementations_respect_same_outermost_class_deprecated_super_and_anonymous_bodies()
 {
    let mut db = vlie_test_mocks::TestDb::new();
    db.add_java("package java.lang; public class Object { public int hashCode() { return 0; } }");
    db.add_java(
        "package java.lang; public @interface Deprecated { boolean forRemoval() default false; }",
    );
    let source = "interface BadHash { @Deprecated int hashCode(); }\n\
        interface GoneContract {\n\
            @Deprecated void ordinary();\n\
            @Deprecated(forRemoval=true) void critical();\n\
        }\n\
        class DeprecatedSuper {\n\
            @Deprecated public void ordinary() {}\n\
            @Deprecated public void critical() {}\n\
        }\n\
        // DeprecatedSuper.ordinary() is itself @Deprecated so J30002 is suppressed, but J30001 on critical() still fires!\n\
        class Derived extends DeprecatedSuper implements GoneContract {}\n\
        // Same-outermost-class pair between Super and InnerApi is exempt even for forRemoval!\n\
        class SameOuter {\n\
            interface InnerApi { @Deprecated(forRemoval=true) void action(); }\n\
            static class InnerSuper { public void action() {} }\n\
            static class InnerDerived extends InnerSuper implements InnerApi {}\n\
        }\n\
        // Anonymous class implementing BadHash inherits Object.hashCode(), reporting at `{`!\n\
        class AnonHost {\n\
            BadHash instance = new BadHash() {};\n\
            void localCheck() {\n\
                class LocalDerived extends DeprecatedSuper implements GoneContract {}\n\
            }\n\
        }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse, K::ForRemovalApiUse]);

    let mut found = check(&db, file, DeprecatedOverrideCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(
        kinds(&found),
        [
            K::ForRemovalApiUse,
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
        ],
        "{found:?}"
    );
    assert_eq!(
        found
            .iter()
            .map(|d| (d.args[0].as_str(), at(source, d)))
            .collect::<Vec<_>>(),
        [
            ("critical()", "class"),
            ("hashCode()", "{"),
            ("critical()", "class"),
        ]
    );
}

#[test]
fn local_and_anonymous_method_overrides_report_removal_at_method_names() {
    let source = "interface Base { @Deprecated(forRemoval=true) void gone(); } class C { void m() { class Local implements Base { public void gone() {} } Base b = new Base() { public void gone() {} }; } }";
    let (db, file) = deprecated_use(source);
    let found = check(&db, file, DeprecatedOverrideCheck);
    assert_eq!(kinds(&found), [K::ForRemovalApiUse; 2]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["gone", "gone"]
    );
}

#[test]
fn binary_overrides_report_removal_and_ordinary_deprecation_at_method_names() {
    let mut db = standard_deprecated();
    let source = "import api.Base; class C implements Base { public void old() {} public void gone(int p) {} public void gone(long p) {} }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse, K::ForRemovalApiUse]);
    let base = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Base",
        access_flags: 0x0601,
        methods: &[
            ClassMemberSpec {
                name: "old",
                descriptor: "()V",
                access_flags: 0x0401,
                deprecated: Some(false),
                ..Default::default()
            },
            ClassMemberSpec {
                name: "gone",
                descriptor: "(I)V",
                access_flags: 0x0401,
                deprecated: Some(true),
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    install_class_archive(&mut db, "base", &[("api/Base.class", &base)]);
    let mut found = check(&db, file, DeprecatedOverrideCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(
        found
            .iter()
            .map(|d| (d.kind, at(source, d)))
            .collect::<Vec<_>>(),
        [(K::DeprecatedApiUse, "old"), (K::ForRemovalApiUse, "gone")]
    );
}

#[test]
fn body_class_deprecation_revalidates_when_a_binary_method_annotation_changes() {
    let mut db = standard_deprecated();
    let source = "class C { void m() { class Local extends api.Base { public void f(int n) {} public void f(long n) {} } Object o = new api.Base() { public void f(int n) {} public void f(long n) {} }; } }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse, K::ForRemovalApiUse]);
    for (deprecated, expected) in [
        (Some(false), vec![K::DeprecatedApiUse; 2]),
        (None, vec![]),
        (Some(true), vec![K::ForRemovalApiUse; 2]),
    ] {
        let base = class_file_bytes(&ClassFileSpec {
            internal_name: "api/Base",
            methods: &[ClassMemberSpec {
                name: "f",
                descriptor: "(I)V",
                access_flags: 0x0001,
                deprecated,
                ..Default::default()
            }],
            ..Default::default()
        });
        install_class_archive(&mut db, "body-base", &[("api/Base.class", &base)]);
        let found = check(&db, file, DeprecatedOverrideCheck);
        assert_eq!(kinds(&found), expected);
        assert!(found.iter().all(|d| at(source, d) == "f"));
    }
}

#[test]
fn source_superclass_override_deprecation_revalidates_across_javadoc_and_annotation_edits() {
    let mut db = standard_deprecated();
    let (base, _) = db.add_java("package p; public class Base { public void step() {} }");
    let source = "import p.Base; class Sub extends Base { public void step() {} }";
    let (sub, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse, K::ForRemovalApiUse]);

    assert!(check(&db, sub, DeprecatedOverrideCheck).is_empty());

    db.set_file_text(
        base,
        "package p; public class Base { /** @deprecated legacy */ public void step() {} }",
    );
    assert_eq!(
        kinds(&check(&db, sub, DeprecatedOverrideCheck)),
        [K::DeprecatedApiUse]
    );

    db.set_file_text(
        base,
        "package p; public class Base { @Deprecated(forRemoval=true) public void step() {} }",
    );
    assert_eq!(
        kinds(&check(&db, sub, DeprecatedOverrideCheck)),
        [K::ForRemovalApiUse]
    );
}
