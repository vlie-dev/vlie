// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_annotations_java::deprecation::{
    DeprecatedTypeUseCheck, ProfileImportCheck, ident, is_type_declaration, qualified_name,
};
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext};
use vlie_diagnostics::DiagnosticKind as K;
use vlie_item_tree::{Name, TypeRef};
use vlie_salsa::SourceFile;
use vlie_syntax_kind::SyntaxKind;
use vlie_test_mocks::{
    ClassFileSpec, ClassMemberSpec, TestDb, class_file_bytes, install_class_archive,
};

use super::{at, check, disable, enable, kinds, set_java_release};

pub(super) fn standard_deprecated() -> TestDb {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java(
        "package java.lang; public @interface Deprecated { boolean forRemoval() default false; }",
    );
    db
}

pub(super) fn deprecated_use(source: &str) -> (TestDb, SourceFile) {
    let mut db = standard_deprecated();
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(
        &mut db,
        &[
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
            K::IneffectiveDeprecatedAnnotation,
        ],
    );
    (db, file)
}

#[test]
fn deprecated_type_use_check_exposes_name_and_all_seven_codes() {
    assert_eq!(DeprecatedTypeUseCheck.name(), "DeprecatedTypeUseCheck");
    assert_eq!(
        DeprecatedTypeUseCheck.codes(),
        &[
            K::ForRemovalApiUse,
            K::DeprecatedApiUse,
            K::InternalProprietaryApiUse,
            K::PreviewApiDisabled,
            K::PreviewApiReflectiveUse,
            K::ClassFileUnreadable,
            K::NotInProfile,
        ]
    );
}

#[test]
fn public_deprecation_helpers_format_names_extract_identifiers_and_classify_declarations() {
    let mut db = TestDb::new();
    db.add_java("package p.q; public class Outer { public static class Inner {} }");
    let (file, _) = db.add_java(
        "class DefaultOuter {\n\
            static class DefaultInner {}\n\
            /** leading doc comment */ int commentedField;\n\
            public static void plain() {}\n\
        }",
    );
    db.seal_workspace();

    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    let resolve = |qualifier: &[&str], simple: &str| {
        let q: Vec<Name> = qualifier.iter().map(|s| Name::new(*s)).collect();
        cx.resolve_type_ref_at(&root, &TypeRef::named(q, Name::new(simple)))
            .expect("resolved helper target")
    };

    assert_eq!(
        qualified_name(&cx, resolve(&[], "DefaultOuter")).as_str(),
        "DefaultOuter"
    );
    assert_eq!(
        qualified_name(&cx, resolve(&["DefaultOuter"], "DefaultInner")).as_str(),
        "DefaultOuter.DefaultInner"
    );
    assert_eq!(
        qualified_name(&cx, resolve(&["p", "q"], "Outer")).as_str(),
        "p.q.Outer"
    );
    assert_eq!(
        qualified_name(&cx, resolve(&["p", "q", "Outer"], "Inner")).as_str(),
        "p.q.Outer.Inner"
    );

    let field_name = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::DECLARATOR)
        .and_then(|d| d.children().find(|c| c.kind() == SyntaxKind::NAME))
        .unwrap();
    assert_eq!(ident(&field_name).as_deref(), Some("commentedField"));

    let keyword_only_modifiers = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::MODIFIER_LIST)
        .unwrap();
    assert_eq!(ident(&keyword_only_modifiers), None);

    for kind in [
        SyntaxKind::CLASS_DECL,
        SyntaxKind::INTERFACE_DECL,
        SyntaxKind::ENUM_DECL,
        SyntaxKind::RECORD_DECL,
        SyntaxKind::ANNOTATION_DECL,
    ] {
        assert!(is_type_declaration(kind), "{kind:?}");
    }
    for kind in [
        SyntaxKind::METHOD_DECL,
        SyntaxKind::CONSTRUCTOR_DECL,
        SyntaxKind::FIELD_DECL,
        SyntaxKind::LOCAL_VAR_DECL,
        SyntaxKind::PACKAGE_DECL,
        SyntaxKind::MODULE_DECL,
        SyntaxKind::TYPE_PARAM,
        SyntaxKind::RECORD_COMPONENT,
        SyntaxKind::NEW_EXPR,
        SyntaxKind::ENUM_CONSTANT,
    ] {
        assert!(!is_type_declaration(kind), "{kind:?}");
    }
}

