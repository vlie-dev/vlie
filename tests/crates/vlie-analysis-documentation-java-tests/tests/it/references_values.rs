// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_documentation_java::doc_comment::DocReferenceCheck;
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_test_mocks::{
    ClassFileSpec, ClassMemberSpec, TestDb, class_file_bytes, install_class_archive,
};

use super::{at, check, enable, findings, fixture, kinds};

#[test]
fn constants_and_nonconstants_have_distinct_value_tag_rules() {
    for (comment, declaration, expected) in [
        ("{@value}", "static final int K = 1;", false),
        ("{@value}", "static int K = 1;", true),
        ("{@value}", "void f() {}", true),
        ("{@value #K}", "static final int K = 1;", false),
        ("{@value #K}", "int K = 1;", true),
        ("{@value #f}", "void f() {}", true),
        ("{@value %d #K}", "static final int K = 1;", false),
        ("{@value %d%d #K}", "static final int K = 1;", true),
    ] {
        let source = format!("class A {{ /** {comment} */ {declaration} }}");
        let found = findings(&source, DocReferenceCheck);
        assert_eq!(
            kinds(&found),
            if expected {
                vec![K::DocValueTagInvalid]
            } else {
                vec![]
            },
            "{source}"
        );
    }
}

#[test]
fn unresolved_explicit_value_reference_reports_both_reference_and_value_errors() {
    let source = "interface A { /** {@value #missing} */ int x=1; }";
    let found = findings(source, DocReferenceCheck);
    assert_eq!(
        kinds(&found),
        [K::UnresolvedDocReference, K::DocValueTagInvalid]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["#missing", "{"]
    );
}

#[test]
fn value_tag_constant_resolution_tracks_cross_file_constant_edits() {
    let mut db = TestDb::new();
    let (constants, _) = db.add_java(
        "package p; public class Constants { public static final int X = 1; public static final int Y = X + 1; }",
    );
    let source = "import p.Constants; /** {@value Constants#X} {@value Constants#Y} */ class A {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DocValueTagInvalid]);
    assert!(check(&db, file, DocReferenceCheck).is_empty());
    db.set_file_text(
        constants,
        "package p; public class Constants { public static int X = 1; public static final int Y = X + 1; }",
    );
    let mut found = check(&db, file, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(kinds(&found), [K::DocValueTagInvalid; 2]);
    assert_eq!(
        found
            .iter()
            .map(|d| usize::from(d.range.start()))
            .collect::<Vec<_>>(),
        source
            .match_indices("{@value")
            .map(|(offset, _)| offset)
            .collect::<Vec<_>>()
    );
    db.set_file_text(
        constants,
        "package p; public class Constants { public static int X = 1; public static final int Y = 4; }",
    );
    let found = check(&db, file, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::DocValueTagInvalid]);
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("{@value").unwrap()
    );
}

#[test]
fn value_tags_in_anonymous_classes_read_the_actual_constant_field() {
    let source = "class A { Object anonymous = new Object() { /** {@value} */ final int constant = 1; /** {@value} */ int nonconstant = 2; /** {@value #constant} {@value #nonconstant} */ int value; /** {@value #getClass()} */ Object illegal; }; }";
    let mut db = TestDb::new();
    db.add_java(
        "package java.lang; public class Object { public Object getClass() { return null; } }",
    );
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DocValueTagInvalid]);
    let mut found = check(&db, file, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(kinds(&found), [K::DocValueTagInvalid; 3]);
    assert_eq!(
        found
            .iter()
            .map(|d| usize::from(d.range.start()))
            .collect::<Vec<_>>(),
        [
            source.match_indices("{@value}").nth(1).unwrap().0,
            source.find("{@value #nonconstant}").unwrap(),
            source.find("{@value #getClass()}").unwrap()
        ]
    );
}

#[test]
fn value_tag_field_groups_require_each_declared_variable_to_be_constant() {
    let source = "class A { /** {@value} */ static final int C = 1, D = method(); /** {@value} */ static final int E = 1, F = E + 2; static int method(){return 2;} }";
    let found = findings(source, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::DocValueTagInvalid]);
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("{@value}").unwrap()
    );
}

#[test]
fn anonymous_value_tag_revalidates_after_constant_initializer_and_modifier_edits() {
    let source =
        "class A { Object o = new Object() { final int C = 1; /** {@value #C} */ int x; }; }";
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DocValueTagInvalid]);
    assert!(check(&db, file, DocReferenceCheck).is_empty());
    let edited = "class A { Object o = new Object() { int C = 1; /** {@value #C} */ int x; }; }";
    db.set_file_text(file, edited);
    let found = check(&db, file, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::DocValueTagInvalid]);
    assert_eq!(
        usize::from(found[0].range.start()),
        edited.find("{@value").unwrap()
    );
    db.set_file_text(
        file,
        "class A { Object o = new Object() { final int C = 4; /** {@value #C} */ int x; }; }",
    );
    assert!(check(&db, file, DocReferenceCheck).is_empty());
}

#[test]
fn enum_constant_body_value_tags_distinguish_its_fields_and_methods() {
    let source = "enum E { A { final int constant = 1; int nonconstant = 2; void action() {} /** {@value #constant} {@value #nonconstant} {@value #action()} */ int x; }; }";
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public abstract class Enum<E> {}");
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DocValueTagInvalid]);
    let mut found = check(&db, file, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(kinds(&found), [K::DocValueTagInvalid; 2]);
    assert_eq!(
        found
            .iter()
            .map(|d| usize::from(d.range.start()))
            .collect::<Vec<_>>(),
        [
            source.find("{@value #nonconstant}").unwrap(),
            source.find("{@value #action()}").unwrap()
        ]
    );
}

