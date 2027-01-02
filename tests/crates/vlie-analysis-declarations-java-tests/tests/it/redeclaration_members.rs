// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use crate::support::{assert_kinds, cases, diagnostic_text, run};
use vlie_analysis_declarations_java::redeclaration::*;
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_syntax_kind::SyntaxKind as S;
use vlie_test_mocks::TestDb;

#[test]
fn duplicate_record_components_report_synthesized_accessor_once_unless_suppressed() {
    let two = "record R(int x, int x) {}";
    let (mut db, file) = TestDb::single_java(two);
    db.seal_workspace();
    let found = run(&db, file, MemberRedeclarationCheck);
    assert_kinds(
        &found,
        &[K::DuplicateRecordComponent, K::DuplicateRecordComponent],
        two,
    );
    assert_eq!(diagnostic_text(two, &found[0]).trim(), "x");
    assert_eq!(diagnostic_text(two, &found[1]).trim(), "int");

    let three = "record R(String x, String x, String x) {}";
    db.set_file_text(file, three);
    let found_three = run(&db, file, MemberRedeclarationCheck);
    assert_kinds(&found_three, &[K::DuplicateRecordComponent; 3], three);
    assert_eq!(
        found_three
            .iter()
            .map(|d| diagnostic_text(three, d).trim())
            .collect::<Vec<_>>(),
        ["x", "x", "String"]
    );

    cases(
        MemberRedeclarationCheck,
        &[
            (
                "record R(int x, int x) { public int x() { return 0; } }",
                &[K::DuplicateRecordComponent],
            ),
            (
                "record R(int hashCode, int hashCode) {}",
                &[K::DuplicateRecordComponent],
            ),
        ],
    );
}

#[test]
fn nested_and_local_types_cannot_reuse_enclosing_type_name() {
    cases(
        MemberRedeclarationCheck,
        &[
            (
                "class Outer { class Outer {} }",
                &[K::TypeAlreadyDefinedInUnit],
            ),
            (
                "class Outer { interface Mid { record Outer() {} } }",
                &[K::TypeAlreadyDefinedInUnit],
            ),
            (
                "class Outer { void f() { class Outer {} } }",
                &[K::TypeAlreadyDefinedInUnit],
            ),
            (
                "record Outer(int x) { enum Outer { ONE } }",
                &[K::TypeAlreadyDefinedInUnit],
            ),
        ],
    );

    let related_src = "record Dup() {} enum Dup { ONE } @interface Dup {}";
    let (mut db, file) = TestDb::single_java(related_src);
    db.seal_workspace();
    let redecl = run(&db, file, RedeclarationCheck);
    assert_kinds(
        &redecl,
        &[K::TypeAlreadyDefinedInUnit, K::TypeAlreadyDefinedInUnit],
        related_src,
    );
    assert_eq!(redecl[0].related().len(), 1);
    assert_eq!(redecl[0].related()[0].message, "first declared here");
}

#[test]
fn local_variable_scopes_follow_for_try_resources_switch_lambda_and_unnamed_rules() {
    cases(
        MemberRedeclarationCheck,
        &[
            (
                "class C { void f() { for (int i = 0; i < 1; i++) { int i = 2; } } }",
                &[K::VariableAlreadyDefined],
            ),
            (
                "class C { void f() { for (int i = 0; i < 1; i++) {} int i = 2; } }",
                &[],
            ),
            (
                "class C { void f(int[] a) { for (int x : a) { int x = 1; } int x = 2; } }",
                &[K::VariableAlreadyDefined],
            ),
            (
                "class C { void f() { for (int x : java.util.stream.IntStream.of(1).map(x -> x).toArray()) {} } }",
                &[],
            ),
            (
                "class C { void f(int[] a) { int x = 0; for (int x : a) {} } }",
                &[K::VariableAlreadyDefined],
            ),
            (
                "class C { void f() { int a = java.util.stream.IntStream.of(1).map(b -> b).sum(), b = 1; } }",
                &[],
            ),
            (
                "class C { void f() { for (int i = java.util.stream.IntStream.of(1).map(i -> i).sum(); i < 1; i++) {} } }",
                &[K::VariableAlreadyDefined],
            ),
            (
                "class C { void f() { try (AutoCloseable r = null) { int r = 1; } catch (Exception e) {} } }",
                &[K::VariableAlreadyDefined],
            ),
            (
                "class C { void f() { try (AutoCloseable r = null) {} catch (Exception r) {} finally { int r = 2; } } }",
                &[],
            ),
            (
                "class C { void f(int n) { switch (n) { case 1: int v = 1; break; case 2: int v = 2; break; } } }",
                &[K::VariableAlreadyDefined],
            ),
            (
                "class C { void f() { int x = 1; int y = 2; java.util.function.IntUnaryOperator a = x -> x; java.util.function.IntUnaryOperator b = (int y) -> y; } }",
                &[K::VariableAlreadyDefined, K::VariableAlreadyDefined],
            ),
            (
                "class C { void f() { int _ = 1; int _ = 2; class Local { void g() { int x = 1; } } int x = 2; } }",
                &[],
            ),
            (
                "class C { { int a = 1; int a = 2; } int f, f; }",
                &[K::FieldAlreadyDefined, K::VariableAlreadyDefined],
            ),
            ("enum E { ALPHA; int ALPHA; }", &[K::FieldAlreadyDefined]),
            (
                "class C { void f(int[] a) { { int x = 1; } { int x = 2; } { int x = 3; } for (int x : java.util.stream.IntStream.of(1).map(x -> x).toArray()) {} { int x = 4; } } }",
                &[],
            ),
        ],
    );
}

