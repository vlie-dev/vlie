// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_annotations_java::annotations::{
    AnnotationTargetCheck, AnnotationUseCheck, RepeatableAnnotationCheck, RepeatableContainerCheck,
    TypeAnnotationCheck,
};
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_test_mocks::TestDb;

use super::{at, check, findings, fixture, kinds, set_java_release};

#[test]
fn annotation_target_check_exposes_name_and_code() {
    assert_eq!(AnnotationTargetCheck.name(), "AnnotationTargetCheck");
    assert_eq!(AnnotationTargetCheck.codes(), &[K::AnnotationNotApplicable]);
}

#[test]
fn annotation_targets_distinguish_declaration_contexts() {
    let preamble = "import java.lang.annotation.Target; import java.lang.annotation.ElementType;\n";
    for (target, usage, expected) in [
        ("FIELD", "class C { @Mark int f; }", false),
        ("METHOD", "class C { @Mark int f; }", true),
        ("METHOD", "class C { @Mark void f() {} }", false),
        ("FIELD", "class C { @Mark void f() {} }", true),
        ("TYPE", "@Mark class C {}", false),
        ("ANNOTATION_TYPE", "@Mark class C {}", true),
        ("TYPE", "@Mark @interface C {}", false),
        ("ANNOTATION_TYPE", "@Mark @interface C {}", false),
        ("PARAMETER", "class C { void f(@Mark int p) {} }", false),
        ("FIELD", "class C { void f(@Mark int p) {} }", true),
        ("FIELD", "enum C { @Mark X }", false),
        ("METHOD", "enum C { @Mark X }", true),
        ("FIELD", "record C(@Mark int p) {}", false),
        ("METHOD", "record C(@Mark int p) {}", false),
        ("PARAMETER", "record C(@Mark int p) {}", false),
        ("RECORD_COMPONENT", "record C(@Mark int p) {}", false),
        ("TYPE", "record C(@Mark int p) {}", true),
        ("TYPE_USE", "class C { @Mark int f; }", false),
    ] {
        let source =
            format!("{preamble}@Target(ElementType.{target}) @interface Mark {{}} {usage}");
        let found = findings(&source, AnnotationTargetCheck);
        assert_eq!(
            kinds(&found),
            if expected {
                vec![K::AnnotationNotApplicable]
            } else {
                vec![]
            },
            "{target}: {usage}"
        );
        if expected {
            assert_eq!(at(&source, &found[0]), "@Mark");
        }
    }
}

#[test]
fn explicit_empty_target_permits_no_declarations() {
    for target in ["@Target({})", "@Target(value={})"] {
        let source = format!(
            "import java.lang.annotation.Target; {target} @interface Never {{}} @Never class C {{ @Never int f; }} @interface Any {{}} @Any class D {{}}"
        );
        let found = findings(&source, AnnotationTargetCheck);
        assert_eq!(kinds(&found), [K::AnnotationNotApplicable; 2]);
        assert_eq!(
            found.iter().map(|d| at(&source, d)).collect::<Vec<_>>(),
            ["@Never", "@Never"]
        );
    }
}

#[test]
fn annotation_target_classifies_body_variables_and_executable_declarations() {
    for (target, declaration, expected) in [
        ("CONSTRUCTOR", "@A C() {}", false),
        ("METHOD", "@A C() {}", true),
        ("TYPE_PARAMETER", "<@A T> void m() {}", false),
        ("FIELD", "<@A T> void m() {}", true),
        ("METHOD", "<T> @A T m() { return null; }", false),
        ("FIELD", "<T> @A T m() { return null; }", true),
        ("LOCAL_VARIABLE", "void m() { @A int x=1; }", false),
        ("PARAMETER", "void m() { @A int x=1; }", true),
        (
            "LOCAL_VARIABLE",
            "void m(int[] xs) { for (@A int x : xs) {} }",
            false,
        ),
        ("FIELD", "void m(int[] xs) { for (@A int x : xs) {} }", true),
        (
            "PARAMETER",
            "void m() { try {} catch (@A RuntimeException e) {} }",
            false,
        ),
        (
            "LOCAL_VARIABLE",
            "void m() { try {} catch (@A RuntimeException e) {} }",
            true,
        ),
        ("PARAMETER", "IntTask task = (@A int x) -> x;", false),
        ("FIELD", "IntTask task = (@A int x) -> x;", true),
        (
            "LOCAL_VARIABLE",
            "boolean m(Object o) { return o instanceof @A String s; }",
            false,
        ),
        (
            "PARAMETER",
            "boolean m(Object o) { return o instanceof @A String s; }",
            true,
        ),
    ] {
        let source = format!(
            "import java.lang.annotation.*; @Target(ElementType.{target}) @interface A {{}} interface IntTask {{ int m(int x); }} class C {{ {declaration} }}"
        );
        let found = findings(&source, AnnotationTargetCheck);
        assert_eq!(
            kinds(&found),
            if expected {
                vec![K::AnnotationNotApplicable]
            } else {
                vec![]
            },
            "{source}"
        );
        if expected {
            assert_eq!(at(&source, &found[0]), "@A");
        }
    }
}

