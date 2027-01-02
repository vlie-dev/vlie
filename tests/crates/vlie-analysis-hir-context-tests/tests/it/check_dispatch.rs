// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How the driver runs a registry: which checks it runs on a file, in which
//! order each sees the nodes of each body, and how it returns what they
//! report.

use std::sync::Arc;

use parking_lot::Mutex;
use vlie_analysis_hir_context::{
    HirCheck, HirContext, HirFileCheck, HirVisitor, run_checks_on_body, run_hir_checks,
};
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{HirNode, file_field_initializers, file_functions};
use vlie_salsa::{SourceFile, TestDb};

use crate::support::{
    FIXED, FileRecorder, Log, OFF, Recorder, Report, disable_lints, enable, in_body, single, take,
};

/// Each diagnostic of `found` with the code it is at.
fn reports(db: &TestDb, file: SourceFile, found: &[Diagnostic]) -> Vec<(DiagnosticKind, String)> {
    let source = file.content(db.db());
    found
        .iter()
        .map(|d| (d.kind, source[d.range].trim_start().to_owned()))
        .collect()
}

/// Runs the body check `check` over the one file `source`.
fn run(language: Language, source: &str, checks: &[&dyn HirCheck]) -> Arc<[Diagnostic]> {
    let (db, file) = single(language, source);
    run_hir_checks(db.db(), file, checks, &[])
}

#[test]
fn a_node_is_entered_before_its_children_and_left_after_them() {
    /// Checks that a node's range lies in the one of the node around it.
    struct Nesting(Log, Vec<String>);
    impl HirVisitor for Nesting {
        fn enter<'db>(
            &mut self,
            node: HirNode<'db>,
            cx: &HirContext<'_, 'db>,
            _: &mut Vec<Diagnostic>,
        ) {
            let range = match node {
                HirNode::Expr(id) => cx.expr_range(id),
                HirNode::Stmt(id) => cx.stmt_range(id),
            };
            let text = crate::support::text(cx, range.expect("source writes it"));
            if let Some(around) = self.1.last() {
                assert!(around.contains(text), "{text} in {around}");
            }
            self.1.push(text.to_owned());
            self.0
                .lock()
                .push(format!("{}{text}", " ".repeat(self.1.len())));
        }
        fn exit<'db>(
            &mut self,
            node: HirNode<'db>,
            cx: &HirContext<'_, 'db>,
            _: &mut Vec<Diagnostic>,
        ) {
            let entered = self.1.pop().expect("a node is entered before it is left");
            if let HirNode::Expr(id) = node {
                let range = cx.expr_range(id).expect("source writes it");
                assert_eq!(crate::support::text(cx, range), entered);
            }
        }
        fn finish(&mut self, _: &HirContext<'_, '_>, _: &mut Vec<Diagnostic>) {
            assert!(self.1.is_empty(), "each node entered is left");
            self.0.lock().push("finish".to_owned());
        }
    }
    struct Check(Log);
    impl HirCheck for Check {
        fn name(&self) -> &'static str {
            "nesting"
        }
        fn codes(&self) -> &'static [DiagnosticKind] {
            &[FIXED]
        }
        fn visitor(&self) -> Box<dyn HirVisitor> {
            Box::new(Nesting(self.0.clone(), Vec::new()))
        }
    }

    let log = Log::default();
    run(
        Language::Kotlin,
        "fun f(a: Int): Int { g(1 + a, 2); return 3 }",
        &[&Check(log.clone())],
    );
    let seen = take(&log);
    let order: Vec<&str> = seen.iter().map(|s| s.trim_start()).collect();
    let at = |text: &str| order.iter().position(|s| *s == text).expect(text);
    let parents_first = [
        "g(1 + a, 2)",
        "1 + a",
        "1",
        "a",
        "2",
        "return 3",
        "3",
        "finish",
    ];
    assert!(parents_first.map(at).is_sorted(), "{seen:?}");
    assert_eq!(order.iter().filter(|s| **s == "finish").count(), 1);
    assert_eq!(at("finish"), order.len() - 1);
}

