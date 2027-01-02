// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which stages a composition runs, and what the project's state takes away
//! from their findings.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use vlie_analysis::composition::DIAGNOSTIC_STAGES;
use vlie_analysis::{all_diagnostics, compute_file_diagnostics, unresolved_name_diagnostics};
use vlie_core::{ContentHash, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind as Kind, Severity};
use vlie_salsa::AvailabilityLevel::{self, FullSemantic, FullyParsed, Lexical, OpenFilesParsed};
use vlie_salsa::{ClasspathCompleteness, ExternalDiagnostic, Producer, SourceFile, TestDb};

use super::composition_support::{compose_at, compose_java, finding, finding_of, rendered};

/// One finding of every stage, each at a token of its own, in an order that
/// isn't the stages'.
const EIGHT: &str = "class A { int t7, t6, t5, t4, t3, t2, t1, t0; }";

fn one_finding_a_stage() -> Vec<(&'static str, Vec<Diagnostic>)> {
    DIAGNOSTIC_STAGES
        .iter()
        .enumerate()
        .map(|(index, stage)| {
            let token = format!("t{index}");
            (
                stage.name,
                vec![finding_of(EIGHT, Kind::UnusedImport, &token, &[stage.name])],
            )
        })
        .collect()
}

fn java(source: &str) -> (TestDb, SourceFile) {
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    (db, file)
}

/// Every level runs the stages it makes available and no other, and the
/// report lists what they found by position, whichever stage found it.
#[test]
fn a_level_runs_the_stages_it_makes_available() {
    let (db, file) = java(EIGHT);
    let cases: [(AvailabilityLevel, &[&str]); 4] = [
        (Lexical, &[]),
        (OpenFilesParsed, &["syntax"]),
        (FullyParsed, &["resolution", "syntax"]),
        (
            FullSemantic,
            &[
                "external",
                "module",
                "HIR",
                "semantic",
                "flow",
                "type",
                "resolution",
                "syntax",
            ],
        ),
    ];
    for (level, expected) in cases {
        let report = compose_at(&db, file, level, &one_finding_a_stage());
        let found: Vec<&str> = report
            .diagnostics
            .iter()
            .map(|d| d.args[0].as_str())
            .collect();
        assert_eq!(found, expected, "{level:?}");
        assert!(!report.partial && !report.capped, "{level:?}");
    }
}

/// Findings of one range stay in the order of their stages.
#[test]
fn findings_of_one_range_keep_the_order_of_the_stages() {
    let found: Vec<_> = DIAGNOSTIC_STAGES
        .iter()
        .rev()
        .map(|stage| {
            let only = finding_of(EIGHT, Kind::UnusedImport, "t3", &[stage.name]);
            (stage.name, vec![only])
        })
        .collect();
    let report = compose_java(EIGHT, &found);
    let order: Vec<&str> = report
        .diagnostics
        .iter()
        .map(|d| d.args[0].as_str())
        .collect();
    assert_eq!(
        order,
        [
            "syntax",
            "resolution",
            "type",
            "flow",
            "semantic",
            "HIR",
            "module",
            "external"
        ]
    );
}

/// No compilation compiles a file that javac reads only from the source
/// path, so it reports nothing of its own at any level.
#[test]
fn a_source_path_file_reports_nothing() {
    for listed in [true, false] {
        let mut db = TestDb::new();
        let (file, id) = db.add_file_at("lib/A.java", EIGHT, Language::Java);
        db.seal_workspace();
        let files = listed.then_some(id).into_iter().collect();
        let paths =
            vlie_salsa::SourcePaths::new(db.db(), BTreeMap::new(), Some(vec!["lib".into()]), files);
        db.db_mut().set_source_paths(paths);
        for level in [OpenFilesParsed, FullyParsed, FullSemantic] {
            let report = compose_at(&db, file, level, &one_finding_a_stage());
            assert_eq!(report.diagnostics.is_empty(), listed, "{level:?}");
            assert!(!report.partial && !report.capped, "{level:?}");
        }
    }
}

/// A parse that stopped counting its errors leaves only the syntax stage,
/// and the report says so where the caller asked for more.
#[test]
fn a_saturated_parse_caps_what_asks_for_more_than_syntax() {
    let (db, file) = java(&format!(
        "{EIGHT} class B {{ {} }}",
        "int x = ; ".repeat(101)
    ));
    for (level, capped) in [
        (OpenFilesParsed, false),
        (FullyParsed, true),
        (FullSemantic, true),
    ] {
        let report = compose_at(&db, file, level, &one_finding_a_stage());
        assert_eq!(rendered(EIGHT, &report.diagnostics), ["J50001@t0"]);
        assert_eq!(report.capped, capped, "{level:?}");
    }
}