#[test]
fn annotation_targets_cover_interfaces_enums_records_compact_constructors_for_and_resources() {
    let preamble = "import java.lang.annotation.*;\n";
    for (target, usage, expected) in [
        ("TYPE", "@Mark interface I {}", false),
        ("ANNOTATION_TYPE", "@Mark interface I {}", true),
        ("TYPE", "@Mark enum E { ONE }", false),
        ("FIELD", "@Mark enum E { ONE }", true),
        ("TYPE", "@Mark record R(int x) {}", false),
        ("RECORD_COMPONENT", "@Mark record R(int x) {}", true),
        ("CONSTRUCTOR", "record R(int x) { @Mark R {} }", false),
        ("METHOD", "record R(int x) { @Mark R {} }", true),
        (
            "PARAMETER",
            "record R(int x) { R(@Mark int x) { this.x = x; } }",
            false,
        ),
        ("TYPE_PARAMETER", "record R<@Mark T>(T x) {}", false),
        ("RECORD_COMPONENT", "record R<@Mark T>(T x) {}", true),
        ("TYPE_PARAMETER", "class C { <@Mark T> C(T x) {} }", false),
        ("CONSTRUCTOR", "class C { <@Mark T> C(T x) {} }", true),
        (
            "LOCAL_VARIABLE",
            "class C { void m() { for (@Mark int i = 0; i < 1; i++) {} } }",
            false,
        ),
        (
            "PARAMETER",
            "class C { void m() { for (@Mark int i = 0; i < 1; i++) {} } }",
            true,
        ),
        (
            "LOCAL_VARIABLE",
            "class C { void m() throws Exception { try (@Mark AutoCloseable r = null) {} } }",
            false,
        ),
        (
            "FIELD",
            "class C { void m() throws Exception { try (@Mark AutoCloseable r = null) {} } }",
            true,
        ),
    ] {
        let source =
            format!("{preamble}@Target(ElementType.{target}) @interface Mark {{}} {usage}");
        let found = findings(&source, AnnotationTargetCheck);
        assert_eq!(
            kinds(&found),
            if expected {
                vec![K::AnnotationNotApplicable]
            } else {
                vec![]
            },
            "{target}: {usage}"
        );
    }
}

#[test]
fn annotation_targets_distinguish_package_and_module_declarations_from_types() {
    for (target, path, source, expected) in [
        ("PACKAGE", "p/package-info.java", "@A package p;", false),
        ("TYPE", "p/package-info.java", "@A package p;", true),
        (
            "MODULE",
            "module-info.java",
            "import p.A; @A module m {}",
            false,
        ),
        (
            "PACKAGE",
            "module-info.java",
            "import p.A; @A module m {}",
            true,
        ),
    ] {
        let mut db = TestDb::new();
        let declaration = format!(
            "package p; import java.lang.annotation.*; @Target(ElementType.{target}) public @interface A {{}}"
        );
        db.add_file_at("p/A.java", &declaration, vlie_salsa::Language::Java);
        let (file, _) = db.add_file_at(path, source, vlie_salsa::Language::Java);
        db.seal_workspace();
        let found = check(&db, file, AnnotationTargetCheck);
        assert_eq!(
            kinds(&found),
            if expected {
                vec![K::AnnotationNotApplicable]
            } else {
                vec![]
            },
            "{target} on {source}"
        );
    }
}