#[test]
fn every_check_sees_a_node_before_the_next_node_comes() {
    let log = Log::default();
    let first = Recorder::new("first", &[FIXED], &log);
    let second = Recorder::new("second", &[FIXED], &log);
    run(Language::Kotlin, "fun f() { 1; 2 }", &[&first, &second]);
    assert_eq!(
        take(&log),
        [
            "first starts a body",
            "second starts a body",
            "first enters 1",
            "second enters 1",
            "first leaves 1",
            "second leaves 1",
            "first enters 2",
            "second enters 2",
            "first leaves 2",
            "second leaves 2",
            "first finishes a body",
            "second finishes a body",
        ]
    );
}

/// The literals a check enters in `source`, one list for each body.
fn bodies(language: Language, source: &str) -> Vec<Vec<String>> {
    let log = Log::default();
    run(language, source, &[&Recorder::new("check", &[FIXED], &log)]);
    let mut bodies: Vec<Vec<String>> = Vec::new();
    for entry in take(&log) {
        if entry == "check starts a body" {
            bodies.push(Vec::new());
        } else if let Some(literal) = entry.strip_prefix("check enters ") {
            bodies
                .last_mut()
                .expect("a body starts")
                .push(literal.to_owned());
        }
    }
    bodies.retain(|body| !body.is_empty());
    bodies.sort();
    bodies
}

/// Every body of a file is walked once, each by a visitor of its own.
#[test]
fn each_body_of_a_file_is_walked_once_by_its_own_visitor() {
    let java = "class A {
        int field = 10;
        static { use(20); }
        A() { use(30); }
        int method() { return 40; }
        abstract int none();
        class In { int deep = 50; void m() { use(60); } }
        void outer() { use(70); new Object() { int own = 71; void m() { use(72); } }; }
        enum E { ONE(80) { void m() { use(81); } }; E(int x) {} }
        interface I { int CONSTANT = 90; default void d() { use(91); } }
    }";
    let each = |literals: &[&str]| -> Vec<Vec<String>> {
        literals.iter().map(|l| vec![(*l).to_owned()]).collect()
    };
    let expected = [
        "10", "20", "30", "40", "50", "60", "70", "71", "72", "80", "81", "90", "91",
    ];
    assert_eq!(bodies(Language::Java, java), each(&expected));
    let kotlin = "val top = 10
        val read get() = 20
        fun f() { use(30) }
        fun g(a: Int = 40) = 41
        class K { fun m() { use(50) }; companion object { fun c() { use(60) } } }
        fun h() { object { fun m() { use(70) } } }
        fun interface None { fun none() }";
    let mut expected = each(&["10", "20", "30", "50", "60", "70"]);
    expected.insert(3, vec!["40".to_owned(), "41".to_owned()]);
    assert_eq!(bodies(Language::Kotlin, kotlin), expected);
    // Executable script statements have an on-demand body outside the diagnostic pass.
    let script = "val top = 10\nfun f() { use(20) }\nuse(30)";
    let seen = bodies(Language::KotlinScript, script);
    assert_eq!(seen, each(&["10", "20"]));
}

