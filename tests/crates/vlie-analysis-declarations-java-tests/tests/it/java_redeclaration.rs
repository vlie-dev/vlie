// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use vlie_analysis_declarations_java::redeclaration::CrossUnitDuplicateCheck;
use vlie_analysis_semantic_context::semantic::run_semantic_checks;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{Compilation, CompilationId, FileCompilations, ModuleAssignments};
use vlie_test_mocks::TestDb;

fn compilation(name: &str) -> CompilationId {
    CompilationId {
        module: ":app".into(),
        name: name.into(),
    }
}

fn duplicates(db: &TestDb, file: vlie_salsa::SourceFile) -> usize {
    run_semantic_checks(db.db(), file, &[Box::new(CrossUnitDuplicateCheck)])
        .iter()
        .filter(|d| d.kind == DiagnosticKind::DuplicateClass)
        .count()
}

fn duplicate_package_infos(db: &TestDb, file: vlie_salsa::SourceFile) -> usize {
    run_semantic_checks(db.db(), file, &[Box::new(CrossUnitDuplicateCheck)])
        .iter()
        .filter(|d| d.kind == DiagnosticKind::DuplicatePackageInfo)
        .count()
}

/// ADR-0437: javac compiles a module's `main` and `test` apart, so a
/// test class may share a main class's name, while two files of one
/// compilation still collide.
#[test]
fn duplicate_class_is_per_compilation() {
    let mut db = TestDb::new();
    let (main, main_id) = db.add_java("package p; public class Clock {}");
    let (test, test_id) = db.add_java("package p; public class Clock {}");
    let (second, second_id) = db.add_java("package q; public class Twin {}");
    let (third, third_id) = db.add_java("package q; public class Twin {}");
    db.seal_workspace();
    let by_file = BTreeMap::from([
        (main_id, compilation("main")),
        (test_id, compilation("test")),
        (second_id, compilation("main")),
        (third_id, compilation("main")),
    ]);
    let table = BTreeMap::from([
        (
            compilation("main"),
            Compilation {
                archives: None,
                depends_on: Vec::new(),
                platform: None,
                patches: Default::default(),
                ..Default::default()
            },
        ),
        (
            compilation("test"),
            Compilation {
                archives: None,
                depends_on: vec![compilation("main")],
                platform: None,
                patches: Default::default(),
                ..Default::default()
            },
        ),
    ]);
    let input = FileCompilations::new(db.db(), by_file, table);
    db.db_mut().set_file_compilations(input);

    assert_eq!(duplicates(&db, main), 0);
    assert_eq!(duplicates(&db, test), 0);
    // javac reports the copy it enters second, not the first.
    assert_eq!(duplicates(&db, second), 0);
    assert_eq!(duplicates(&db, third), 1);
}

/// A file in a recorded compilation never shares a javac run with a file
/// outside any recorded compilation, whether or not both share a build
/// module assignment, and regardless of workspace file order.
#[test]
fn duplicate_class_recorded_compilation_does_not_match_unrecorded() {
    for with_same_module in [false, true] {
        let mut db = TestDb::new();
        let (rec_first, rec_first_id) = db.add_file_at(
            "/w/a/p/A.java",
            "package p; public class A {}",
            vlie_salsa::Language::Java,
        );
        let (unrec_second, unrec_second_id) = db.add_file_at(
            "/w/b/p/A.java",
            "package p; public class A {}",
            vlie_salsa::Language::Java,
        );
        let (unrec_first, unrec_first_id) = db.add_file_at(
            "/w/c/p/B.java",
            "package p; public class B {}",
            vlie_salsa::Language::Java,
        );
        let (rec_second, rec_second_id) = db.add_file_at(
            "/w/d/p/B.java",
            "package p; public class B {}",
            vlie_salsa::Language::Java,
        );
        db.seal_workspace();

        let by_file = BTreeMap::from([
            (rec_first_id, compilation("main")),
            (rec_second_id, compilation("main")),
        ]);
        let table = BTreeMap::from([(compilation("main"), Compilation::default())]);
        let input = FileCompilations::new(db.db(), by_file, table);
        db.db_mut().set_file_compilations(input);

        if with_same_module {
            let modules = ModuleAssignments::new(
                db.db(),
                BTreeMap::from([
                    (rec_first_id, ":app".into()),
                    (unrec_second_id, ":app".into()),
                    (unrec_first_id, ":app".into()),
                    (rec_second_id, ":app".into()),
                ]),
                BTreeMap::new(),
            );
            db.db_mut().set_module_assignments(modules);
        }

        assert_eq!(
            duplicates(&db, rec_first),
            0,
            "with_same_module={with_same_module}"
        );
        assert_eq!(
            duplicates(&db, unrec_second),
            0,
            "with_same_module={with_same_module}"
        );
        assert_eq!(
            duplicates(&db, unrec_first),
            0,
            "with_same_module={with_same_module}"
        );
        assert_eq!(
            duplicates(&db, rec_second),
            0,
            "with_same_module={with_same_module}"
        );
    }
}

