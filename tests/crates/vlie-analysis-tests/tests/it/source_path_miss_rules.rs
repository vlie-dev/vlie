// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where a compilation reports a source path file that lacks its class
//! (REQ-5624). javac completes a class once: at the first declaration of a
//! file that names it, else in the first body, and in the first file of the
//! compilation.

use std::collections::BTreeMap;
use std::sync::Arc;

use parking_lot::Mutex;
use vlie_analysis::{all_diagnostics, has_source_path_miss};
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind as Kind;
use vlie_salsa::{AvailabilityLevel, SourceFile, TestDb};

use super::composition_support::{compose_at, finding_of, rendered};

/// A workspace of `files` in the unnamed package, compiled with a source
/// path whose `p/A.java` and `p/B.java` declare another package.
fn with_source_path(mut db: TestDb, files: &[&str]) -> (TestDb, Vec<SourceFile>) {
    let units = files.iter().map(|source| db.add_java(source).0).collect();
    let broken = ["A", "B"].map(|class| {
        let path = format!("sourcepath/p/{class}.java");
        let text = format!("package q; public class {class} {{}}");
        db.add_file_at(&path, &text, Language::Java).1
    });
    db.seal_workspace();
    let paths = vlie_salsa::SourcePaths::new(
        db.db(),
        BTreeMap::new(),
        Some(vec!["sourcepath".into()]),
        broken.into_iter().collect(),
    );
    db.db_mut().set_source_paths(paths);
    (db, units)
}

/// Each miss `file` reports, as the class and the offset its name ends at. A
/// finding covers the qualifier where a `new` names the class, and the last
/// name alone elsewhere.
fn misses(db: &TestDb, file: SourceFile) -> Vec<(String, usize)> {
    all_diagnostics(db.db(), file)
        .iter()
        .filter(|d| d.kind == Kind::SourceFileWithoutClass)
        .map(|d| (d.args[0].to_string(), usize::from(d.range.end())))
        .collect()
}

/// Within a file the first declaration that names the class reports it, and
/// a body or an initializer only where no declaration does.
#[test]
fn a_declaration_reports_a_miss_before_any_body() {
    for (source, expected) in [
        ("class C { void m() { p.A a; } p.A f; }", "p.A f"),
        (
            "class C { void m() { p.A a; } p.A f() { return null; } }",
            "p.A f",
        ),
        ("class C { Object o = (p.A) null; p.A f; }", "p.A f"),
        (
            "class C { Object o = new p.A(); void m() { p.A a; } }",
            "p.A()",
        ),
        (
            "class C { void m() { p.A a; } Object o = new p.A(); }",
            "p.A a",
        ),
        ("class C { void m() { p.A a; p.A b; } }", "p.A a"),
        ("class C { p.A f; p.A g; }", "p.A f"),
        ("class C { Object o = (p.A) null; }", "p.A)"),
        ("class C { Object o = (Iterable<p.A>) null; }", "p.A>"),
        (
            "class C { void m(Object o) { o = o instanceof p.A; p.A a; } }",
            "p.A;",
        ),
    ] {
        let (db, units) = with_source_path(TestDb::new(), &[source]);
        let at = source.find(expected).unwrap() + "p.A".len();
        assert_eq!(misses(&db, units[0]), [("p.A".to_owned(), at)], "{source}");
    }
}

/// Each class is reported at its own first reference.
#[test]
fn every_class_has_a_first_reference_of_its_own() {
    let source = "class C { void m() { p.A a; p.B b; } p.B f; }";
    let (db, units) = with_source_path(TestDb::new(), &[source]);
    let expected = [
        ("p.A".to_owned(), source.find("A a").unwrap() + 1),
        ("p.B".to_owned(), source.find("B f").unwrap() + 1),
    ];
    assert_eq!(misses(&db, units[0]), expected);
}

/// A file before this one takes the classes it misses itself. One that only
/// spells a class's name, one that comes later and one of another language
/// take nothing.
#[test]
fn only_an_earlier_java_file_that_misses_the_class_takes_it() {
    let own = "class Own { p.A a; }";
    for (before, after, reported) in [
        ("class First { p.A a; }", None, 0),
        ("class First { void m() { p.A a; } }", None, 0),
        ("class First { p.B b; }", None, 1),
        ("class First { int A; }", None, 1),
        ("class First {}", Some("class Last { p.A a; }"), 1),
    ] {
        let files: Vec<&str> = [before, own].into_iter().chain(after).collect();
        let (db, units) = with_source_path(TestDb::new(), &files);
        assert_eq!(misses(&db, units[1]).len(), reported, "{files:?}");
    }

    let mut db = TestDb::new();
    db.add_kotlin("val a: p.A? = null");
    let (db, units) = with_source_path(db, &[own]);
    assert_eq!(misses(&db, units[0]).len(), 1, "a Kotlin file came first");
}