/// A parse that panics is a failed stage of its own: the others run at the
/// level the caller asked for, and the report is partial.
#[test]
fn a_panicking_parse_leaves_the_stages_of_the_requested_level() {
    let armed = Arc::new(AtomicBool::new(false));
    let mut db = TestDb::with_event_hook({
        let armed = Arc::clone(&armed);
        move |event| {
            if matches!(event.kind, salsa::EventKind::WillExecute { .. })
                && format!("{:?}", event.kind).contains("full_cst(")
                && armed.swap(false, Ordering::AcqRel)
            {
                panic!("the parse broke");
            }
        }
    });
    let file = db.add_java(EIGHT).0;
    db.seal_workspace();
    armed.store(true, Ordering::Release);

    let report = compose_at(&db, file, FullSemantic, &one_finding_a_stage());
    assert!(report.partial);
    assert!(!report.capped);
    let (internal, found): (Vec<_>, Vec<_>) = report
        .diagnostics
        .iter()
        .partition(|d| d.kind == Kind::JInternalError);
    assert_eq!(internal.len(), 1, "{internal:?}");
    assert_eq!(internal[0].args[0], "parse");
    assert_eq!(found.len(), DIAGNOSTIC_STAGES.len());
}

const NAMES: &str = "class A { int t0, t1, t2, t3, t4, t5; }";

/// Where a file's classpath is incomplete, no name and no import target can
/// be proven missing. Before any classpath is there, only an import's target
/// can't. What the file itself proves stays in each state.
#[test]
fn an_unknown_classpath_withholds_what_only_it_could_prove() {
    let resolution = [
        (Kind::UnresolvedImport, "t0"),
        (Kind::PackageDoesNotExist, "t1"),
        (Kind::StaticImportNotFromClassOrInterface, "t2"),
        (Kind::DuplicateSingleTypeImport, "t3"),
        (Kind::UnresolvedTypeRef, "t4"),
    ];
    let names = ["J03001@t0", "J03002@t1", "J03006@t2"];
    let proven = "J03003@t3";
    let type_name = "J06007@t4";
    for (level, incomplete, expected) in [
        (
            FullSemantic,
            false,
            vec![names[0], names[1], names[2], proven, type_name],
        ),
        (FullSemantic, true, vec![proven]),
        (FullyParsed, false, vec![proven, type_name]),
        (FullyParsed, true, vec![proven]),
    ] {
        let (mut db, file) = java(NAMES);
        let marked = incomplete.then(|| file.file_id(db.db())).into_iter();
        let completeness = ClasspathCompleteness::new(db.db_mut(), marked.collect::<BTreeSet<_>>());
        db.db_mut().set_classpath_completeness(completeness);
        let found = resolution
            .iter()
            .map(|&(kind, token)| finding(NAMES, kind, token))
            .collect();
        let report = compose_at(&db, file, level, &[("resolution", found)]);
        let codes = rendered(NAMES, &report.diagnostics);
        assert_eq!(codes, expected, "{level:?}, incomplete={incomplete}");
    }
}

/// A documentation reference follows the rule by what it names: a member
/// that a class of the workspace lacks is missing on any classpath.
#[test]
fn a_doc_reference_is_withheld_where_the_classpath_could_hold_it() {
    let source =
        "interface A {\n  /** {@link Missing} {@link gone.B#c} {@link A#nope} */\n  int X = 1;\n}";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    let options = vlie_salsa::JavacOptions::parse(&["-Xdoclint:reference".to_string()]);
    let compiler = vlie_salsa::CompilerOptions::new(
        db.db_mut(),
        Default::default(),
        Default::default(),
        Arc::new(options),
        Default::default(),
        Arc::default(),
    );
    db.db_mut().set_compiler_options(compiler);
    let reported = |db: &TestDb| -> Vec<String> {
        all_diagnostics(db.db(), file)
            .iter()
            .filter(|d| d.kind == Kind::UnresolvedDocReference)
            .map(|d| source[d.range].to_owned())
            .collect()
    };
    assert_eq!(reported(&db), ["Missing", "gone.B#c", "A#nope"]);
    let incomplete = BTreeSet::from([file.file_id(db.db())]);
    let completeness = ClasspathCompleteness::new(db.db_mut(), incomplete);
    db.db_mut().set_classpath_completeness(completeness);
    assert_eq!(reported(&db), ["A#nope"]);
}