#[test]
fn shadowed_meta_annotations_do_not_apply_platform_rules() {
    let source = "enum Element { TYPE } @interface Target { Element[] value(); } @Target({Element.TYPE,Element.TYPE}) @interface Marker {} @Marker class C { @Marker int field; }";
    assert!(findings(source, AnnotationUseCheck).is_empty());
    assert!(findings(source, AnnotationTargetCheck).is_empty());

    let source = "@interface Repeatable { Class<?> value(); } @Repeatable(Many.class) @interface One {} @interface Many {} @One @One class C {}";
    assert!(findings(source, RepeatableContainerCheck).is_empty());
    let found = findings(source, RepeatableAnnotationCheck);
    assert_eq!(kinds(&found), [K::InvalidRepeatableAnnotation]);
    assert_eq!(at(source, &found[0]), "@One");
}

#[test]
fn platform_meta_annotation_identity_resolves_at_its_declaration() {
    let mut db = TestDb::new();
    db.add_java("package java.lang.annotation; public enum ElementType { TYPE, METHOD }");
    db.add_java(
        "package java.lang.annotation; public @interface Target { ElementType[] value(); }",
    );
    db.add_java("package p; import java.lang.annotation.*; @Target(ElementType.METHOD) public @interface Marker {}");
    db.add_java("package q; public @interface Target {}");
    let source =
        "import p.Marker; import q.Target; class C { @Marker int bad; @Marker void good() {} }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = check(&db, file, AnnotationTargetCheck);
    assert_eq!(kinds(&found), [K::AnnotationNotApplicable]);
    assert_eq!(at(source, &found[0]), "@Marker");
}

#[test]
fn fully_qualified_platform_target_and_statically_imported_element_types_constrain_uses() {
    let source = "import static java.lang.annotation.ElementType.CONSTRUCTOR;\n\
        import static java.lang.annotation.ElementType.FIELD;\n\
        @java.lang.annotation.Target({CONSTRUCTOR, FIELD}) @interface OnlyCtorOrField {}\n\
        @OnlyCtorOrField class C {\n\
            @OnlyCtorOrField int okField;\n\
            @OnlyCtorOrField C() {}\n\
            @OnlyCtorOrField void badMethod() {}\n\
        }";
    let found = findings(source, AnnotationTargetCheck);
    assert_eq!(kinds(&found), [K::AnnotationNotApplicable; 2]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["@OnlyCtorOrField", "@OnlyCtorOrField"]
    );
}

#[test]
fn annotation_without_target_applies_to_declarations_and_type_parameters_on_modern_java() {
    let source = "@interface Unrestricted {}\n\
        @Unrestricted class C<@Unrestricted T> {\n\
            @Unrestricted int field;\n\
            @Unrestricted C(@Unrestricted int p) {}\n\
            <@Unrestricted U> @Unrestricted void m() { @Unrestricted int local = 0; }\n\
        }\n\
        record R(@Unrestricted int comp) {}";
    assert!(findings(source, AnnotationTargetCheck).is_empty());
}

#[test]
fn annotation_target_on_class_type_parameters_is_distinct_from_method_and_field_targets() {
    for (target, use_site, diagnostic) in [
        ("TYPE_PARAMETER", "class C<@Mark T> {}", None),
        (
            "METHOD",
            "class C<@Mark T> {}",
            Some(K::AnnotationNotApplicable),
        ),
        (
            "TYPE",
            "interface C<@Mark T> {}",
            Some(K::AnnotationNotApplicable),
        ),
        ("TYPE_USE", "class C<@Mark T> {}", None),
        (
            "FIELD",
            "class C<@Mark T> {}",
            Some(K::AnnotationNotApplicable),
        ),
    ] {
        let source = format!(
            "import java.lang.annotation.Target; import java.lang.annotation.ElementType; @Target(ElementType.{target}) @interface Mark {{}} {use_site}"
        );
        let found = findings(&source, AnnotationTargetCheck);
        assert_eq!(
            kinds(&found),
            diagnostic.into_iter().collect::<Vec<_>>(),
            "{source}: {found:?}"
        );
        if let Some(first) = found.first() {
            assert_eq!(at(&source, first), "@Mark");
        }
    }
}