#[test]
fn type_use_check_skips_early_when_all_lints_preview_and_profile_are_disabled() {
    let source = "@Deprecated(forRemoval=true) class Gone {} class C { Gone field; }";
    let (mut db, file) = deprecated_use(source);
    set_java_release(&mut db, 27, true);
    disable(
        &mut db,
        &[
            K::ForRemovalApiUse,
            K::DeprecatedApiUse,
            K::InternalProprietaryApiUse,
            K::PreviewApiReflectiveUse,
            K::ClassFileUnreadable,
        ],
    );
    assert!(check(&db, file, DeprecatedTypeUseCheck).is_empty());
}

#[test]
fn type_use_distinguishes_ordinary_deprecation_and_removal() {
    let source = "@Deprecated class Old {} @Deprecated(forRemoval=true) class Gone {} class Fresh {}\n\
                  class C { Old a; Gone b; Fresh c; Missing d; }";
    let (db, file) = deprecated_use(source);
    let found = check(&db, file, DeprecatedTypeUseCheck);
    assert_eq!(kinds(&found), [K::DeprecatedApiUse, K::ForRemovalApiUse]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["Old", "Gone"]
    );
}

#[test]
fn deprecation_from_doc_comment_and_source_edits_are_observable() {
    let mut db = standard_deprecated();
    let (library, _) = db.add_java("/** @deprecated use a different class. */ class Old {}");
    let (file, _) = db.add_java("class C { Old field; }");
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse]);
    assert_eq!(
        kinds(&check(&db, file, DeprecatedTypeUseCheck)),
        [K::DeprecatedApiUse]
    );
    db.set_file_text(library, "class Old {}");
    assert!(check(&db, file, DeprecatedTypeUseCheck).is_empty());
}

#[test]
fn outermost_class_exempts_uses_of_its_own_deprecated_types() {
    let source = "class Outer { @Deprecated static class Inner {} Inner own; } class C { Outer.Inner other; }";
    let (db, file) = deprecated_use(source);
    let found = check(&db, file, DeprecatedTypeUseCheck);
    assert_eq!(kinds(&found), [K::DeprecatedApiUse]);
    assert_eq!(found[0].args[0], "Outer.Inner");
    assert_eq!(at(source, &found[0]), ".Inner");
}

#[test]
fn deprecated_type_qualifier_is_reported_at_member_selection() {
    let source = "@Deprecated class Old { static class Inner {} } class C { Old.Inner f; }";
    let (db, file) = deprecated_use(source);
    let found = check(&db, file, DeprecatedTypeUseCheck);
    assert_eq!(kinds(&found), [K::DeprecatedApiUse]);
    assert_eq!(found[0].args[0], "Old");
}

#[test]
fn parameterized_outer_type_qualifiers_and_package_prefixes_report_each_deprecated_class_once() {
    let mut db = standard_deprecated();
    db.add_java(
        "package p;\n\
         @Deprecated public class GenericOld<T> {\n\
             @Deprecated(forRemoval=true) public class InnerGone {}\n\
         }",
    );
    let source = "class C {\n\
        p.GenericOld<String>.InnerGone field;\n\
    }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse, K::ForRemovalApiUse]);

    let mut found = check(&db, file, DeprecatedTypeUseCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(
        kinds(&found),
        [K::DeprecatedApiUse, K::ForRemovalApiUse],
        "{found:?}"
    );
    assert_eq!(found[0].args[0], "p.GenericOld");
    assert_eq!(found[0].args[1], "p");
    assert_eq!(found[1].args[0], "p.GenericOld.InnerGone");
    assert_eq!(found[1].args[1], "p");
}

#[test]
fn deprecated_type_uses_report_across_supertypes_bounds_casts_creations_and_record_components() {
    let source = "@Deprecated class OldBase {}\n\
        @Deprecated(forRemoval=true) interface GoneApi {}\n\
        record Rec(OldBase component) implements GoneApi {}\n\
        class Sub<T extends OldBase & GoneApi> extends OldBase implements GoneApi {\n\
            Object m(Object x) {\n\
                Object created = new OldBase();\n\
                return (GoneApi) x;\n\
            }\n\
        }";
    let (db, file) = deprecated_use(source);
    let found = check(&db, file, DeprecatedTypeUseCheck);
    assert_eq!(
        kinds(&found),
        [
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
        ]
    );
}

#[test]
fn deprecated_class_literals_are_checked_in_annotation_values_not_expressions() {
    let mut db = standard_deprecated();
    db.add_java("package java.lang; public class Class<T> {}");
    let source = "@Deprecated(forRemoval=true) class Gone {} @interface A { Class<?> value(); } @A(Gone.class) class C { Class<?> m() { return Gone.class; } }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = check(&db, file, DeprecatedTypeUseCheck);
    assert_eq!(kinds(&found), [K::ForRemovalApiUse]);
    assert_eq!(at(source, &found[0]), "Gone");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("Gone.class").unwrap()
    );
}

