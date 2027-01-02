// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_documentation_java::doc_comment::DocReferenceCheck;
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_salsa::Language;
use vlie_test_mocks::TestDb;

use super::{at, check, enable, findings, fixture, kinds, throwable_fixture};

#[test]
fn value_and_type_parameters_are_checked_in_the_documented_declaration() {
    for (tag, declaration, expected) in [
        ("@param <T> Type", "interface A<T> {}", None),
        (
            "@param <U> Typo",
            "interface A<T> {}",
            Some(K::DocParamNamesNoParameter),
        ),
        ("@param v Value", "class A {}", Some(K::DocParamInvalid)),
        ("@param x Value", "record A(int x) {}", None),
        (
            "@param y Typo",
            "record A(int x) {}",
            Some(K::DocParamNamesNoParameter),
        ),
        ("@param <T> Type", "enum A { X }", Some(K::DocParamInvalid)),
        (
            "@param v Value",
            "@interface A {}",
            Some(K::DocParamInvalid),
        ),
    ] {
        let source = format!("/** A.\n * {tag}\n */ {declaration}");
        assert_eq!(
            kinds(&findings(&source, DocReferenceCheck)),
            expected.into_iter().collect::<Vec<_>>(),
            "{source}"
        );
    }
}

#[test]
fn executable_and_compact_record_params_use_their_own_scope() {
    let source = "class A<T> {\n\
                  /** Method.\n * @param <T> No method type T\n * @param x Good\n * @param y Typo\n */ void f(int x) {}\n\
                  /** Constructor.\n * @param z Good\n */ A(int z) {}\n\
                  record R(int x) { /** Constructor.\n * @param x Good\n * @param z Typo\n */ R {} } }";
    let found = findings(source, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::DocParamNamesNoParameter; 3]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["T", "y", "z"]
    );
}

#[test]
fn return_tags_are_permitted_on_value_returning_methods_only() {
    for (declaration, expected) in [
        ("int f() { return 1; }", false),
        ("int[] f() { return null; }", false),
        ("void f() {}", true),
        ("A() {}", true),
        ("int field;", true),
        ("class Inner {}", true),
    ] {
        for doc in ["/** @return Something. */", "/** {@return Something.} */"] {
            let source = format!("class A {{ {doc} {declaration} }}");
            let found = findings(&source, DocReferenceCheck);
            assert_eq!(
                kinds(&found),
                if expected {
                    vec![K::DocReturnInvalid]
                } else {
                    vec![]
                },
                "{source}"
            );
            if expected {
                assert_eq!(
                    at(&source, &found[0]),
                    if doc.contains("{@return") { "{" } else { "@" }
                );
            }
        }
    }
}

#[test]
fn checked_throws_tags_need_a_compatible_declared_exception() {
    for (tagged, declared, expected) in [
        ("java.io.IOException", "", true),
        ("java.io.IOException", "throws Exception", false),
        ("Exception", "throws java.io.IOException", true),
        ("java.io.IOException", "throws java.io.IOException", false),
        ("RuntimeException", "", false),
        ("Error", "", false),
        ("Exception", "throws Unknown", false),
    ] {
        let source = format!(
            "class A {{ /** Method.\n * @throws {tagged} Why\n */ void f() {declared} {{}} }}"
        );
        let (db, file) = throwable_fixture(&source);
        let found = check(&db, file, DocReferenceCheck);
        assert_eq!(
            kinds(&found),
            if expected {
                vec![K::ThrowsTagForUndeclaredException]
            } else {
                vec![]
            },
            "{source}"
        );
        if expected {
            assert_eq!(at(&source, &found[0]), tagged);
        }
    }
}

#[test]
fn throws_tag_requires_an_executable_and_a_throwable_type() {
    for source in [
        "/** A.\n * @throws Exception Invalid\n */ class A {}",
        "class A { /** M.\n * @throws Object Invalid\n */ void m() {} }",
        "class A { /** M.\n * @throws int Invalid\n */ void m() {} }",
    ] {
        let (db, file) = throwable_fixture(source);
        let found = check(&db, file, DocReferenceCheck);
        assert_eq!(kinds(&found), [K::DocThrowsInvalid], "{source}");
        assert_eq!(at(source, &found[0]), "@");
    }
}