/// Two `package-info.java` files for one package report J05015 only when
/// both belong to the same compilation scope; a recorded compilation never
/// matches an unrecorded file.
#[test]
fn duplicate_package_info_recorded_compilation_does_not_match_unrecorded() {
    for with_same_module in [false, true] {
        let mut db = TestDb::new();
        let (rec_first, rec_first_id) = db.add_file_at(
            "/w/a/p/package-info.java",
            "package p;",
            vlie_salsa::Language::Java,
        );
        let (unrec_second, unrec_second_id) = db.add_file_at(
            "/w/b/p/package-info.java",
            "package p;",
            vlie_salsa::Language::Java,
        );
        let (unrec_first, unrec_first_id) = db.add_file_at(
            "/w/c/q/package-info.java",
            "package q;",
            vlie_salsa::Language::Java,
        );
        let (rec_second, rec_second_id) = db.add_file_at(
            "/w/d/q/package-info.java",
            "package q;",
            vlie_salsa::Language::Java,
        );
        let (same_first, same_first_id) = db.add_file_at(
            "/w/e/r/package-info.java",
            "package r;",
            vlie_salsa::Language::Java,
        );
        let (same_second, same_second_id) = db.add_file_at(
            "/w/f/r/package-info.java",
            "package r;",
            vlie_salsa::Language::Java,
        );
        db.seal_workspace();

        let by_file = BTreeMap::from([
            (rec_first_id, compilation("main")),
            (rec_second_id, compilation("main")),
            (same_first_id, compilation("main")),
            (same_second_id, compilation("main")),
        ]);
        let table = BTreeMap::from([(compilation("main"), Compilation::default())]);
        let input = FileCompilations::new(db.db(), by_file, table);
        db.db_mut().set_file_compilations(input);

        if with_same_module {
            let modules = ModuleAssignments::new(
                db.db(),
                BTreeMap::from([
                    (rec_first_id, ":app".into()),
                    (unrec_second_id, ":app".into()),
                    (unrec_first_id, ":app".into()),
                    (rec_second_id, ":app".into()),
                    (same_first_id, ":app".into()),
                    (same_second_id, ":app".into()),
                ]),
                BTreeMap::new(),
            );
            db.db_mut().set_module_assignments(modules);
        }

        assert_eq!(
            duplicate_package_infos(&db, rec_first),
            0,
            "with_same_module={with_same_module}"
        );
        assert_eq!(
            duplicate_package_infos(&db, unrec_second),
            0,
            "with_same_module={with_same_module}"
        );
        assert_eq!(
            duplicate_package_infos(&db, unrec_first),
            0,
            "with_same_module={with_same_module}"
        );
        assert_eq!(
            duplicate_package_infos(&db, rec_second),
            0,
            "with_same_module={with_same_module}"
        );
        assert_eq!(
            duplicate_package_infos(&db, same_first),
            0,
            "with_same_module={with_same_module}"
        );
        assert_eq!(
            duplicate_package_infos(&db, same_second),
            1,
            "with_same_module={with_same_module}"
        );
    }
}

#[test]
fn sibling_names_collide_and_unrelated_scopes_do_not() {
    use crate::support::cases;
    use vlie_analysis_declarations_java::redeclaration::RedeclarationCheck;
    use vlie_diagnostics::DiagnosticKind as K;
    cases(
        RedeclarationCheck,
        &[
            ("class A {} class A {}", &[K::TypeAlreadyDefinedInUnit]),
            (
                "class A { class B {} class B {} }",
                &[K::TypeAlreadyDefinedInUnit],
            ),
            ("class A { class B {} } class C { class B {} }", &[]),
            ("class A {} interface A {}", &[K::TypeAlreadyDefinedInUnit]),
            ("class A {} class B {}", &[]),
        ],
    );
}