#[test]
fn a_check_runs_where_one_of_its_codes_is_on() {
    const OTHER: DiagnosticKind = DiagnosticKind::KDivisionByZero;
    let cases: [(&[DiagnosticKind], &'static [DiagnosticKind], bool); 7] = [
        // Off unless the configuration names it.
        (&[], &[OFF], false),
        (&[OFF], &[OFF], true),
        (&[OTHER], &[OFF], false),
        // One code that is on is enough, wherever it stands.
        (&[OFF], &[OFF, FIXED], true),
        (&[], &[OFF, FIXED], true),
        (&[], &[FIXED, OFF], true),
        (&[], &[FIXED], true),
    ];
    for (enabled, codes, runs) in cases {
        let (mut db, file) = single(Language::Java, "class A { int f() { return 1; } }");
        enable(&mut db, enabled);
        let log = Log::default();
        let body = Recorder::new("body", codes, &log);
        let whole = FileRecorder::new("file", codes, &log);
        run_hir_checks(db.db(), file, &[&body], &[&whole]);
        let seen = take(&log);
        let case = format!("{codes:?} with {enabled:?} on");
        for name in ["body", "file"] {
            let ran = seen.iter().any(|entry| entry.starts_with(name));
            assert_eq!(ran, runs, "the {name} check of {case}");
        }
    }
}

#[test]
fn turning_every_lint_off_leaves_only_what_configuration_cannot_turn_off() {
    let (mut db, file) = single(Language::Java, "class A { int f() { return 1; } }");
    let log = Log::default();
    let lint = Recorder::new("lint", &[OFF], &log).reporting(Report::OnEnter);
    let fixed = Recorder::new("fixed", &[FIXED], &log).reporting(Report::OnEnter);
    let checks: [&dyn HirCheck; 2] = [&lint, &fixed];
    enable(&mut db, &[OFF]);
    let found = run_hir_checks(db.db(), file, &checks, &[]);
    let both = [(OFF, "1".to_owned()), (FIXED, "1".to_owned())];
    assert_eq!(reports(&db, file, &found), both);
    disable_lints(&mut db);
    let found = run_hir_checks(db.db(), file, &checks, &[]);
    assert_eq!(reports(&db, file, &found), both[1..]);
}

/// The queries that `query` runs.
fn executed(logs: &Mutex<Option<Vec<String>>>, query: impl FnOnce()) -> Vec<String> {
    *logs.lock() = Some(Vec::new());
    query();
    let mut entries = logs.lock().take().expect("the log is on");
    entries.retain(|line| line.contains("WillExecute"));
    entries
}

/// A file whose checks are all off has no body inferred.
#[test]
fn checks_that_are_off_infer_no_body() {
    let source = "class A { int x = 1; int f() { return x; } }";
    for (enabled, inferred) in [(&[] as &[DiagnosticKind], false), (&[OFF], true)] {
        let logs = Arc::new(Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let (file, _) = db.add_file_at("A.java", source, Language::Java);
        db.seal_workspace();
        enable(&mut db, enabled);
        let log = Log::default();
        let check = Recorder::new("check", &[OFF], &log);
        let ran = executed(&logs, || {
            run_hir_checks(db.db(), file, &[&check], &[]);
        });
        let inferences = ran.iter().filter(|q| q.contains("inference")).count();
        assert_eq!(inferences > 0, inferred, "{enabled:?} on: {ran:?}");
    }
}

/// A check of implicit receivers reads the inference result its pass holds
/// and infers no body again.
#[test]
fn a_check_of_implicit_receivers_infers_no_body_again() {
    struct Receivers(Log);
    impl HirVisitor for Receivers {
        fn exit<'db>(
            &mut self,
            node: HirNode<'db>,
            cx: &HirContext<'_, 'db>,
            _: &mut Vec<Diagnostic>,
        ) {
            if let HirNode::Expr(id) = node {
                let count = cx.implicit_receivers(id).len();
                self.0.lock().push(count.to_string());
            }
        }
    }
    impl HirCheck for Receivers {
        fn name(&self) -> &'static str {
            "receivers"
        }
        fn codes(&self) -> &'static [DiagnosticKind] {
            &[FIXED]
        }
        fn visitor(&self) -> Box<dyn HirVisitor> {
            Box::new(Receivers(self.0.clone()))
        }
    }

    let source = "class C(val size: Int) { inner class D { fun f(): Int { return size } } }";
    let logs = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let (file, _) = db.add_file_at("C.kt", source, Language::Kotlin);
    db.seal_workspace();
    let log = Log::default();
    let ran = executed(&logs, || {
        run_hir_checks(db.db(), file, &[&Receivers(log.clone())], &[]);
    });
    let runs = |query: &str| ran.iter().filter(|q| q.contains(query)).count();
    assert!(runs("inference_acyclic(") > 0, "{ran:?}");
    assert_eq!(runs("inference_cyclic("), 0, "{ran:?}");
    assert!(
        take(&log).contains(&"2".to_owned()),
        "both classes around f"
    );
}