/// Another file's incomplete classpath says nothing about this one.
#[test]
fn an_incomplete_classpath_concerns_its_own_file() {
    let mut db = TestDb::new();
    let source = "class A { int t0; }";
    let (file, _) = db.add_java(source);
    let (_, other) = db.add_java("class B {}");
    db.seal_workspace();
    let completeness = ClasspathCompleteness::new(db.db_mut(), BTreeSet::from([other]));
    db.db_mut().set_classpath_completeness(completeness);
    let found = vec![finding(source, Kind::UnresolvedName, "t0")];
    let report = compose_at(&db, file, FullSemantic, &[("type", found)]);
    assert_eq!(rendered(source, &report.diagnostics), ["J06004@t0"]);
}

/// The Kotlin import codes follow the same rule.
#[test]
fn an_unknown_classpath_withholds_a_missing_kotlin_import() {
    let source = "val t0 = 1\nval t1 = 2\n";
    for (level, expected) in [
        (FullyParsed, &["K03005@t1"][..]),
        (FullSemantic, &["K03001@t0", "K03005@t1"]),
    ] {
        let (mut db, file) = TestDb::single_kotlin(source);
        db.seal_workspace();
        let found = vec![
            finding(source, Kind::KUnresolvedImport, "t0"),
            finding(source, Kind::KConflictingImport, "t1"),
        ];
        let report = compose_at(&db, file, level, &[("resolution", found)]);
        assert_eq!(rendered(source, &report.diagnostics), expected, "{level:?}");
    }
}