#[test]
fn annotation_target_uses_updated_metadata_in_another_source_file() {
    let source = "@Mark class C { @Mark int field; }";
    let (mut db, file) = fixture(source);
    let (target, _) =
        db.add_java("import java.lang.annotation.*; @Target(ElementType.FIELD) @interface Mark {}");
    db.seal_workspace();
    let found = check(&db, file, AnnotationTargetCheck);
    assert_eq!(kinds(&found), [K::AnnotationNotApplicable]);
    assert_eq!(usize::from(found[0].range.start()), 0);
    db.set_file_text(
        target,
        "import java.lang.annotation.*; @Target(ElementType.TYPE) @interface Mark {}",
    );
    let found = check(&db, file, AnnotationTargetCheck);
    assert_eq!(kinds(&found), [K::AnnotationNotApplicable]);
    assert_eq!(
        usize::from(found[0].range.end()),
        source.rfind("@Mark").unwrap() + "@Mark".len()
    );
}

#[test]
fn type_use_targets_require_a_written_type_or_an_applicable_declaration_target() {
    let source = "import java.lang.annotation.*; @Target(ElementType.TYPE_USE) @interface A {} @Target({ElementType.TYPE_USE,ElementType.METHOD,ElementType.LOCAL_VARIABLE,ElementType.PARAMETER}) @interface B {} @A class C<@A T> { @A C() {} @A int field; @A void bad() {} <U> @A void generic() {} @B void allowed() {} @A int value() { return 0; } interface Task { int apply(int x); } record R(String s) {} void body(Object o, int[] values) { @A var a = 1; @B var b = 1; @A int c = 1; for (@A var d : values) {} for (@A int e : values) {} if (o instanceof R(@A var s)) {} if (o instanceof R(@B var s)) {} if (o instanceof R(@A String s)) {} Task f = (@A var v) -> v; Task g = (@B var v) -> v; Task h = (@A int v) -> v; } }";
    let found = findings(source, AnnotationTargetCheck);
    assert_eq!(kinds(&found), [K::AnnotationNotApplicable; 6], "{found:?}");
    let positions = [
        "@A void bad",
        "@A void generic",
        "@A var a",
        "@A var d",
        "@A var s",
        "@A var v",
    ];
    assert_eq!(
        found
            .iter()
            .map(|d| usize::from(d.range.start()) + source[d.range].find('@').unwrap())
            .collect::<Vec<_>>(),
        positions.map(|s| source.find(s).unwrap())
    );
    assert!(findings(source, TypeAnnotationCheck).is_empty());
}

#[test]
fn type_use_targets_do_not_annotate_package_or_module_declarations() {
    for (path, source, additional_target) in [
        ("p/package-info.java", "@A package p;", "PACKAGE"),
        ("module-info.java", "@p.A module m {}", "MODULE"),
    ] {
        let mut db = TestDb::new();
        let annotation = "package p; import java.lang.annotation.*; @Target(ElementType.TYPE_USE) public @interface A {}";
        let (declaration, _) = db.add_file_at("p/A.java", annotation, vlie_salsa::Language::Java);
        let (file, _) = db.add_file_at(path, source, vlie_salsa::Language::Java);
        db.seal_workspace();
        let found = check(&db, file, AnnotationTargetCheck);
        assert_eq!(
            kinds(&found),
            [K::AnnotationNotApplicable],
            "{source}: {found:?}"
        );
        db.set_file_text(
            declaration,
            &annotation.replace(
                "ElementType.TYPE_USE",
                &format!("{{ElementType.TYPE_USE,ElementType.{additional_target}}}"),
            ),
        );
        assert!(check(&db, file, AnnotationTargetCheck).is_empty());
        db.set_file_text(declaration, annotation);
        assert_eq!(check(&db, file, AnnotationTargetCheck), found);
    }
}