#[test]
fn a_file_check_runs_once_before_the_bodies_are_walked() {
    for language in [Language::Java, Language::Kotlin, Language::KotlinScript] {
        let source = match language {
            Language::Java => "class A { void f() { use(1); } void g() {} }",
            _ => "fun f() { use(1) }\nfun g() {}",
        };
        let (db, file) = single(language, source);
        let log = Log::default();
        let first = FileRecorder::new("first", &[FIXED], &log);
        let second = FileRecorder::new("second", &[FIXED], &log);
        let body = Recorder::new("body", &[FIXED], &log);
        run_hir_checks(db.db(), file, &[&body], &[&first, &second]);
        let seen = take(&log);
        let files = [
            format!("first checks {language:?}"),
            format!("second checks {language:?}"),
        ];
        assert_eq!(seen[..2], files);
        assert!(seen[2..].iter().all(|e| e.starts_with("body")), "{seen:?}");
    }
}

/// Reports come by start, then by end, whichever check and body they are
/// from; those at one range keep the order of the checks.
#[test]
fn reports_come_in_source_order() {
    let source = "class A { int a() { return 5; } int b = 7; int c() { return 6 + 8; } }";
    let (mut db, file) = single(Language::Java, source);
    enable(&mut db, &[OFF]);
    let log = Log::default();
    let early = Recorder::new("early", &[OFF], &log).reporting(Report::OnEnter);
    let late = Recorder::new("late", &[FIXED], &log).reporting(Report::AtTheEnd);
    let mut whole = FileRecorder::new("file", &[FIXED], &log);
    whole.at = &[" 6 + 8", "class A", "8", "7"];
    let found = run_hir_checks(db.db(), file, &[&early, &late], &[&whole]);
    let expected = [
        (FIXED, "class A"),
        (OFF, "5"),
        (FIXED, "5"),
        // The literal holds the space before it, which the file check's `7`
        // doesn't.
        (OFF, "7"),
        (FIXED, "7"),
        (FIXED, "7"),
        (OFF, "6"),
        (FIXED, "6"),
        (FIXED, "6 + 8"),
        (OFF, "8"),
        (FIXED, "8"),
        (FIXED, "8"),
    ];
    assert_eq!(
        reports(&db, file, &found),
        expected.map(|(kind, text)| (kind, text.to_owned()))
    );
}

#[test]
fn a_report_of_any_step_of_the_walk_is_returned() {
    for report in [Report::OnEnter, Report::OnExit, Report::AtTheEnd] {
        let (db, file) = single(Language::Kotlin, "fun f() { 1; 2 }");
        let check = Recorder::new("check", &[FIXED], &Log::default()).reporting(report);
        let found = run_hir_checks(db.db(), file, &[&check], &[]);
        let expected = [(FIXED, "1".to_owned()), (FIXED, "2".to_owned())];
        assert_eq!(reports(&db, file, &found), expected, "{report:?}");
    }
}

#[test]
fn nothing_registered_reports_nothing() {
    for (language, source) in [
        (Language::Java, "class A { int f() { return 1 / 0; } }"),
        (Language::Kotlin, "fun f(): Int = 1 / 0"),
        (Language::Java, ""),
        (Language::Kotlin, "class Empty"),
    ] {
        let (db, file) = single(language, source);
        let found = run_hir_checks(db.db(), file, &[], &[]);
        assert!(found.is_empty(), "source: {source}");
    }
}