#[test]
fn file_name_check_validates_compact_source_names_and_special_unit_stems() {
    for (path, source, expected) in [
        ("/w/GoodName.java", "void main() {}", &[][..]),
        (
            "/w/bad-name.java",
            "/* header */ void main() {}",
            &[K::BadSourceFileName][..],
        ),
        (
            "/w/class.java",
            "void main() {}",
            &[K::BadSourceFileName][..],
        ),
        ("/w/module-info.java", "module m {}", &[][..]),
        ("/w/package-info.java", "package p;", &[][..]),
        ("/w/not_java.txt", "public class Other {}", &[][..]),
        (
            "/w/Wrong.java",
            "public record Right(int x) {}",
            &[K::PublicTypeInWrongFile][..],
        ),
        (
            "/w/Wrong.java",
            "public interface Right {}",
            &[K::PublicTypeInWrongFile][..],
        ),
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at(path, source, vlie_salsa::Language::Java);
        db.seal_workspace();
        let found = run(&db, file, FileNameCheck);
        assert_kinds(&found, expected, source);
        if expected == [K::BadSourceFileName] {
            assert_eq!(diagnostic_text(source, &found[0]), "void");
        }
    }
}

#[test]
fn type_package_name_clash_and_cross_unit_duplicates_respect_source_path_and_modules() {
    let mut db = TestDb::new();
    let (type_file, _) = db.add_file_at(
        "/w/p/sub.java",
        "package p; public class sub {}",
        vlie_salsa::Language::Java,
    );
    let (pkg_file, _) = db.add_file_at(
        "/w/p/sub/Item.java",
        "package p.sub; public class Item {}",
        vlie_salsa::Language::Java,
    );
    let (sp_dup, sp_id) = db.add_file_at(
        "/sp/p/sub.java",
        "package p; public class sub {}",
        vlie_salsa::Language::Java,
    );
    let (_, _) = db.add_file_at(
        "/w/p/KotlinSame.kt",
        "package p\nclass sub",
        vlie_salsa::Language::Kotlin,
    );
    db.seal_workspace();
    let sp = vlie_salsa::SourcePaths::new(db.db(), BTreeMap::new(), None, BTreeSet::from([sp_id]));
    db.db_mut().set_source_paths(sp);

    assert_kinds(
        &run(&db, type_file, CrossUnitDuplicateCheck),
        &[K::TypePackageNameClash],
        "type clashes with subpackage",
    );
    assert_kinds(
        &run(&db, pkg_file, CrossUnitDuplicateCheck),
        &[K::TypePackageNameClash],
        "package clashes with type",
    );
    assert!(
        !run(&db, sp_dup, CrossUnitDuplicateCheck)
            .iter()
            .any(|d| d.kind == K::DuplicateClass)
    );

    // Distinct JPMS modules can each own a package-info.java for the same package name.
    let mut mod_db = TestDb::new();
    mod_db.add_file_at(
        "/w/m1/module-info.java",
        "module m.one {}",
        vlie_salsa::Language::Java,
    );
    let (p1, _) = mod_db.add_file_at(
        "/w/m1/q/package-info.java",
        "package q;",
        vlie_salsa::Language::Java,
    );
    mod_db.add_file_at(
        "/w/m2/module-info.java",
        "module m.two {}",
        vlie_salsa::Language::Java,
    );
    let (p2, _) = mod_db.add_file_at(
        "/w/m2/q/package-info.java",
        "package q;",
        vlie_salsa::Language::Java,
    );
    mod_db.seal_workspace();
    assert!(run(&mod_db, p1, CrossUnitDuplicateCheck).is_empty());
    assert!(run(&mod_db, p2, CrossUnitDuplicateCheck).is_empty());
}

#[test]
fn same_binary_name_distinguishes_nested_dollar_collisions_from_sibling_duplicates() {
    cases(
        SameBinaryNameCheck,
        &[
            ("class A {} class A {}", &[]),
            (
                "enum E { ONE; class B {} } class E$B {}",
                &[K::SameBinaryName],
            ),
            (
                "class A { class B { class C {} } } class A$B { class C {} }",
                &[K::SameBinaryName],
            ),
        ],
    );

    let sig_src = "class C { <A, B> void f(A x, B... y) {} <X, Y> void g(X a, Y[] b) {} }";
    let (mut db, file) = TestDb::single_java(sig_src);
    db.seal_workspace();
    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    let decl = root.children().find(|n| n.kind() == S::CLASS_DECL).unwrap();
    let methods: Vec<_> = decl
        .descendants()
        .filter(|n| n.kind() == S::METHOD_DECL)
        .collect();
    let s0 = written_signature(&methods[0], &cx).unwrap();
    let s1 = written_signature(&methods[1], &cx).unwrap();
    assert_eq!(s0, s1);
    let mut comparer = DeclarationSignatures::new(&cx, Some(decl));
    assert!(comparer.matches(&methods[0], &s0, &methods[1], &s1));
    assert_eq!(comparer.implicit_enum_conflict(&methods[0], "values"), None);
}