#[test]
fn binary_names_include_enclosing_type_path() {
    use crate::support::cases;
    use vlie_analysis_declarations_java::redeclaration::SameBinaryNameCheck;
    use vlie_diagnostics::DiagnosticKind as K;
    cases(
        SameBinaryNameCheck,
        &[
            ("class A { class B {} } class A$B {}", &[K::SameBinaryName]),
            ("class A$B {} class A { class B {} }", &[K::SameBinaryName]),
            ("class A { class B {} } class C { class B {} }", &[]),
            ("class A { void f() { class B {} } } class A$B {}", &[]),
        ],
    );
}

#[test]
fn duplicate_members_use_signatures_and_declaration_scope() {
    use crate::support::cases;
    use vlie_analysis_declarations_java::redeclaration::MemberRedeclarationCheck;
    use vlie_diagnostics::DiagnosticKind as K;
    cases(
        MemberRedeclarationCheck,
        &[
            ("class A { int x; int x; }", &[K::FieldAlreadyDefined]),
            (
                "class A { void f(int a) {} void f(int b) {} }",
                &[K::MethodAlreadyDefined],
            ),
            ("class A { void f(int a) {} void f(long b) {} }", &[]),
            ("class A { int f; void f() {} }", &[]),
            (
                "class A { void f(int a, int a) {} }",
                &[K::VariableAlreadyDefined],
            ),
            ("class A<T, T> {}", &[K::TypeParameterAlreadyDefined]),
            (
                "class A<T extends U, U extends T> {}",
                &[K::CyclicInheritance],
            ),
            ("class A<T extends A<T>> {}", &[]),
        ],
    );
}

#[test]
fn only_public_top_level_types_require_matching_file_names() {
    use crate::support::{assert_kinds, run};
    use vlie_analysis_declarations_java::redeclaration::FileNameCheck;
    use vlie_diagnostics::DiagnosticKind as K;
    for (path, source, expected) in [
        ("/w/A.java", "public class A {}", &[][..]),
        (
            "/w/B.java",
            "public class A {}",
            &[K::PublicTypeInWrongFile][..],
        ),
        ("/w/B.java", "class A {}", &[][..]),
        ("/w/A.java", "class A { public class B {} }", &[][..]),
        ("/w/package-info.java", "@Deprecated package p;", &[][..]),
        (
            "/w/A.java",
            "@Deprecated package p;",
            &[K::PackageAnnotationOutsidePackageInfo][..],
        ),
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at(path, source, vlie_salsa::Language::Java);
        db.seal_workspace();
        assert_kinds(&run(&db, file, FileNameCheck), expected, source);
    }
}

#[test]
fn written_signatures_normalize_type_parameter_names_and_varargs() {
    use crate::support::cases;
    use vlie_analysis_declarations_java::redeclaration::MemberRedeclarationCheck;
    use vlie_diagnostics::DiagnosticKind as K;
    cases(
        MemberRedeclarationCheck,
        &[
            (
                "class A { <T> void f(T... a) {} <U> void f(U[] b) {} void f(int n) {} }",
                &[K::ArrayAndVarargs],
            ),
            (
                "class A { <T> void f(T[] a) {} <U> void f(U[] b) {} }",
                &[K::MethodAlreadyDefined],
            ),
            (
                "class A { <T,U> void f(T a, U b) {} <X,Y> void f(Y a, X b) {} }",
                &[],
            ),
            ("record R(int value) { R {} void R() {} }", &[]),
        ],
    );
}

#[test]
fn explicit_receivers_are_excluded_from_duplicate_signatures() {
    use crate::support::cases;
    use vlie_analysis_declarations_java::redeclaration::MemberRedeclarationCheck;
    use vlie_diagnostics::DiagnosticKind as K;
    cases(
        MemberRedeclarationCheck,
        &[
            (
                "class C { void f(C this,int n) {} void f(int n) {} }",
                &[K::MethodAlreadyDefined],
            ),
            (
                "class C { void f() {} void f(C this) {} }",
                &[K::MethodAlreadyDefined],
            ),
            (
                "class C { void f(C this,int n) {} void f(C this,long n) {} }",
                &[],
            ),
            (
                "class C { class Inner { Inner(C C.this, int n) {} Inner(int n) {} } }",
                &[K::MethodAlreadyDefined],
            ),
            (
                "class C { void f(C this,int... n) {} void f(int[] n) {} }",
                &[K::ArrayAndVarargs],
            ),
        ],
    );
}

