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
    use vlie_salsa::{LanguageVersions, TestDb};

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
        let root = coverage.class_id(selector).unwrap();
        let permitted = vlie_declaration_resolution::permitted_subtypes_with_completeness(
            db,
            root,
            reader_file,
        )
        .map(|(tys, complete)| {
            let mut names: Vec<_> = tys
                .into_iter()
                .map(|ty| ty.fqn(db).class_path.last().unwrap().as_str().to_string())
                .collect();
            names.sort();
            (names, complete)
        });
        let covers = coverage.covers(selector, arms);
        (permitted, covers)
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
    let (permitted, covers) = run(&db);
    assert_eq!(
        permitted,
        Some((vec!["Circle".to_string(), "Square".to_string()], true))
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
    let (permitted, covers) = run(&db);
    assert_eq!(permitted, Some((vec!["Circle".to_string()], true)));
    assert_eq!(covers, Some(true));

    // Consuming file at release 16 (on JDK 25): sealed expansion is off, so
    // `Circle` alone does not prove coverage even when `Circle` is the only
    // written subtype.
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
    let (_, covers) = run(&db);
    assert_eq!(covers, Some(false));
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

#[test]
fn local_anonymous_intersection_and_multi_bound_java_switches_prove_coverage() {
    let header = "\
sealed interface S permits A, B {}\n\
sealed interface S2 permits A, C {}\n\
interface Extra {}\n\
final class A implements S, S2, Extra {}\n\
final class B implements S {}\n\
non-sealed interface NB extends S {}\n\
sealed interface S3 permits A3, NB3 {}\n\
final class A3 implements S3, Extra {}\n\
non-sealed class NB3 implements S3 {}\n\
sealed interface TwoA permits Shared, LeafA {}\n\
sealed interface TwoB permits Shared, LeafB {}\n\
final class Shared implements TwoA, TwoB {}\n\
non-sealed interface LeafA extends TwoA {}\n\
non-sealed interface LeafB extends TwoB {}\n\
final class C implements S2 {}\n\
record Box<T>(T v) {}\n\
record Rec(S s) implements Extra {}\n";

    let cases: &[(&str, &str, Option<bool>)] = &[
        (
            "local class covered by self",
            "class T { void f() { class L {} L l = new L(); switch (l) { case L x -> {} } } }",
            Some(true),
        ),
        (
            "local class covered by Object",
            "class T { void f() { class L {} L l = new L(); switch (l) { case Object x -> {} } } }",
            Some(true),
        ),
        (
            "local class missing",
            "class T { void f() { class L {} L l = new L(); switch (l) {} } }",
            Some(false),
        ),
        (
            "local enum all constants",
            "class T { int f() { enum LE { P, Q } LE e = LE.P; return switch (e) { case P -> 1; case Q -> 2; }; } }",
            Some(true),
        ),
        (
            "local enum qualified constants",
            "class T { void f() { enum LE { P, Q } LE e = LE.P; switch (e) { case LE.P -> {} case LE.Q -> {} } } }",
            Some(true),
        ),
        (
            "local enum missing constant",
            "class T { int f() { enum LE { P, Q } LE e = LE.P; return switch (e) { case P -> 1; }; } }",
            Some(false),
        ),
        (
            "local record covered",
            "class T { void f() { record LR(S s) {} LR r = new LR(new A()); switch (r) { case LR(A a) -> {} case LR(B b) -> {} } } }",
            Some(true),
        ),
        (
            "local record missing",
            "class T { void f() { record LR(S s) {} LR r = new LR(new A()); switch (r) { case LR(A a) -> {} } } }",
            Some(false),
        ),
        (
            "anonymous class covered by Object",
            "class T { void f() { var a = new Object() {}; switch (a) { case Object o -> {} } } }",
            Some(true),
        ),
        (
            "anonymous class missing",
            "class T { void f() { var a = new Object() {}; switch (a) {} } }",
            Some(false),
        ),
        (
            "multi-bound sealed & Extra filters final B",
            "class T { <U extends S & Extra> void f(U u) { switch (u) { case A a -> {} } } }",
            Some(true),
        ),
        (
            "multi-bound sealed & Extra missing",
            "class T { <U extends S & Extra> void f(U u) { switch (u) {} } }",
            Some(false),
        ),
        (
            "multi-bound sealed & Extra retains non-sealed NB3",
            "class T { <U extends S3 & Extra> void f(U u) { switch (u) { case A3 a -> {} } } }",
            Some(false),
        ),
        (
            "multi-bound sealed & Extra covers A3 and non-sealed NB3",
            "class T { <U extends S3 & Extra> void f(U u) { switch (u) { case A3 a -> {} case NB3 n -> {} } } }",
            Some(true),
        ),
        (
            "multi-bound two sealed covered via second bound",
            "class T { <U extends TwoA & TwoB> void f(U u) { switch (u) { case Shared s -> {} case LeafB b -> {} } } }",
            Some(true),
        ),
        (
            "multi-bound two sealed missing leaf",
            "class T { <U extends TwoA & TwoB> void f(U u) { switch (u) { case Shared s -> {} } } }",
            Some(false),
        ),
        (
            "multi-bound open Object & Runnable covered by Runnable",
            "class T { <U extends Object & Runnable> void f(U u) { switch (u) { case Runnable r -> {} } } }",
            Some(true),
        ),
        (
            "multi-bound open Object & Runnable missing",
            "class T { <U extends Object & Runnable> void f(U u) { switch (u) { case CharSequence c -> {} } } }",
            Some(false),
        ),
        (
            "cast intersection S & Extra covered",
            "class T { void f(Object o) { switch ((S & Extra) o) { case A a -> {} } } }",
            Some(true),
        ),
        (
            "cast intersection S & Extra missing",
            "class T { void f(Object o) { switch ((S & Extra) o) {} } }",
            Some(false),
        ),
        (
            "record & Extra intersection covered",
            "class T { <U extends Rec & Extra> void f(U u) { switch (u) { case Rec(A a) -> {} case Rec(B b) -> {} } } }",
            Some(true),
        ),
        (
            "record & Extra intersection missing",
            "class T { <U extends Rec & Extra> void f(U u) { switch (u) { case Rec(A a) -> {} } } }",
            Some(false),
        ),
        (
            "record column with multi-bound sealed & Extra covered",
            "class T { <U extends S & Extra> void f(Box<U> b) { switch (b) { case Box(A a) -> {} } } }",
            Some(true),
        ),
        (
            "record column with multi-bound two sealed covered via second bound",
            "class T { <U extends TwoA & TwoB> void f(Box<U> b) { switch (b) { case Box(Shared s) -> {} case Box(LeafB l) -> {} } } }",
            Some(true),
        ),
        (
            "record column with multi-bound two sealed missing",
            "class T { <U extends TwoA & TwoB> void f(Box<U> b) { switch (b) { case Box(Shared s) -> {} } } }",
            Some(false),
        ),
    ];

    for &(label, body_src, expected) in cases {
        let source = format!("{header}{body_src}");
        with_switch(&source, |coverage, selector, arms, _| {
            assert_eq!(coverage.covers(selector, arms), expected, "{label}");
        });
    }
}

#[test]
fn raw_generic_record_patterns_on_compound_and_local_selectors_prove_coverage() {
    let header = "\
sealed interface S permits A, B {}\n\
final class A implements S {}\n\
final class B implements S {}\n\
sealed interface S2 permits C, D {}\n\
final class C implements S2 {}\n\
final class D implements S2 {}\n\
interface Extra {}\n\
interface BoxI<T> {}\n\
record Box<T>(T v) implements BoxI<T>, Extra {}\n\
sealed interface Left<X> permits Pair {}\n\
sealed interface Right<Y> permits Pair {}\n\
record Pair<X, Y>(X x, Y y) implements Left<X>, Right<Y>, Extra {}\n\
sealed interface SameRoot permits Same {}\n\
interface TagA<X> {}\n\
interface TagB<X> {}\n\
record Same<X>(X x) implements SameRoot, TagA<X>, TagB<X> {}\n\
interface Holder<T> { T get(); }\n";

    let cases: &[(&str, &str, Option<bool>)] = &[
        (
            "type-param bound Box<S> & Extra incomplete raw Box(A a)",
            "class T { <U extends Box<S> & Extra> void f(U u) { switch (u) { case Box(A a) -> {} } } }",
            Some(false),
        ),
        (
            "type-param bound Box<S> & Extra complete raw Box(A a) + Box(B b)",
            "class T { <U extends Box<S> & Extra> void f(U u) { switch (u) { case Box(A a) -> {} case Box(B b) -> {} } } }",
            Some(true),
        ),
        (
            "cast intersection (Box<S> & Extra) incomplete raw Box(A a)",
            "class T { void f(Object o) { switch ((Box<S> & Extra) o) { case Box(A a) -> {} } } }",
            Some(false),
        ),
        (
            "cast intersection (Box<S> & Extra) complete raw Box(A a) + Box(B b)",
            "class T { void f(Object o) { switch ((Box<S> & Extra) o) { case Box(A a) -> {} case Box(B b) -> {} } } }",
            Some(true),
        ),
        (
            "captured wildcard Holder<? extends Box<S>> incomplete raw Box(A a)",
            "class T { void f(Holder<? extends Box<S>> h) { switch (h.get()) { case Box(A a) -> {} } } }",
            Some(false),
        ),
        (
            "captured wildcard Holder<? extends Box<S>> complete raw Box(A a) + Box(B b)",
            "class T { void f(Holder<? extends Box<S>> h) { switch (h.get()) { case Box(A a) -> {} case Box(B b) -> {} } } }",
            Some(true),
        ),
        (
            "type-param interface bound BoxI<S> & Extra incomplete raw Box(A a)",
            "class T { <U extends BoxI<S> & Extra> void f(U u) { switch (u) { case Box(A a) -> {} } } }",
            Some(false),
        ),
        (
            "local generic record cast intersection incomplete raw LocalBox(A a)",
            "class T { void f(Object o) { record LocalBox<T>(T v) implements Extra {} switch ((LocalBox<S> & Extra) o) { case LocalBox(A a) -> {} } } }",
            Some(false),
        ),
        (
            "local generic record cast intersection complete raw LocalBox(A a) + LocalBox(B b)",
            "class T { void f(Object o) { record LocalBox<T>(T v) implements Extra {} switch ((LocalBox<S> & Extra) o) { case LocalBox(A a) -> {} case LocalBox(B b) -> {} } } }",
            Some(true),
        ),
        (
            "multi-constraint intersection Left<S> & Right<S2> incomplete raw Pair",
            "class T { void f(Object o) { switch ((Left<S> & Right<S2>) o) { case Pair(A a, C c) -> {} case Pair(A a, D d) -> {} case Pair(B b, C c) -> {} } } }",
            Some(false),
        ),
        (
            "multi-constraint intersection Left<S> & Right<S2> complete raw Pair",
            "class T { void f(Object o) { switch ((Left<S> & Right<S2>) o) { case Pair(A a, C c) -> {} case Pair(A a, D d) -> {} case Pair(B b, C c) -> {} case Pair(B b, D d) -> {} } } }",
            Some(true),
        ),
        (
            "multi-constraint type-param Left<S> & Right<S2> & Extra incomplete raw Pair",
            "class T { <U extends Left<S> & Right<S2> & Extra> void f(U u) { switch (u) { case Pair(A a, C c) -> {} } } }",
            Some(false),
        ),
        (
            "multi-constraint type-param Left<S> & Right<S2> & Extra complete raw Pair",
            "class T { <U extends Left<S> & Right<S2> & Extra> void f(U u) { switch (u) { case Pair(A a, C c) -> {} case Pair(A a, D d) -> {} case Pair(B b, C c) -> {} case Pair(B b, D d) -> {} } } }",
            Some(true),
        ),
        (
            "conflicting intersection Same<S> & TagB<S2> yields unknown coverage",
            "class T { void f(Object o) { switch ((Same<S> & TagB<S2>) o) { case Same(A a) -> {} case Same(B b) -> {} } } }",
            None,
        ),
        (
            "raw generic record selector yields unknown coverage",
            "class T { void f(Pair p) { switch (p) { case Pair(A a, C c) -> {} } } }",
            None,
        ),
    ];

    for &(label, body_src, expected) in cases {
        let source = format!("{header}{body_src}");
        with_switch(&source, |coverage, selector, arms, _| {
            assert_eq!(coverage.covers(selector, arms), expected, "{label}");
        });
    }
}