#[test]
fn var_lambda_type_use_applicability_revalidates_when_source_release_changes() {
    let source = "import java.lang.annotation.*; @Target(ElementType.TYPE_USE) @interface A {} class C { interface Task { int apply(int i); } Task f = (@A var i) -> i; }";
    let (mut db, file) = fixture(source);
    for (java, expected) in [
        (11, vec![]),
        (19, vec![]),
        (20, vec![K::AnnotationNotApplicable]),
        (25, vec![K::AnnotationNotApplicable]),
        (19, vec![]),
    ] {
        set_java_release(&mut db, java, false);
        let found = check(&db, file, AnnotationTargetCheck);
        assert_eq!(kinds(&found), expected, "Java {java}: {found:?}");
    }
}

#[test]
fn pure_type_positions_and_element_values_are_ignored_by_declaration_target_check() {
    let source = "import java.lang.annotation.*;\n\
        @Target(ElementType.METHOD) @interface MethodOnly {}\n\
        @interface Wrapper { MethodOnly value() default @MethodOnly; }\n\
        class Box<T> {}\n\
        class C extends @MethodOnly Object {\n\
            Box<@MethodOnly String> field;\n\
            int @MethodOnly [] arr = new int @MethodOnly [1];\n\
            @Wrapper(@MethodOnly)\n\
            void m(Object o) {\n\
                Object cast = (@MethodOnly String) o;\n\
                boolean b = o instanceof @MethodOnly String;\n\
            }\n\
        }";
    assert!(findings(source, AnnotationTargetCheck).is_empty());
}

#[test]
fn nested_target_annotations_on_member_interfaces_resolve_and_revalidate_cleanly() {
    let mut db = TestDb::new();
    let (defs, _) = db.add_java(
        "package p; import java.lang.annotation.*;\n\
         public class Holder {\n\
             @Target(ElementType.CONSTRUCTOR) public @interface CtorMark {}\n\
         }",
    );
    let source =
        "import p.Holder; class Use { @Holder.CtorMark Use() {} @Holder.CtorMark int bad; }";
    let (use_file, _) = db.add_java(source);
    db.seal_workspace();

    let found = check(&db, use_file, AnnotationTargetCheck);
    assert_eq!(kinds(&found), [K::AnnotationNotApplicable]);
    assert_eq!(at(source, &found[0]), "@Holder.CtorMark");

    db.set_file_text(
        defs,
        "package p; import java.lang.annotation.*;\n\
         public class Holder {\n\
             @Target({ElementType.CONSTRUCTOR, ElementType.FIELD}) public @interface CtorMark {}\n\
         }",
    );
    assert!(check(&db, use_file, AnnotationTargetCheck).is_empty());
}