#[test]
fn doc_reference_value_tag_format_and_target_fail_independently() {
    let source = "class A { static int field; /** {@value %d%d #field} */ int target; }";
    let mut found = findings(source, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(kinds(&found), [K::DocValueTagInvalid; 2]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["{", "%d%d"]
    );
}

#[test]
fn inherited_and_shadowing_constant_fields_are_resolved_by_declaring_class() {
    let source = "class A extends Base { int K; /** {@value #K} {@value Base#K} {@value #OTHER} */ int field; }";
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("class Base { static final int K = 1; static final int OTHER = 2; }");
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DocValueTagInvalid]);
    let found = check(&db, file, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::DocValueTagInvalid]);
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("{@value #K}").unwrap()
    );
}

#[test]
fn documentation_value_tag_revalidates_when_binary_field_loses_constant_value() {
    let source = "/** {@value p.Values#NUMBER} */ class C {}";
    let (mut db, file) = fixture(source);
    enable(&mut db, &[K::DocValueTagInvalid]);
    for (constant_int, access_flags, expected) in [
        (Some(7), 0x0019, vec![]),
        (None, 0x0009, vec![K::DocValueTagInvalid]),
        (Some(7), 0x0019, vec![]),
    ] {
        let bytes = class_file_bytes(&ClassFileSpec {
            internal_name: "p/Values",
            fields: &[ClassMemberSpec {
                name: "NUMBER",
                descriptor: "I",
                access_flags,
                constant_int,
                ..Default::default()
            }],
            ..Default::default()
        });
        install_class_archive(&mut db, "doc-value", &[("p/Values.class", &bytes)]);
        assert_eq!(kinds(&check(&db, file, DocReferenceCheck)), expected);
    }
}

#[test]
fn value_tags_cover_enum_constants_string_constants_formats_and_unknown_supertypes() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public final class String {}");
    db.add_java("package java.lang; public abstract class Enum<E> {}");
    let bin = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Meta",
        fields: &[ClassMemberSpec {
            name: "TITLE",
            descriptor: "Ljava/lang/String;",
            access_flags: 0x0019,
            constant_string: Some("vlie"),
            ..Default::default()
        }],
        ..Default::default()
    });
    install_class_archive(&mut db, "meta-str", &[("api/Meta.class", &bin)]);
    let source = "enum Color { RED;\n\
                  /** {@value #RED} */ static final int FROM_ENUM = 1;\n\
                  }\n\
                  class UnknownChild extends MissingBase {\n\
                  /** {@value #maybeInherited} */ int silentOnUnknownSuper;\n\
                  }\n\
                  /** {@value} */ class InvalidBareOnClass {\n\
                  /** {@value api.Meta#TITLE} {@value %s api.Meta#TITLE} {@value \"0x%04x\" #NUM} {@value \"noPercent\" #NUM} */ static final int NUM = 7;\n\
                  }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, DocReferenceCheck.codes());
    let mut found = check(&db, file, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(
        kinds(&found),
        [
            K::DocValueTagInvalid,
            K::DocValueTagInvalid,
            K::DocValueTagInvalid,
        ]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["{", "{", "\"noPercent\""]
    );
}

#[test]
fn nested_classes_inside_anonymous_and_enum_constant_bodies_shadow_outer_constants() {
    let source = concat!(
        "class Base { static int A = 2; static final int B = 99; }\n",
        "class Outer {\n",
        "    static final int OUTER_CONST = 1;\n",
        "    static int OUTER_VAR = 3;\n",
        "    Object anon = new Object() {\n",
        "        static final int A = 1;\n",
        "        static int B = 2;\n",
        "        class NestedDeclares {\n",
        "            static int A = 3;\n",
        "            /** {@value #A} */ int badShadow;\n",
        "        }\n",
        "        class NestedInherits extends Base {\n",
        "            /** {@value #A} */ int okFromAnon;\n",
        "            /** {@value #B} */ int badFromAnon;\n",
        "        }\n",
        "        static class SameName {\n",
        "            static final int K = 1;\n",
        "            /** {@value #K} */ int okMemberSameName;\n",
        "        }\n",
        "        void methodWithLocal() {\n",
        "            class SameName {\n",
        "                static int K = 2;\n",
        "                /** {@value #K} */ int badLocalSameName;\n",
        "                class MemberOfLocal {\n",
        "                    static int OWN = 9;\n",
        "                    /** {@value #K} */ int badMemberOfLocal;\n",
        "                }\n",
        "            }\n",
        "        }\n",
        "    };\n",
        "    Object anonSuperVsOuter = new Base() {\n",
        "        /** {@value #OUTER_CONST} */ int okFromOuter;\n",
        "        /** {@value #OUTER_VAR} */ int badFromOuter;\n",
        "    };\n",
        "    enum E {\n",
        "        ITEM {\n",
        "            static final int A = 1;\n",
        "            class NestedInEnum {\n",
        "                static int A = 2;\n",
        "                /** {@value #A} */ int badEnumShadow;\n",
        "            }\n",
        "        };\n",
        "    }\n",
        "}\n",
    );
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public abstract class Enum<E> {}");
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DocValueTagInvalid]);
    let mut found = check(&db, file, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(kinds(&found), [K::DocValueTagInvalid; 4], "{found:?}");
    assert_eq!(
        found
            .iter()
            .map(|d| usize::from(d.range.start()))
            .collect::<Vec<_>>(),
        [
            source.find("{@value #A} */ int badShadow").unwrap(),
            source.find("{@value #B} */ int badFromAnon").unwrap(),
            source.find("{@value #OUTER_VAR}").unwrap(),
            source.find("{@value #A} */ int badEnumShadow").unwrap(),
        ]
    );
}