#[test]
fn doc_throws_type_variables_require_the_same_declared_variable_or_its_supertype() {
    for (declared, expected) in [
        ("", true),
        ("throws T", false),
        ("throws Exception", false),
        ("throws X", true),
    ] {
        let source = format!(
            "class A {{ /** M.\n * @throws T Why\n */ <T extends U,U extends Exception,X extends Exception> void f() {declared} {{}} }}"
        );
        let (db, file) = throwable_fixture(&source);
        let found = check(&db, file, DocReferenceCheck);
        assert_eq!(
            kinds(&found),
            if expected {
                vec![K::ThrowsTagForUndeclaredException]
            } else {
                vec![]
            },
            "{source}"
        );
        if expected {
            assert_eq!(at(&source, &found[0]), "T");
            assert_eq!(found[0].args[0], "T");
        }
    }
    let source =
        "class A { /** M.\n * @throws T Why\n */ <T extends RuntimeException> void f() {} }";
    let (db, file) = throwable_fixture(source);
    assert!(check(&db, file, DocReferenceCheck).is_empty());
}

#[test]
fn unresolved_throws_reference_reports_at_the_tag_instead_of_the_unknown_type() {
    let source = "interface A { /** M.\n * @throws Z Missing\n */ void f(); }";
    let found = findings(source, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::UnresolvedDocReference]);
    assert_eq!(at(source, &found[0]), "@");
}

#[test]
fn throws_tags_follow_type_variable_bounds_by_declaration_identity() {
    let source = "class A<T extends U,U extends Exception,X extends Exception> { /** Same.\n * @throws T Why\n */ void same() throws T {} /** Bound.\n * @throws T Why\n */ void bound() throws U {} /** Other.\n * @throws T Why\n */ void other() throws X {} /** Method.\n * @throws V Why\n */ <V extends W,W extends Exception> void methodBound() throws W {} /** Shadowed.\n * @throws T Why\n */ <U extends Exception> void shadowed() throws U {} }";
    let (db, file) = throwable_fixture(source);
    let mut found = check(&db, file, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(kinds(&found), [K::ThrowsTagForUndeclaredException; 2]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["T", "T"]
    );
    let expected = [
        source.find("/** Other.").unwrap(),
        source.find("/** Shadowed.").unwrap(),
    ];
    for (diagnostic, offset) in found.iter().zip(expected) {
        assert_eq!(
            usize::from(diagnostic.range.start()),
            offset + source[offset..].find("@throws T").unwrap() + "@throws ".len()
        );
    }
}

#[test]
fn doc_throws_alias_tag_reports_each_uncovered_checked_exception_at_its_reference() {
    let source = "class A { /** Method.\n * @exception java.io.IOException First\n * @throws Exception Second\n * @exception RuntimeException Unchecked\n * @throws java.io.IOException Duplicate\n */ void run() throws java.io.IOException {} }";
    let (db, file) = throwable_fixture(source);
    let found = check(&db, file, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::ThrowsTagForUndeclaredException]);
    assert_eq!(at(source, &found[0]), "Exception");
    assert_eq!(found[0].args[0], "java.lang.Exception");
}

#[test]
fn return_tags_on_annotated_void_methods_use_the_declared_result_type() {
    let source = "import java.lang.annotation.*; @Target(ElementType.METHOD) @interface Mark {} class A { /** @return Nothing. */ <T> @Mark void marked() {} /** @return Value. */ <T> @Mark T typed() { return null; } /** {@return Nothing.} */ <T> @Mark void inline() {} }";
    let (mut db, file) = fixture(source);
    enable(&mut db, &[K::DocReturnInvalid]);
    let found = check(&db, file, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::DocReturnInvalid; 2]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["@", "{"]
    );
    assert_eq!(
        found
            .iter()
            .map(|d| usize::from(d.range.start()))
            .collect::<Vec<_>>(),
        [
            source.find("@return Nothing").unwrap(),
            source.find("{@return Nothing").unwrap()
        ]
    );
}