#[test]
fn platform_target_fallback_distinguishes_absent_platform_from_unimported_or_shadowed_target() {
    use vlie_analysis_semantic_context::semantic::SemanticContext;
    use vlie_item_tree::{Name, TypeRef};
    use vlie_syntax_kind::SyntaxKind;
    use vlie_test_mocks::{ClassFileSpec, class_file_bytes, install_class_archive};

    let resolve_first_annotation_target =
        |db: &TestDb, file: vlie_salsa::SourceFile, tr: &TypeRef| {
            let cx = SemanticContext::new(db.db(), file);
            let ann = cx
                .cst_root()
                .descendants()
                .find(|n| n.kind() == SyntaxKind::ANNOTATION)
                .expect("annotation node");
            cx.resolve_type_ref_at(&ann, tr).map(|tid| {
                let fqn = tid.fqn(db.db());
                let mut full = fqn.package.as_str().to_string();
                for seg in &fqn.class_path {
                    if !full.is_empty() {
                        full.push('.');
                    }
                    full.push_str(seg.as_str());
                }
                full
            })
        };

    let simple_target = TypeRef::named([], Name::new("Target"));
    let qualified_target = TypeRef::named(
        [
            Name::new("java"),
            Name::new("lang"),
            Name::new("annotation"),
        ],
        Name::new("Target"),
    );
    let unimported =
        "@Target(java.lang.annotation.ElementType.FIELD) @interface A {} @A class C {}";

    // 1. Unavailable platform (isolated DB): `@Target` does not resolve, and the
    //    platform-absent fallback still enforces the target rule.
    let mut bare_db = TestDb::new();
    let (bare_file, _) = bare_db.add_java(unimported);
    bare_db.seal_workspace();
    assert_eq!(
        resolve_first_annotation_target(&bare_db, bare_file, &simple_target),
        None
    );
    assert_eq!(
        kinds(&check(&bare_db, bare_file, AnnotationTargetCheck)),
        [K::AnnotationNotApplicable]
    );

    let platform_target = class_file_bytes(&ClassFileSpec {
        internal_name: "java/lang/annotation/Target",
        access_flags: 0x2601,
        interfaces: &["java/lang/annotation/Annotation"],
        ..Default::default()
    });
    let platform_element_type = class_file_bytes(&ClassFileSpec {
        internal_name: "java/lang/annotation/ElementType",
        access_flags: 0x4031,
        super_internal: "java/lang/Enum",
        ..Default::default()
    });

    // 2. Populated platform with NO default-package `@interface Target` (isolated DB):
    //    unimported `@Target` is genuinely unresolved (`None`) and must NOT trigger the
    //    platform fallback, while qualified and imported `@Target` resolve to
    //    `java.lang.annotation.Target` and enforce the target rule.
    let mut unresolved_jdk_db = TestDb::new();
    let (unimported_file, _) = unresolved_jdk_db.add_java(unimported);
    let (qualified_file, _) = unresolved_jdk_db.add_file_at(
        "Qualified.java",
        "@java.lang.annotation.Target(java.lang.annotation.ElementType.FIELD) @interface QA {} @QA class QC {}",
        vlie_salsa::Language::Java,
    );
    let (imported_file, _) = unresolved_jdk_db.add_file_at(
        "Imported.java",
        "import java.lang.annotation.Target; @Target(java.lang.annotation.ElementType.FIELD) @interface IA {} @IA class IC {}",
        vlie_salsa::Language::Java,
    );
    unresolved_jdk_db.seal_workspace();
    install_class_archive(
        &mut unresolved_jdk_db,
        "platform-annotations.jar",
        &[
            ("java/lang/annotation/Target.class", &platform_target),
            (
                "java/lang/annotation/ElementType.class",
                &platform_element_type,
            ),
        ],
    );

    assert_eq!(
        resolve_first_annotation_target(&unresolved_jdk_db, unimported_file, &simple_target),
        None
    );
    assert!(check(&unresolved_jdk_db, unimported_file, AnnotationTargetCheck).is_empty());
    assert_eq!(
        resolve_first_annotation_target(&unresolved_jdk_db, qualified_file, &qualified_target)
            .as_deref(),
        Some("java.lang.annotation.Target")
    );
    assert_eq!(
        kinds(&check(
            &unresolved_jdk_db,
            qualified_file,
            AnnotationTargetCheck
        )),
        [K::AnnotationNotApplicable]
    );
    assert_eq!(
        resolve_first_annotation_target(&unresolved_jdk_db, imported_file, &simple_target)
            .as_deref(),
        Some("java.lang.annotation.Target")
    );
    assert_eq!(
        kinds(&check(
            &unresolved_jdk_db,
            imported_file,
            AnnotationTargetCheck
        )),
        [K::AnnotationNotApplicable]
    );

    // 3. Populated platform WITH default-package `@interface Target` (isolated DB):
    //    `@Target` resolves to the user-declared `Target` (not `java.lang.annotation.Target`)
    //    and does not enforce platform target rules.
    let mut shadowed_jdk_db = TestDb::new();
    let (shadowed_file, _) = shadowed_jdk_db.add_file_at(
        "Shadowed.java",
        "@interface Target { java.lang.annotation.ElementType value(); }\n\
         @Target(java.lang.annotation.ElementType.FIELD) @interface SA {}\n\
         @SA class SC {}",
        vlie_salsa::Language::Java,
    );
    shadowed_jdk_db.seal_workspace();
    install_class_archive(
        &mut shadowed_jdk_db,
        "platform-annotations.jar",
        &[
            ("java/lang/annotation/Target.class", &platform_target),
            (
                "java/lang/annotation/ElementType.class",
                &platform_element_type,
            ),
        ],
    );

    assert_eq!(
        resolve_first_annotation_target(&shadowed_jdk_db, shadowed_file, &simple_target).as_deref(),
        Some("Target")
    );
    assert!(check(&shadowed_jdk_db, shadowed_file, AnnotationTargetCheck).is_empty());
}