#[test]
fn type_annotations_do_not_distinguish_method_signatures() {
    use crate::support::cases;
    use vlie_analysis_declarations_java::redeclaration::MemberRedeclarationCheck;
    use vlie_diagnostics::DiagnosticKind as K;
    cases(
        MemberRedeclarationCheck,
        &[
            (
                "@interface A {} class C { void f(int @A [] values) {} void f(int[] values) {} }",
                &[K::MethodAlreadyDefined],
            ),
            (
                "@interface A {} class C { <@A T> void f(T value) {} <U> void f(U value) {} }",
                &[K::MethodAlreadyDefined],
            ),
            (
                "@interface A {} class Box<T> {} class C { void f(Box<@A C> values) {} void f(Box<C> values) {} }",
                &[K::MethodAlreadyDefined],
            ),
            (
                "@interface A {} class C { void f(int @A ... values) {} void f(int[] values) {} }",
                &[K::ArrayAndVarargs],
            ),
            (
                "@interface A {} class C { void f(int values @A []) {} void f(int[] values) {} }",
                &[K::MethodAlreadyDefined],
            ),
            (
                "@interface A {} interface I {} class C { <T extends @A I> void f(T value) {} <U extends I> void f(U value) {} }",
                &[K::MethodAlreadyDefined],
            ),
        ],
    );
}

#[test]
fn renaming_type_parameters_preserves_qualified_member_names() {
    use crate::support::cases;
    use vlie_analysis_declarations_java::redeclaration::MemberRedeclarationCheck;
    use vlie_diagnostics::DiagnosticKind as K;
    cases(
        MemberRedeclarationCheck,
        &[
            (
                "class Outer { static class T {} static class U {} } class C { <T> void f(Outer.T a) {} <U> void f(Outer.U b) {} }",
                &[],
            ),
            (
                "class Outer { static class T {} } class C { <T> void f(Outer.T a) {} <U> void f(Outer.T b) {} }",
                &[K::MethodAlreadyDefined],
            ),
            (
                "class Outer { static class Item {} } class C { <T extends Outer> void f(T.Item a) {} <U extends Outer> void f(U.Item b) {} }",
                &[K::MethodAlreadyDefined],
            ),
        ],
    );
}

#[test]
fn method_type_parameter_bounds_are_compared_independently_of_order() {
    use crate::support::cases;
    use vlie_analysis_declarations_java::redeclaration::MemberRedeclarationCheck;
    use vlie_diagnostics::DiagnosticKind as K;
    cases(
        MemberRedeclarationCheck,
        &[
            (
                "interface A {} interface B {} class C { <T extends A & B> void f(T a) {} <U extends B & A> void f(U b) {} }",
                &[K::MethodAlreadyDefined],
            ),
            (
                "interface A {} interface B {} class C { <T extends A> void f(T a) {} <U extends B> void f(U b) {} }",
                &[],
            ),
            (
                "class Box<T> {} class C { <T,U extends Box<T>> void f(U a) {} <X,Y extends Box<X>> void f(Y b) {} }",
                &[K::MethodAlreadyDefined],
            ),
        ],
    );
}

#[test]
fn explicit_object_bounds_match_implicit_bounds_by_resolved_identity() {
    use crate::support::{assert_kinds, run};
    use vlie_analysis_declarations_java::redeclaration::MemberRedeclarationCheck;
    use vlie_diagnostics::DiagnosticKind as K;
    let mut db = TestDb::new();
    db.add_file_at(
        "java/lang/Object.java",
        "package java.lang; public class Object {}",
        vlie_salsa::Language::Java,
    );
    let source = "class C { <T> void f(T a) {} <U extends Object> void f(U b) {} <V extends java.lang.Object> void f(V c) {} }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    assert_kinds(
        &run(&db, file, MemberRedeclarationCheck),
        &[K::MethodAlreadyDefined, K::MethodAlreadyDefined],
        source,
    );
    let shadowed =
        "class Object {} class C { <T> void f(T a) {} <U extends Object> void f(U b) {} }";
    db.set_file_text(file, shadowed);
    assert_kinds(&run(&db, file, MemberRedeclarationCheck), &[], shadowed);
}

#[test]
fn duplicate_signatures_compare_resolved_class_identity_for_types_and_bounds() {
    use crate::support::{assert_kinds, run};
    use vlie_analysis_declarations_java::redeclaration::MemberRedeclarationCheck;
    use vlie_diagnostics::DiagnosticKind as K;
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class String {}");
    db.add_java("package java.lang; public interface Comparable<T> {}");
    db.add_java("package p; public class Value {}");
    let source = "import p.Value; class Box<T>{} class C { static class Item{} void f(Item a){} void f(C.Item b){} void g(Value a){} void g(p.Value b){} <T extends Comparable<T>> void h(T a){} <U extends java.lang.Comparable<U>> void h(U b){} void w(Box<?> a){} void w(Box<? extends Object> b){} void q(String... a){} void q(java.lang.String[] b){} C(String a){} C(java.lang.String b){} }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = run(&db, file, MemberRedeclarationCheck);
    assert_kinds(
        &found,
        &[
            K::MethodAlreadyDefined,
            K::MethodAlreadyDefined,
            K::MethodAlreadyDefined,
            K::MethodAlreadyDefined,
            K::ArrayAndVarargs,
            K::MethodAlreadyDefined,
        ],
        source,
    );
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["f", "g", "h", "w", "q", "C"]
    );
}