#[test]
fn primitive_and_void_class_literals_in_annotation_values_report_nothing() {
    let mut db = standard_deprecated();
    db.add_java("package java.lang; public class Class<T> {}");
    let source = "@interface A { Class<?>[] value(); }\n\
        @A({int.class, boolean.class, void.class, double[][].class}) class C {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse, K::ForRemovalApiUse]);
    assert!(check(&db, file, DeprecatedTypeUseCheck).is_empty());
}

#[test]
fn deprecated_class_literals_in_array_and_nested_annotation_values_keep_their_declaration_kind() {
    let source = "@Deprecated class Old {} @Deprecated(forRemoval=true) class Gone {} @interface Nested { Class<?> type(); } @interface All { Class<?>[] value(); Nested nested(); } @All(value={Old.class,Gone.class},nested=@Nested(type=Old.class)) class C {}";
    let (db, file) = deprecated_use(source);
    let found = check(&db, file, DeprecatedTypeUseCheck);
    assert_eq!(
        kinds(&found),
        [
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
            K::DeprecatedApiUse
        ]
    );
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["Old", "Gone", "Old"]
    );
}

#[test]
fn deprecated_classes_named_by_array_class_literals_are_checked_once() {
    let source = "@Deprecated class Old {} @Deprecated(forRemoval=true) class Gone {} @interface A { Class<?>[] value(); } @A({Old[].class, Gone[][].class, Old.class, int[].class}) class C {}";
    let (db, file) = deprecated_use(source);
    let found = check(&db, file, DeprecatedTypeUseCheck);
    assert_eq!(
        kinds(&found),
        [
            K::DeprecatedApiUse,
            K::ForRemovalApiUse,
            K::DeprecatedApiUse
        ]
    );
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["Old", "Gone", "Old"]
    );
}

#[test]
fn deprecated_qualifiers_of_annotation_class_literals_are_checked() {
    let source = "@Deprecated class Old { static class Inner {} } class Outer { @Deprecated(forRemoval=true) static class Gone {} } @interface A { Class<?>[] value(); } @A({Old.Inner.class, Old.Inner[].class, Outer.Gone.class}) class C {}";
    let (db, file) = deprecated_use(source);
    let found = check(&db, file, DeprecatedTypeUseCheck);
    assert_eq!(
        kinds(&found),
        [
            K::DeprecatedApiUse,
            K::DeprecatedApiUse,
            K::ForRemovalApiUse
        ]
    );
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["Old", "Old", "Outer.Gone"]
    );
}