#[test]
fn unresolved_throws_clause_becomes_a_covered_or_uncovered_exception_after_import_edits() {
    let source = "class A { /** Method.\n * @throws java.io.IOException Why\n */ void run() throws Imported {} }";
    let (mut db, file) = throwable_fixture(source);
    assert!(check(&db, file, DocReferenceCheck).is_empty());
    let (imported, _) = db.add_java("class Imported extends RuntimeException {}");
    db.seal_workspace();
    let found = check(&db, file, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::ThrowsTagForUndeclaredException]);
    assert_eq!(at(source, &found[0]), "java.io.IOException");
    let covered =
        "class A { /** Method.\n * @throws Imported Why\n */ void run() throws Exception {} }";
    db.set_file_text(imported, "class Imported extends java.io.IOException {}");
    db.set_file_text(file, covered);
    assert!(check(&db, file, DocReferenceCheck).is_empty());
}

#[test]
fn package_documentation_cannot_document_a_value_parameter_or_return_value() {
    let source = "/** Package.\n * @param x Invalid\n * @return Invalid\n */ package p;";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("p/package-info.java", source, Language::Java);
    db.seal_workspace();
    enable(&mut db, &[K::DocParamInvalid, K::DocReturnInvalid]);
    let found = check(&db, file, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::DocParamInvalid, K::DocReturnInvalid]);
    assert_eq!(
        found
            .iter()
            .map(|d| usize::from(d.range.start()))
            .collect::<Vec<_>>(),
        [
            source.find("@param").unwrap(),
            source.find("@return").unwrap()
        ]
    );
}

#[test]
fn receiver_parameter_names_are_not_documentable_value_parameters() {
    let source = "class A { /** Method.\n * @param this receiver\n * @param x value\n */ void f(A this, int x) {} }";
    let found = findings(source, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::DocParamNamesNoParameter]);
    assert_eq!(at(source, &found[0]), "this");
}

#[test]
fn generic_constructor_parameters_are_documented_in_the_constructor_scope() {
    let source = "class C<T> { /** Constructor.\n * @param <U> Own type.\n * @param <T> Class type.\n * @param item Argument.\n * @param absent Typo.\n */ <U> C(U item) {} }";
    let found = findings(source, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::DocParamNamesNoParameter; 2]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["T", "absent"]
    );
}

#[test]
fn documentation_throws_revalidates_as_tagged_exception_hierarchy_changes() {
    let source =
        "class C { /** Method.\n * @throws Custom Why\n */ void run() throws Exception {} }";
    let (mut db, file) = throwable_fixture(source);
    let (custom, _) = db.add_java("class Custom extends Exception {}");
    db.seal_workspace();
    assert!(check(&db, file, DocReferenceCheck).is_empty());
    db.set_file_text(custom, "class Custom extends Throwable {}");
    let found = check(&db, file, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::ThrowsTagForUndeclaredException]);
    assert_eq!(at(source, &found[0]), "Custom");
    db.set_file_text(custom, "class Custom extends RuntimeException {}");
    assert!(check(&db, file, DocReferenceCheck).is_empty());
}

