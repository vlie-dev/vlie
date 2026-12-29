// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for bounded Java pattern coverage and reader-view class identity.

use std::fmt::Write as _;

use vlie_gold::{GoldWriter, hir::collect_java_functions};
use vlie_salsa::FqName;

use super::*;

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
    test: impl for<'db> FnOnce(&Coverage<'_, 'db>, Type<'db>, &[MatchArm<'db>], &GoldWriter),
) {
    let fixture = GoldWriter::new(source, "T.java", Language::Java);
    let db = fixture.test_db().db();
    let file = fixture.primary_file();
    let funcs = collect_java_functions(fixture.test_db(), file);
    let (_, func) = funcs
        .iter()
        .find(|(label, _)| label.ends_with(".f"))
        .unwrap();
    let body = vlie_hir::function_body(db, *func);
    let infer = vlie_infer::inference(db, *func);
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
    let fim = vlie_resolve::import_map::file_import_map(db, file);
    let coverage = Coverage::new(db, *func, &fim, &body.body, &infer, file.file_id(db));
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
            assert_eq!(budget.remaining.is_none(), expected.is_none());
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
            coverage.db,
            DeclOrigin::Source(fixture.source_file(0).file_id(coverage.db)),
            FqName::new("java.time".into(), Box::new(["DayOfWeek".into()])),
        );
        let platform = coverage.canonical_id(source_id);
        assert_ne!(source_id, platform);
        let selector = Type::new(
            coverage.db,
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