#[test]
fn binary_deprecation_metadata_is_read_and_invalidates_with_archive_replacement() {
    let mut db = standard_deprecated();
    let source = "import api.Old; import api.Gone; import static api.Gone.X; class C { Old old; Gone gone; }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse, K::ForRemovalApiUse]);
    let old = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Old",
        deprecated: Some(false),
        ..Default::default()
    });
    let gone = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Gone",
        deprecated: Some(true),
        fields: &[ClassMemberSpec {
            name: "X",
            descriptor: "I",
            access_flags: 0x0019,
            constant_int: Some(1),
            ..Default::default()
        }],
        ..Default::default()
    });
    install_class_archive(
        &mut db,
        "deprecation",
        &[("api/Old.class", &old), ("api/Gone.class", &gone)],
    );
    let found = check(&db, file, DeprecatedTypeUseCheck);
    assert_eq!(
        found
            .iter()
            .map(|d| (d.kind, at(source, d)))
            .collect::<Vec<_>>(),
        [(K::DeprecatedApiUse, "Old"), (K::ForRemovalApiUse, "Gone")]
    );
    let found = check(&db, file, ProfileImportCheck);
    assert_eq!(kinds(&found), [K::ForRemovalApiUse]);
    assert_eq!(at(source, &found[0]), ".Gone");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find(".Gone.X").unwrap()
    );
    let old = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Old",
        ..Default::default()
    });
    install_class_archive(
        &mut db,
        "deprecation",
        &[("api/Old.class", &old), ("api/Gone.class", &gone)],
    );
    assert_eq!(
        kinds(&check(&db, file, DeprecatedTypeUseCheck)),
        [K::ForRemovalApiUse]
    );
}

#[test]
fn deprecated_type_use_follows_source_annotation_removal_and_restoration() {
    let mut db = standard_deprecated();
    let (decl, _) = db.add_java("@Deprecated public class Old {}");
    let source = "class C { Old value; }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse, K::ForRemovalApiUse]);
    let found = check(&db, file, DeprecatedTypeUseCheck);
    assert_eq!(kinds(&found), [K::DeprecatedApiUse]);
    db.set_file_text(decl, "public class Old {}");
    assert!(check(&db, file, DeprecatedTypeUseCheck).is_empty());
    db.set_file_text(decl, "@Deprecated(forRemoval=true) public class Old {}");
    assert_eq!(
        kinds(&check(&db, file, DeprecatedTypeUseCheck)),
        [K::ForRemovalApiUse]
    );
}

#[test]
fn deprecation_distinguishes_enum_nested_parameter_types_from_platform_string() {
    let mut db = standard_deprecated();
    db.add_java("package java.lang; public class String {}");
    db.add_java("enum E { ONE; @Deprecated(forRemoval=true) static class String {} static E valueOf(String x){return ONE;} }");
    let source = "class C { E.String a; java.lang.String b; }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::ForRemovalApiUse]);
    let found = check(&db, file, DeprecatedTypeUseCheck);
    assert_eq!(kinds(&found), [K::ForRemovalApiUse]);
    assert_eq!(at(source, &found[0]), ".String");
    assert_eq!(found[0].args[0], "E.String");
}

#[test]
fn qualified_enum_type_use_preserves_the_shadowing_classifier_metadata() {
    let mut db = standard_deprecated();
    db.add_java("package java.lang; public class String {}");
    db.add_java("enum E { ONE; static class java { static class lang { @Deprecated(forRemoval=true) static class String {} } } }");
    let source = "class C { E.java.lang.String nested; java.lang.String platform; }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::ForRemovalApiUse]);
    let found = check(&db, file, DeprecatedTypeUseCheck);
    assert_eq!(kinds(&found), [K::ForRemovalApiUse]);
    assert_eq!(found[0].args[0], "E.java.lang.String");
}

#[test]
fn deprecated_qualified_type_revalidates_when_binary_metadata_changes() {
    let mut db = standard_deprecated();
    let source = "class C { p.Old value; }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DeprecatedApiUse, K::ForRemovalApiUse]);
    for (deprecated, expected) in [
        (Some(false), vec![K::DeprecatedApiUse]),
        (Some(true), vec![K::ForRemovalApiUse]),
        (None, vec![]),
    ] {
        let bytes = class_file_bytes(&ClassFileSpec {
            internal_name: "p/Old",
            deprecated,
            ..Default::default()
        });
        install_class_archive(&mut db, "type-deprecation-edit", &[("p/Old.class", &bytes)]);
        assert_eq!(kinds(&check(&db, file, DeprecatedTypeUseCheck)), expected);
    }
}