#[test]
fn resolved_duplicate_signatures_in_local_and_anonymous_classes_use_actual_member_indices() {
    use crate::support::{assert_kinds, run};
    use vlie_analysis_declarations_java::redeclaration::MemberRedeclarationCheck;
    use vlie_diagnostics::DiagnosticKind as K;
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    let source = "class C { void test(){ class Local { int field; Local(String a){} Local(java.lang.String b){} void f(String a){} void f(java.lang.String b){} } Object o=new Object(){ int field; void f(String a){} void f(java.lang.String b){} }; } }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = run(&db, file, MemberRedeclarationCheck);
    assert_kinds(&found, &[K::MethodAlreadyDefined; 3], source);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["Local", "f", "f"]
    );
}

#[test]
fn resolved_duplicate_signatures_revalidate_when_an_imported_type_changes() {
    use crate::support::{assert_kinds, run};
    use vlie_analysis_declarations_java::redeclaration::MemberRedeclarationCheck;
    use vlie_diagnostics::DiagnosticKind as K;
    let mut db = TestDb::new();
    db.add_java("package p; public class Item {}");
    db.add_java("package q; public class Item {}");
    let source = "import p.Item; class C { void f(Item a){} void f(p.Item b){} void unequal(q.Item x){} void unequal(p.Item y){} }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    assert_kinds(
        &run(&db, file, MemberRedeclarationCheck),
        &[K::MethodAlreadyDefined],
        source,
    );
    let changed = source.replace("import p.Item;", "import q.Item;");
    db.set_file_text(file, &changed);
    assert!(run(&db, file, MemberRedeclarationCheck).is_empty());
}

#[test]
fn enum_implicit_methods_compare_parameter_identity_and_ignore_unused_type_parameters() {
    use crate::support::{assert_kinds, run};
    use vlie_analysis_declarations_java::redeclaration::MemberRedeclarationCheck;
    use vlie_diagnostics::DiagnosticKind as K;
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public final class String {}");
    db.add_java("package java.lang; public abstract class Enum<E> {}");
    let source = "enum E { ONE; static class String {} static E valueOf(String x){return ONE;} static <T> E valueOf(java.lang.String x){return ONE;} static <T> E[] values(){return null;} } class C {void m(){enum L { ONE; static <T> L valueOf(java.lang.String x){return ONE;} static <T> L[] values(){return null;} }}}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = run(&db, file, MemberRedeclarationCheck);
    assert_kinds(&found, &[K::MethodAlreadyDefined; 4], source);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["valueOf", "values", "valueOf", "values"]
    );
}

#[test]
fn enum_implicit_value_of_revalidates_when_a_shadowing_import_is_removed() {
    use crate::support::{assert_kinds, run};
    use vlie_analysis_declarations_java::redeclaration::MemberRedeclarationCheck;
    use vlie_diagnostics::DiagnosticKind as K;
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    db.add_java("package p; public class String {}");
    let source = "import p.String; enum E { ONE; static E valueOf(String x){return ONE;} }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    assert!(run(&db, file, MemberRedeclarationCheck).is_empty());
    let changed = source.replace("import p.String; ", "");
    db.set_file_text(file, &changed);
    assert_kinds(
        &run(&db, file, MemberRedeclarationCheck),
        &[K::MethodAlreadyDefined],
        &changed,
    );
    db.set_file_text(file, source);
    assert!(run(&db, file, MemberRedeclarationCheck).is_empty());
}

#[test]
fn enum_implicit_value_of_uses_platform_string_when_written_qualifier_is_shadowed() {
    use crate::support::run;
    use vlie_analysis_declarations_java::redeclaration::MemberRedeclarationCheck;
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    let source = "enum E { ONE; static class java { static class lang { static class String {} } } static E valueOf(java.lang.String x){return ONE;} }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    assert!(run(&db, file, MemberRedeclarationCheck).is_empty());
}