/// Without a workspace there is no earlier file, so the first reference of
/// the file is the compilation's.
#[test]
fn a_file_of_no_workspace_reports_its_own_first_miss() {
    let source = "class C { int t0, t1; }";
    let (db, file) = TestDb::single_java(source);
    let miss = |token| finding_of(source, Kind::SourceFileWithoutClass, token, &["p.A", "A"]);
    let report = compose_at(
        &db,
        file,
        AvailabilityLevel::FullSemantic,
        &[("type", vec![miss("t1")]), ("semantic", vec![miss("t0")])],
    );
    assert_eq!(rendered(source, &report.diagnostics), ["J06010@t0"]);
}

/// The startup levels keep a miss they are given: what an earlier file
/// reports isn't known yet.
#[test]
fn a_startup_level_keeps_each_miss() {
    let source = "class C { int t0, t1; }";
    let (db, file) = TestDb::single_java(source);
    let miss = |token| finding_of(source, Kind::SourceFileWithoutClass, token, &["p.A", "A"]);
    let found = [("resolution", vec![miss("t0"), miss("t1")])];
    let report = compose_at(&db, file, AvailabilityLevel::FullyParsed, &found);
    assert_eq!(
        rendered(source, &report.diagnostics),
        ["J06010@t0", "J06010@t1"]
    );
}

/// Whether a file misses a class is asked before the compilation reports
/// each class once, and only of a file that reports anything of its own.
#[test]
fn a_miss_is_known_before_the_compilation_deduplicates_it() {
    let uses = "class C { p.A a; }";
    let (db, units) = with_source_path(TestDb::new(), &[uses, uses, "class D { D d; }"]);
    assert_eq!(
        units
            .iter()
            .map(|&unit| (has_source_path_miss(db.db(), unit), misses(&db, unit).len()))
            .collect::<Vec<_>>(),
        [(true, 1), (true, 0), (false, 0)]
    );
}

/// A file that reports no miss of its own isn't asked for one, and its
/// stages don't run for the question.
#[test]
fn no_stage_runs_to_ask_a_file_that_reports_no_miss() {
    let uses = "class C { p.A a; }";
    let capped = format!("class C {{ p.A a; {} }}", "int x = ; ".repeat(101));
    for case in [
        "a source path file",
        "a startup level",
        "a capped file",
        "Kotlin",
    ] {
        let logs = Arc::new(Mutex::new(None));
        let level = if case == "a startup level" {
            AvailabilityLevel::FullyParsed
        } else {
            AvailabilityLevel::FullSemantic
        };
        let mut db = TestDb::with_logs_at(logs.clone(), level);
        let (kotlin, _) = db.add_kotlin("val a: p.A? = null");
        let (db, units) = with_source_path(db, &[uses, &capped]);
        let asked = match case {
            "a source path file" => db.db().lookup_file(vlie_core::FileId::new(3)).unwrap(),
            "a startup level" => units[0],
            "a capped file" => units[1],
            _ => kotlin,
        };
        *logs.lock() = Some(Vec::new());
        assert!(!has_source_path_miss(db.db(), asked), "{case}");
        let ran = logs.lock().take().unwrap().join("\n");
        for query in ["type_diagnostics(", "semantic_diagnostics("] {
            assert!(!ran.contains(query), "{case} ran {query}: {ran}");
        }
    }
}

/// The misses of an earlier file are memoized: an edit that changes them
/// moves the report to the next file, and an edit elsewhere reads no other
/// file again.
#[test]
fn an_edit_of_an_earlier_file_moves_its_misses() {
    let logs = Arc::new(Mutex::new(None));
    let uses = ["class First { p.A a; }", "class Second { p.A a; int i; }"];
    let (mut db, units) = with_source_path(TestDb::with_logs(logs.clone()), &uses);
    let reported = |db: &TestDb| {
        units
            .iter()
            .map(|&u| misses(db, u).len())
            .collect::<Vec<_>>()
    };
    assert_eq!(reported(&db), [1, 0]);

    let mut edit_and_count = |file: usize, text: &str, expected: [usize; 2]| {
        db.set_file_text(units[file], text);
        *logs.lock() = Some(Vec::new());
        assert_eq!(reported(&db), expected, "{text}");
        let ran = logs.lock().take().unwrap();
        ran.iter()
            .filter(|line| line.contains("source_path_misses("))
            .count()
    };
    assert_eq!(
        edit_and_count(1, "class Second { p.A a; int j; }", [1, 0]),
        0,
        "an edit of the later file leaves the earlier file's misses"
    );
    assert_eq!(edit_and_count(0, "class First { /* A */ }", [0, 1]), 1);
    assert_eq!(edit_and_count(0, "class First {}", [0, 1]), 0);
    assert_eq!(edit_and_count(0, "class First { p.A b; }", [1, 0]), 1);
}