/// A file without a body has its file checks run all the same.
#[test]
fn a_file_without_a_body_is_still_checked_as_a_whole() {
    let (db, file) = single(Language::Kotlin, "typealias T = Int");
    let log = Log::default();
    let body = Recorder::new("body", &[FIXED], &log);
    let whole = FileRecorder::new("file", &[FIXED], &log);
    run_hir_checks(db.db(), file, &[&body], &[&whole]);
    assert_eq!(take(&log), ["file checks Kotlin"]);
}

/// A walk given a list of reports adds to it and keeps what it holds.
#[test]
fn a_walk_appends_to_the_reports_it_is_given() {
    let (db, file) = single(Language::Kotlin, "fun f() { 1 }");
    let earlier = Diagnostic::new(OFF, rowan::TextRange::new(0.into(), 3.into()));
    let check = Recorder::new("check", &[FIXED], &Log::default()).reporting(Report::OnExit);
    let mut out = vec![earlier.clone()];
    in_body(&db, file, 0, |cx| {
        run_checks_on_body(cx, &[], &mut out);
        assert_eq!(out.len(), 1, "no check adds a report");
        run_checks_on_body(cx, &[&check], &mut out);
    });
    assert_eq!(out[0], earlier);
    let added = [(FIXED, "1".to_owned())];
    assert_eq!(reports(&db, file, &out[1..]), added);
}

/// The driver counts a fixed code's runs, one for each body the check can
/// read. The check of a configurable code counts its own (REQ-3915).
#[test]
fn a_file_check_counts_the_bodies_for_its_fixed_codes() {
    // No other test reports this code.
    const COUNTED: DiagnosticKind = DiagnosticKind::KInaccessibleOuterClassReceiver;
    let source = "class A { int a = 1; int b; int f() { return 1; } void g() {} }";
    let (mut db, file) = single(Language::Java, source);
    enable(&mut db, &[OFF]);
    let bodies = file_functions(db.db(), file).len() + file_field_initializers(db.db(), file).len();
    let executions = vlie_runtime::counters::check_executions;
    let (fixed, lint) = (executions(COUNTED), executions(OFF));
    let log = Log::default();
    let whole: &dyn HirFileCheck = &FileRecorder::new("file", &[COUNTED, OFF], &log);
    run_hir_checks(db.db(), file, &[], &[whole]);
    assert_eq!(executions(COUNTED) - fixed, bodies as u64);
    assert_eq!(executions(OFF), lint);
}

/// A report whose code the check leaves out of its list would run ungated,
/// so a build with debug assertions stops at it.
#[test]
fn a_report_the_check_did_not_declare_stops_a_debug_build() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let (db, file) = single(Language::Kotlin, "fun f() { 1 }");
    let stops = |body: &[&dyn HirCheck], whole: &[&dyn HirFileCheck]| {
        let run = || run_hir_checks(db.db(), file, body, whole);
        let Err(panic) = catch_unwind(AssertUnwindSafe(run)) else {
            return false;
        };
        let message = panic.downcast_ref::<String>().expect("a message");
        message.contains("check undeclared emitted J32002")
    };
    let log = Log::default();
    for report in [
        Report::Never,
        Report::OnEnter,
        Report::OnExit,
        Report::AtTheEnd,
    ] {
        let mut check = Recorder::new("undeclared", &[FIXED], &log).reporting(report);
        assert!(!stops(&[&check], &[]), "declared, {report:?}");
        check.kind = OFF;
        assert_eq!(
            stops(&[&check], &[]),
            cfg!(debug_assertions) && report != Report::Never,
            "{report:?}"
        );
    }
    let mut whole = FileRecorder::new("undeclared", &[FIXED], &log);
    whole.at = &["f"];
    assert!(!stops(&[], &[&whole]));
    whole.kind = OFF;
    assert_eq!(stops(&[], &[&whole]), cfg!(debug_assertions));
}
