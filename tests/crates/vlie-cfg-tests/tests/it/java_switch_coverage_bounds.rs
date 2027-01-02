// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for bounded Java pattern coverage and reader-view class identity.

use std::fmt::Write as _;

use vlie_gold::{GoldWriter, hir::collect_java_functions};
use vlie_salsa::FqName;

use vlie_cfg_queries::exhaustiveness::java::{Cell, Column, Coverage, CoverageBudget, Matrix};
use vlie_core::Language;
use vlie_hir_queries::{Expr, MatchArm};
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{Nullability, Type, TypeKind};

/// Each row constrains one pair of components. The first pair's four
/// combinations establish exhaustiveness, but until its first component
/// is visited the other pairs produce distinct residual pattern sets.
fn wide_record(pairs: usize) -> String {
    let components = (0..2 * pairs)
        .map(|index| format!("S c{index}"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut source = format!(
        "sealed interface S permits A, B {{}}\n\
         final class A implements S {{}}\n\
         final class B implements S {{}}\n\
         record Wide({components}) {{}}\n\
         class T {{ int f(Wide value) {{ return switch (value) {{\n"
    );
    for pair in 0..pairs {
        let combinations = if pair == 0 {
            &[
                ("A _", "A _"),
                ("A _", "B _"),
                ("B _", "A _"),
                ("B _", "B _"),
            ][..]
        } else {
            &[("A _", "A _"), ("B _", "B _")][..]
        };
        for &(left, right) in combinations {
            let mut fields = vec!["_"; 2 * pairs];
            fields[pair] = left;
            fields[pairs + pair] = right;
            writeln!(source, "case Wide({}) -> 1;", fields.join(", ")).unwrap();
        }
    }
    source.push_str("}; } }");
    source
}

fn with_switch(
    source: &str,
    test: impl for<'db> FnOnce(&Coverage<'_, 'db>, Type<'db>, &[MatchArm<'db>], &'db GoldWriter),
) {
    let fixture = GoldWriter::new(source, "T.java", Language::Java);
    let db = fixture.test_db().db();
    let file = fixture.primary_file();
    let funcs = collect_java_functions(fixture.test_db(), file);
    let (_, func) = funcs
        .iter()
        .find(|(label, _)| label.ends_with(".f"))
        .unwrap();
    let body = vlie_hir_queries::function_body(db, *func);
    let infer = vlie_inference_bodies::inference(db, *func);
    let (selector, arms) = body
        .body
        .exprs
        .iter()
        .find_map(|(_, expr)| match expr {
            Expr::Match {
                scrutinee, arms, ..
            } => Some((*scrutinee, arms.as_ref())),
            _ => None,
        })
        .unwrap();
    let fim = vlie_declaration_resolution::import_map::file_import_map(db, file);
    let coverage = Coverage::with_body(db, *func, &fim, &body, &infer, file.file_id(db));
    test(
        &coverage,
        infer.expr_types.get(selector).unwrap(),
        arms,
        &fixture,
    );
}

#[test]
fn wide_record_product_exhausts_coverage_budget() {
    for (pairs, expected) in [(2, Some(true)), (20, None)] {
        with_switch(&wide_record(pairs), |coverage, selector, arms, _| {
            let selector = coverage.column_type(selector).unwrap();
            let rows = coverage.pattern_rows(selector, arms).unwrap();
            let mut budget = CoverageBudget::new();
            let result = coverage.covers_matrix(
                Matrix {
                    columns: vec![Column::new(selector)],
                    rows,
                },
                &mut budget,
            );
            assert_eq!(result, expected, "{pairs} pairs");
            assert_eq!(budget.exhausted(), expected.is_none());
        });
    }
}

#[test]
fn mixed_enum_labels_share_the_readers_class_identity() {
    let source = r#"//! test-modules: :app
// ===== file: stub/java/time/DayOfWeek.java =====
// MODULE: :stub ->
package java.time;
public enum DayOfWeek { MONDAY, TUESDAY, WEDNESDAY, THURSDAY, FRIDAY, SATURDAY, SUNDAY }
// ===== file: app/T.java =====
// MODULE: :app -> :stub
import java.time.DayOfWeek;
class T {
int f(DayOfWeek day) {
    return switch (day) {
        case MONDAY, DayOfWeek.TUESDAY, WEDNESDAY, THURSDAY,
             FRIDAY, SATURDAY, SUNDAY -> 1;
    };
}
}
"#;
    with_switch(source, |coverage, _, arms, fixture| {
        let source_id = TypeId::new(
            fixture.test_db().db(),
            DeclOrigin::Source(fixture.source_file(0).file_id(fixture.test_db().db())),
            FqName::new("java.time".into(), Box::new(["DayOfWeek".into()])),
        );
        let platform = coverage.canonical_id(source_id);
        assert_ne!(source_id, platform);
        let selector = Type::new(
            fixture.test_db().db(),
            TypeKind::Applied {
                base: source_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        // Exercise the label collection with the declaring-view selector
        // as well as the normal entry point's canonicalized selector.
        assert_eq!(
            coverage.pattern_rows(selector, arms),
            Some(vec![vec![Cell::Type(coverage.nominal(platform))]])
        );
        assert_eq!(coverage.covers(selector, arms), Some(true));
    });
}

#[test]
fn sealed_leaves_and_covers_follow_declaring_and_consuming_releases() {
    use std::collections::BTreeMap;
    use vlie_core::{JavaVersion, TargetVersions};
    use vlie_salsa::LanguageVersions;
    use vlie_test_mocks::TestDb;

    let mut db = TestDb::new();
    let (_shape_sf, shape_file) = db.add_java(
        "sealed interface Shape permits Circle {}\n\
         final class Circle implements Shape {}\n\
         final class Square implements Shape {}\n",
    );
    let (reader_sf, reader_file) = db.add_java(
        "class T {\n\
             int f(Shape s) {\n\
                 return switch (s) {\n\
                     case Circle c -> 1;\n\
                 };\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let run = |test_db: &TestDb| {
        let db = test_db.db();
        let funcs = collect_java_functions(test_db, reader_sf);
        let (_, func) = funcs
            .iter()
            .find(|(label, _)| label.ends_with(".f"))
            .unwrap();
        let body = vlie_hir_queries::function_body(db, *func);
        let infer = vlie_inference_bodies::inference(db, *func);
        let (selector, arms) = body
            .body
            .exprs
            .iter()
            .find_map(|(_, expr)| match expr {
                Expr::Match {
                    scrutinee, arms, ..
                } => Some((*scrutinee, arms.as_ref())),
                _ => None,
            })
            .unwrap();
        let fim = vlie_declaration_resolution::import_map::file_import_map(db, reader_sf);
        let coverage = Coverage::with_body(db, *func, &fim, &body, &infer, reader_file);
        let selector = coverage
            .column_type(infer.expr_types.get(selector).unwrap())
            .unwrap();
        let mut budget = CoverageBudget::new();
        let leaves = coverage.sealed_leaves(selector, &mut budget).map(|opt| {
            opt.map(|tys| {
                let mut names: Vec<_> = tys
                    .into_iter()
                    .map(|ty| {
                        coverage
                            .class_id(ty)
                            .unwrap()
                            .fqn(db)
                            .class_path
                            .last()
                            .unwrap()
                            .as_str()
                            .to_string()
                    })
                    .collect();
                names.sort();
                names
            })
        });
        let covers = coverage.covers(selector, arms);
        (leaves, covers)
    };

    // Declaring file at release 16 (on JDK 25), reader at release 21:
    // unread `permits Circle` is replaced by implied `[Circle, Square]`,
    // so covering only `Circle` is not exhaustive.
    let mut per_file = BTreeMap::new();
    per_file.insert(
        shape_file,
        TargetVersions {
            java: JavaVersion::V16,
            java_compiler: JavaVersion::V25,
            ..TargetVersions::default()
        },
    );
    per_file.insert(
        reader_file,
        TargetVersions {
            java: JavaVersion::V21,
            java_compiler: JavaVersion::V25,
            ..TargetVersions::default()
        },
    );
    let lv = LanguageVersions::new(db.db(), per_file, TargetVersions::default());
    db.db_mut().set_language_versions(lv);
    let (leaves, covers) = run(&db);
    assert_eq!(
        leaves,
        Some(Some(vec!["Circle".to_string(), "Square".to_string()]))
    );
    assert_eq!(covers, Some(false));

    // Compiler's own preview release (`java == java_compiler == 16`):
    // written `permits Circle` is parsed, so `Circle` alone is exhaustive.
    let lv_preview = LanguageVersions::new(
        db.db(),
        BTreeMap::new(),
        TargetVersions {
            java: JavaVersion::V16,
            java_compiler: JavaVersion::V16,
            ..TargetVersions::default()
        },
    );
    db.db_mut().set_language_versions(lv_preview);
    let (leaves, covers) = run(&db);
    assert_eq!(leaves, Some(Some(vec!["Circle".to_string()])));
    assert_eq!(covers, Some(true));

    // Consuming file at release 16 (on JDK 25): sealed expansion is off.
    let lv_below = LanguageVersions::new(
        db.db(),
        BTreeMap::new(),
        TargetVersions {
            java: JavaVersion::V16,
            java_compiler: JavaVersion::V25,
            ..TargetVersions::default()
        },
    );
    db.db_mut().set_language_versions(lv_below);
    let (leaves, _covers) = run(&db);
    assert_eq!(leaves, Some(None));
}

#[test]
fn record_pattern_coverage_compares_erased_record_class() {
    let source = r#"
record Box<T>(T value) {}
class T {
    int f(Box<String> box) {
        return switch (box) {
            case Box<Integer>(var x) -> 1;
        };
    }
}
"#;
    with_switch(source, |coverage, selector, arms, _| {
        assert_eq!(coverage.covers(selector, arms), Some(true));
    });
}