/// A configurable finding that is off isn't reported, whichever stage found
/// it, and the one left on is.
#[test]
fn a_finding_that_configuration_turns_off_is_dropped() {
    for off in [false, true] {
        let (mut db, file) = java(EIGHT);
        let disabled = off.then(|| Kind::UnusedImport.code().to_string());
        let config = vlie_salsa::DiagnosticsConfig::new(
            db.db(),
            disabled.into_iter().collect(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        );
        db.db_mut().set_diagnostics_config(config);
        let mut found = one_finding_a_stage();
        found[2].1.push(finding(EIGHT, Kind::TypeMismatch, "t2"));
        let report = compose_at(&db, file, FullSemantic, &found);
        let (lints, errors): (Vec<_>, Vec<_>) = report
            .diagnostics
            .iter()
            .partition(|d| d.kind == Kind::UnusedImport);
        assert_eq!(lints.len(), if off { 0 } else { 8 });
        assert_eq!(errors.len(), 1);
    }
}

/// A suppression takes away what it names in its scope, and no error.
#[test]
fn a_suppression_takes_away_what_it_names_in_its_scope() {
    let source = "class A { @SuppressWarnings(\"unused\") int t0; int t1; }";
    let found = ["t0", "t1"]
        .iter()
        .flat_map(|token| {
            [
                finding(source, Kind::UnusedImport, token),
                finding(source, Kind::TypeMismatch, token),
            ]
        })
        .collect();
    let report = compose_java(source, &[("semantic", found)]);
    assert_eq!(
        rendered(source, &report.diagnostics),
        ["J08001@t0", "J50001@t1", "J08001@t1"]
    );
}

/// A code of the other language is a check that ran on the wrong file. A
/// debug build stops at it, and the rest of the findings stay.
#[cfg(debug_assertions)]
#[test]
fn a_code_of_the_other_language_is_an_internal_error() {
    let source = "class A { int t0, t1; }";
    let report = compose_java(
        source,
        &[
            ("type", vec![finding(source, Kind::TypeMismatch, "t0")]),
            ("semantic", vec![finding(source, Kind::KTypeMismatch, "t1")]),
        ],
    );
    assert!(report.partial);
    let codes: Vec<_> = report.diagnostics.iter().map(Diagnostic::code).collect();
    assert_eq!(codes, ["J90001", "J08001", "K08001"]);
    assert_eq!(report.diagnostics[0].args[0], "diagnostic post-processing");
}

/// The findings a caller must not act on without are the ones
/// `all_diagnostics` withholds on an incomplete classpath: a name that
/// doesn't resolve, from every stage that looks one up.
#[test]
fn unresolved_names_are_answered_whatever_the_classpath() {
    let java = "import gone.Import;\nclass A { Missing f; void m() { absent(); int i = true; } }";
    let kotlin = "import gone.Import\nfun f(p: Missing) { absent(); val i: Int = true }";
    for (language, source, names) in [
        (
            Language::Java,
            java,
            &[
                "J03001@import gone.Import;",
                "J06007@Missing",
                "J06005@absent()",
            ][..],
        ),
        (
            Language::Kotlin,
            kotlin,
            &[
                "K03001@import gone.Import",
                "K06001@Missing",
                "K06004@absent()",
            ],
        ),
    ] {
        let mut db = TestDb::new();
        let (file, id) = db.add_file_lang(source, language);
        db.seal_workspace();
        let unresolved = |db: &TestDb| {
            let mut found = unresolved_name_diagnostics(db.db(), file);
            found.sort_by_key(|d| d.range.start());
            // A raw finding can hold the blanks before its first token.
            found
                .iter()
                .map(|d| format!("{}@{}", d.code(), source[d.range].trim()))
                .collect::<Vec<_>>()
        };
        assert_eq!(unresolved(&db), names, "{language:?}");

        let completeness = ClasspathCompleteness::new(db.db_mut(), BTreeSet::from([id]));
        db.db_mut().set_classpath_completeness(completeness);
        assert_eq!(unresolved(&db), names, "{language:?}");
        let shown = all_diagnostics(db.db(), file);
        assert!(
            shown.iter().all(|d| !d.kind.is_unresolved_name()),
            "{language:?}: {shown:?}"
        );
        assert!(!shown.is_empty(), "the type mismatch stays");
    }
}

/// A file whose names all resolve has none to answer.
#[test]
fn a_file_whose_names_resolve_has_no_unresolved_name() {
    for (language, source) in [
        (
            Language::Java,
            "class A { A f; void m() { m(); int i = true; } }",
        ),
        (Language::Kotlin, "class A(val a: A) { fun m() { m() } }"),
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_lang(source, language);
        db.seal_workspace();
        let found = unresolved_name_diagnostics(db.db(), file);
        assert!(found.is_empty(), "{language:?}: {found:?}");
    }
}

/// The list for consumers without a status is the full report's.
#[test]
fn the_plain_list_is_the_full_report() {
    let (db, file) = java("class A { int f() { return true; } Missing g; }");
    let report = compute_file_diagnostics(db.db(), file, FullSemantic);
    assert!(report.diagnostics.len() >= 2, "{:?}", report.diagnostics);
    assert!(
        report
            .diagnostics
            .iter()
            .all(|d| d.kind.default_severity() == Severity::Error)
    );
    assert_eq!(all_diagnostics(db.db(), file), report.diagnostics);
}

/// An error that a build captured belongs to the text it was captured for.
#[test]
fn a_captured_error_is_reported_until_its_file_changes() {
    let text = "package app;\n\nclass Target {}\n";
    let (mut db, file) = TestDb::single_java(text);
    db.seal_workspace();
    let entry = ExternalDiagnostic {
        producer: Producer::BuildJavac {
            processor: Some(smol_str::SmolStr::new("proc.Complain")),
        },
        key: smol_str::SmolStr::new("compiler.err.proc.messager"),
        error: true,
        position: Some(vlie_salsa::ExternalPosition {
            file: file.file_id(db.db()),
            line: 3,
            column: 1,
            offset_utf16: Some(text.find("class").unwrap() as u32),
            text_hash: ContentHash::of(text),
        }),
        module: None,
        message: smol_str::SmolStr::new("no Target"),
        provenance: smol_str::SmolStr::new("2026-12-01T00:00:00Z"),
    };
    let input =
        vlie_salsa::ExternalDiagnostics::new(db.db_mut(), vec![entry].into(), Arc::default());
    db.db_mut().set_external_diagnostics(input);

    let reported = all_diagnostics(db.db(), file);
    let error = reported
        .iter()
        .find(|d| d.kind == Kind::ProcessorError)
        .expect("no J33025");
    assert_eq!(
        usize::from(error.range.start()),
        text.find("class").unwrap()
    );
    assert_eq!(error.args[1], "proc.Complain");

    db.set_file_text(file, "package app;\n\nclass Target { }\n");
    let reported = all_diagnostics(db.db(), file);
    assert!(!reported.iter().any(|d| d.kind == Kind::ProcessorError));
}
