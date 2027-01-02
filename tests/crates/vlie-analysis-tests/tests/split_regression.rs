// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression tests covering cross-stage composition with suppression,
//! external diagnostics, and classpath completeness.

use std::collections::BTreeSet;
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_core::ContentHash;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{ClasspathCompleteness, ExternalDiagnostic, Producer};
use vlie_test_mocks::TestDb;
use vlie_test_support as _;

#[test]
fn kotlin_edit_refreshes_compiler_name_suppression_for_only_that_file() {
    let source = r#"
    @Suppress("UNRELATED")
    fun example() {
        var x = 1
        (x) = 2
    }
    "#;
    let edited = source.replace("UNRELATED", "wrapped_lhs_in_assignment_warning");
    let (mut warm, file) = TestDb::single_kotlin(source);
    let (other, _) = warm.add_kotlin("@file:Suppress(\"K09018\")\nclass Other");
    let other_entries = vlie_analysis::suppression::suppressions(warm.db(), other);
    let wrapped = DiagnosticKind::KWrappedLhsInAssignment;
    assert_eq!(
        vlie_analysis::all_diagnostics(warm.db(), file)
            .iter()
            .filter(|diagnostic| diagnostic.kind == wrapped)
            .count(),
        1
    );

    warm.set_file_text(file, &edited);
    let diagnostics = vlie_analysis::all_diagnostics(warm.db(), file);
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.kind != wrapped)
    );
    let (mut fresh, fresh_file) = TestDb::single_kotlin(&edited);
    fresh.add_kotlin("@file:Suppress(\"K09018\")\nclass Other");
    assert_eq!(
        diagnostics,
        vlie_analysis::all_diagnostics(fresh.db(), fresh_file)
    );
    assert_eq!(
        vlie_analysis::suppression::suppressions(warm.db(), file),
        vlie_analysis::suppression::suppressions(fresh.db(), fresh_file)
    );
    assert!(Arc::ptr_eq(
        &other_entries,
        &vlie_analysis::suppression::suppressions(warm.db(), other)
    ));
}

#[test]
fn a_captured_error_is_reported_until_its_file_changes() {
    let text = "package app;\n\nclass Target {}\n";
    let (mut db, file) = TestDb::single_java(text);
    db.seal_workspace();
    let entry = ExternalDiagnostic {
        producer: Producer::BuildJavac {
            processor: Some(SmolStr::new("proc.Complain")),
        },
        key: SmolStr::new("compiler.err.proc.messager"),
        error: true,
        position: Some(vlie_salsa::ExternalPosition {
            file: file.file_id(db.db()),
            line: 3,
            column: 1,
            offset_utf16: Some(text.find("class").unwrap() as u32),
            text_hash: ContentHash::of(text),
        }),
        module: None,
        message: SmolStr::new("no Target"),
        provenance: SmolStr::new("2026-12-01T00:00:00Z"),
    };
    let input =
        vlie_salsa::ExternalDiagnostics::new(db.db_mut(), vec![entry].into(), Arc::default());
    db.db_mut().set_external_diagnostics(input);

    let reported = vlie_analysis::all_diagnostics(db.db(), file);
    let error = reported
        .iter()
        .find(|d| d.kind == DiagnosticKind::ProcessorError)
        .expect("no J33025");
    assert_eq!(
        usize::from(error.range.start()),
        text.find("class").unwrap()
    );
    assert_eq!(error.args[1], "proc.Complain");

    db.set_file_text(file, "package app;\n\nclass Target { }\n");
    let reported = vlie_analysis::all_diagnostics(db.db(), file);
    assert!(
        !reported
            .iter()
            .any(|d| d.kind == DiagnosticKind::ProcessorError)
    );
}

#[test]
fn an_incomplete_classpath_hides_only_what_it_could_hold() {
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
        vlie_analysis::all_diagnostics(db.db(), file)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::UnresolvedDocReference)
            .map(|d| source[d.range].to_owned())
            .collect()
    };
    assert_eq!(reported(&db), ["Missing", "gone.B#c", "A#nope"]);
    let incomplete = BTreeSet::from([file.file_id(db.db())]);
    let completeness = ClasspathCompleteness::new(db.db_mut(), incomplete);
    db.db_mut().set_classpath_completeness(completeness);
    assert_eq!(reported(&db), ["A#nope"]);
}
