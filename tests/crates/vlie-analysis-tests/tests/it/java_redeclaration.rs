// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use vlie_analysis_declarations_java::redeclaration::CrossUnitDuplicateCheck;
use vlie_analysis_semantic_context::semantic::run_semantic_checks;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{Compilation, CompilationId, FileCompilations, ModuleAssignments, TestDb};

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
fn dollar_pattern_variable_redeclarations_are_checked() {
    let source = "class C {
        boolean afterLocal(Object value) {
            String $x = \"\";
            return value instanceof String $x;
        }
        boolean twoPatterns(Object a, Object b) {
            return a instanceof String $x && b instanceof String $x;
        }
        boolean siblingBlocks(Object a, Object b) {
            if (a instanceof String $x) {}
            return b instanceof String $x;
        }
    }";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    let diagnostics = vlie_analysis::hir_diagnostics(db.db(), file);
    let mut found: Vec<_> = diagnostics
        .iter()
        .filter(|diagnostic| {
            matches!(
                diagnostic.kind,
                DiagnosticKind::VariableAlreadyDefined | DiagnosticKind::DuplicatePatternVariable
            )
        })
        .collect();
    found.sort_by_key(|diagnostic| diagnostic.range.start());
    let [local, pattern] = found.as_slice() else {
        panic!("expected exactly the two overlapping redeclarations, got {found:?}");
    };
    assert_eq!(local.kind, DiagnosticKind::VariableAlreadyDefined);
    assert_eq!(pattern.kind, DiagnosticKind::DuplicatePatternVariable);
    for diagnostic in found {
        let start = u32::from(diagnostic.range.start()) as usize;
        let end = u32::from(diagnostic.range.end()) as usize;
        assert_eq!(&source[start..end], "$x");
    }
}