#[test]
fn param_and_return_tags_cover_nongeneric_owners_annotation_elements_modules_and_nested_records() {
    let mut db = TestDb::new();
    let (mod_file, _) = db.add_file_at(
        "module-info.java",
        "/** Module.\n * @param x nope\n * @return nope\n */ module sample.m {}",
        Language::Java,
    );
    let source = "/** Non-generic class.\n * @param <T> missing\n */ class Box {\n\
                  /** Ctor.\n * @param <U> missing\n */ Box() {}\n\
                  /** Method.\n * @param <V> missing\n * @param a ok\n * @param a duplicate\n */ void run(int a) {}\n\
                  /** Field.\n * @param f invalid\n */ int field;\n\
                  }\n\
                  /** Record.\n * @param <W> missing\n * @return invalid\n */ record Pair(int x) {\n\
                  /** Nested record.\n * @param y own\n */ record Nested(int y) { /** Compact.\n * @param x outer_not_in_scope\n * @param y own\n */ Nested {} }\n\
                  }\n\
                  /** Enum.\n * @return invalid\n */ enum Mode { /** Constant.\n * @param c invalid\n * @return invalid\n */ FAST }\n\
                  /** Annotation. */ @interface Config {\n\
                  /** Element.\n * @return setting\n * @param p unknown\n */ int timeout();\n\
                  }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, DocReferenceCheck.codes());

    assert_eq!(
        kinds(&check(&db, mod_file, DocReferenceCheck)),
        [K::DocParamInvalid, K::DocReturnInvalid]
    );

    let mut found = check(&db, file, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(
        kinds(&found),
        [
            K::DocParamNamesNoParameter,
            K::DocParamNamesNoParameter,
            K::DocParamNamesNoParameter,
            K::DocParamInvalid,
            K::DocParamNamesNoParameter,
            K::DocReturnInvalid,
            K::DocParamNamesNoParameter,
            K::DocReturnInvalid,
            K::DocParamInvalid,
            K::DocReturnInvalid,
            K::DocParamNamesNoParameter,
        ]
    );
}

#[test]
fn throws_tags_stay_silent_when_throwable_bounds_imports_or_exception_supertypes_are_incomplete() {
    let mut no_throwable = TestDb::new();
    let (f_no_thr, _) =
        no_throwable.add_java("class Custom {} class A { /** @throws Custom why */ void m() {} }");
    no_throwable.seal_workspace();
    enable(&mut no_throwable, DocReferenceCheck.codes());
    assert!(check(&no_throwable, f_no_thr, DocReferenceCheck).is_empty());

    let source = "class Partial extends UnknownParent {}\n\
                  class Holder {\n\
                      /** @throws Partial incompleteHierarchy */ void a() {}\n\
                      /** @throws T unresolvedBound */ <T extends MissingBound> void b() {}\n\
                      /** @throws A cyclicBound */ <A extends B, B extends A> void c() {}\n\
                  }";
    let (mut db, file) = throwable_fixture(source);
    enable(&mut db, DocReferenceCheck.codes());
    assert!(check(&db, file, DocReferenceCheck).is_empty());

    let (failed_imp, _) = db.add_java(
        "import broken.Pkg; class WithBrokenImport { /** @throws MissingEx why */ void m() {} }",
    );
    db.seal_workspace();
    assert!(check(&db, failed_imp, DocReferenceCheck).is_empty());
}

#[test]
fn throws_tags_cover_packages_unbound_variables_constructors_qualified_bounds_and_non_executables()
{
    let source = "class Outer {\n\
                  static class Checked extends Exception {}\n\
                  static class SubChecked extends Checked {}\n\
                  /** Ctor.\n * @throws SubChecked coveredBySuper\n * @throws Exception widerThanDeclared\n */ Outer() throws Checked {}\n\
                  /** Package target.\n * @throws java.lang pkg\n */ void pkgTarget() {}\n\
                  /** Unbound type variable.\n * @throws T notThrowable\n */ <T> void unbound() {}\n\
                  /** Concrete against thrown type variable.\n * @throws SubChecked notAssignableToT\n */ <T extends SubChecked> void concreteVsVar() throws T {}\n\
                  /** Qualified bound variable.\n * @throws S notAssignableToOtherVar\n */ <S extends Outer.Checked, U extends Exception> void qualifiedBound() throws U {}\n\
                  /** Missing module in throws.\n * @throws absent.mod/java.io.IOException missingMod\n */ void missingModule() {}\n\
                  /** Field throws.\n * @throws Exception invalidOwner\n */ int count;\n\
                  }";
    let (mut db, file) = throwable_fixture(source);
    enable(&mut db, DocReferenceCheck.codes());
    let mut found = check(&db, file, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(
        kinds(&found),
        [
            K::ThrowsTagForUndeclaredException,
            K::DocThrowsInvalid,
            K::DocThrowsInvalid,
            K::ThrowsTagForUndeclaredException,
            K::ThrowsTagForUndeclaredException,
            K::UnresolvedDocReference,
            K::DocThrowsInvalid,
        ]
    );
    assert_eq!(found[0].args[0], "java.lang.Exception");
    assert_eq!(found[3].args[0], "Outer.SubChecked");
    assert_eq!(found[4].args[0], "S");
    assert_eq!(at(source, &found[5]), "@");
}
