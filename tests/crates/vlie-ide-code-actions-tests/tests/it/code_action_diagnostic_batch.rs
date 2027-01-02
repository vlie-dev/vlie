// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `code_actions/diagnostic.rs`: batch resolution via
//! `resolve_diagnostic_code_actions`, deduplication, already-imported fixes,
//! disjoint-group validation, pre-existing parse errors, malformed data
//! rejection, and `choices_cache` reuse.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_formatter::FormatOptions;
use vlie_ide_code_actions::code_actions::*;
use vlie_ide_edit::transaction::TransactionError;
use vlie_salsa::{AvailabilityLevel, TestDb};

fn range_of(text: &str, needle: &str) -> TextRange {
    let start = text
        .find(needle)
        .unwrap_or_else(|| panic!("needle `{needle}` not found in:\n{text}"));
    TextRange::at(TextSize::from(start as u32), TextSize::of(needle))
}

fn nth_range_of(text: &str, needle: &str, nth: usize) -> TextRange {
    let (start, _) = text
        .match_indices(needle)
        .nth(nth)
        .unwrap_or_else(|| panic!("occurrence {nth} of `{needle}` not found in:\n{text}"));
    TextRange::at(TextSize::from(start as u32), TextSize::of(needle))
}

#[test]
fn resolve_diagnostic_code_actions_handles_empty_slice_and_non_semantic_db() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java("import a.Unused;\nclass A {}\n");
    db.seal_workspace();

    let mut render_calls = 0usize;
    let empty = resolve_diagnostic_code_actions(
        db.db(),
        file,
        [].iter(),
        &FormatOptions::default(),
        |_| {
            render_calls += 1;
            Some(())
        },
    );
    assert!(empty.is_empty());
    assert_eq!(render_calls, 0);

    for level in [AvailabilityLevel::Lexical, AvailabilityLevel::FullyParsed] {
        let mut partial_db = TestDb::at_availability(level);
        let text = "import a.Unused;\nclass A {}\n";
        let (partial_file, _) = partial_db.add_java(text);
        let diag = Diagnostic::with_args(
            DiagnosticKind::UnusedImport,
            range_of(text, "import a.Unused;"),
            [SmolStr::new("a.Unused")],
        );
        let resolved = resolve_diagnostic_code_actions(
            partial_db.db(),
            partial_file,
            [diag].iter(),
            &FormatOptions::default(),
            |_| {
                render_calls += 1;
                Some(())
            },
        );
        assert_eq!(resolved, vec![Vec::new()]);
        assert_eq!(render_calls, 0);
    }
}

#[test]
fn resolve_diagnostic_code_actions_deduplicates_identical_data_across_diagnostics() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Widget {}");
    let text = "class A { Widget first; Widget second; }\n";
    let (file, _) = db.add_java(text);
    db.seal_workspace();

    // Two diagnostics for the same unresolved name exercise both `choices_cache`
    // reuse and deduplication of identical `CodeActionData` before rendering.
    let diagnostics = [
        Diagnostic::with_args(
            DiagnosticKind::UnresolvedTypeRef,
            nth_range_of(text, "Widget", 0),
            [SmolStr::new("Widget")],
        ),
        Diagnostic::with_args(
            DiagnosticKind::UnresolvedTypeRef,
            nth_range_of(text, "Widget", 1),
            [SmolStr::new("Widget")],
        ),
    ];

    let mut render_calls = 0usize;
    let resolved = resolve_diagnostic_code_actions(
        db.db(),
        file,
        diagnostics.iter(),
        &FormatOptions::default(),
        |tx| {
            render_calls += 1;
            Some(tx.label.clone())
        },
    );

    assert_eq!(
        render_calls, 1,
        "identical CodeActionData across diagnostics must render only once"
    );
    assert_eq!(resolved.len(), 2);
    assert_eq!(resolved[0].len(), 1);
    assert_eq!(resolved[1].len(), 1);
    assert_eq!(resolved[0][0].id, "add-import:p.Widget");
    assert_eq!(resolved[0][0], resolved[1][0]);
}

#[test]
fn resolve_diagnostic_code_actions_accepts_already_imported_add_import_with_empty_edits() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Widget {}");
    let text = "import p.Widget;\nclass A { Widget w; }\n";
    let (file, _) = db.add_java(text);
    db.seal_workspace();

    let diag = Diagnostic::with_args(
        DiagnosticKind::UnresolvedTypeRef,
        nth_range_of(text, "Widget", 1),
        [SmolStr::new("Widget")],
    );

    let resolved = resolve_diagnostic_code_actions(
        db.db(),
        file,
        [&diag].into_iter(),
        &FormatOptions::default(),
        |tx| Some(tx.file_edits.len()),
    );
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].len(), 1);
    assert_eq!(resolved[0][0].id, "add-import:p.Widget");
    assert_eq!(
        resolved[0][0].edit, 0,
        "already-imported AddImport produces a validated empty transaction"
    );

    // When `render` returns `None`, the action is omitted from the output.
    let omitted = resolve_diagnostic_code_actions(
        db.db(),
        file,
        [&diag].into_iter(),
        &FormatOptions::default(),
        |_| Option::<()>::None,
    );
    assert_eq!(omitted, vec![Vec::new()]);
}

#[test]
fn resolve_diagnostic_code_actions_handles_overlapping_and_touching_edits() {
    let mut db = TestDb::new();
    db.add_java("package b; public class Helper {}");
    db.add_java("package c; public class Helper {}");
    let overlap_text = "import a.Helper;\nclass A { Helper h; }\n";
    let (overlap_file, _) = db.add_java(overlap_text);

    let touching_text = "import u.First;\nimport u.Second;\nclass A {}\n";
    let (touching_file, _) = db.add_java(touching_text);
    db.seal_workspace();

    // Overlapping: two `QualifyName` candidates at the exact same range split
    // into separate `disjoint_groups` and both validate.
    let overlap_diag = Diagnostic::with_args(
        DiagnosticKind::UnresolvedTypeRef,
        nth_range_of(overlap_text, "Helper", 1),
        [SmolStr::new("Helper")],
    );
    let overlap_resolved = resolve_diagnostic_code_actions(
        db.db(),
        overlap_file,
        [&overlap_diag].into_iter(),
        &FormatOptions::default(),
        |tx| Some(tx.file_edits[0].edits[0].new_text.clone()),
    );
    assert_eq!(overlap_resolved.len(), 1);
    let texts: Vec<&str> = overlap_resolved[0]
        .iter()
        .map(|a| a.edit.as_str())
        .collect();
    assert_eq!(texts, vec!["b.Helper", "c.Helper"]);

    // Touching: adjacent `RemoveImport` edits have `first.end == second.start`
    // so `disjoint_groups` places them in separate groups and both validate.
    let touching_diags = [
        Diagnostic::with_args(
            DiagnosticKind::UnusedImport,
            range_of(touching_text, "import u.First;"),
            [SmolStr::new("u.First")],
        ),
        Diagnostic::with_args(
            DiagnosticKind::UnusedImport,
            range_of(touching_text, "import u.Second;"),
            [SmolStr::new("u.Second")],
        ),
    ];
    let touching_resolved = resolve_diagnostic_code_actions(
        db.db(),
        touching_file,
        touching_diags.iter(),
        &FormatOptions::default(),
        |tx| Some(tx.file_edits[0].edits[0].range),
    );
    assert_eq!(touching_resolved.len(), 2);
    assert_eq!(touching_resolved[0].len(), 1);
    assert_eq!(touching_resolved[1].len(), 1);
    assert_eq!(
        touching_resolved[0][0].edit.end(),
        touching_resolved[1][0].edit.start()
    );
}

#[test]
fn resolve_diagnostic_code_actions_isolates_edits_in_file_with_preexisting_parse_errors() {
    let mut db = TestDb::new();
    db.add_java("package b; public class Helper {}");
    // Pre-existing parse error (`int broken = ;`) forces `original_errors() > 0`
    // so `validate_group` splits the two disjoint `QualifyName` edits and
    // validates each in isolation.
    let text = "import a.Helper;\nclass A { Helper h1; Helper h2; int broken = ; }\n";
    let (file, _) = db.add_java(text);
    db.seal_workspace();

    let diagnostics = [
        Diagnostic::with_args(
            DiagnosticKind::UnresolvedTypeRef,
            nth_range_of(text, "Helper", 1),
            [SmolStr::new("Helper")],
        ),
        Diagnostic::with_args(
            DiagnosticKind::UnresolvedTypeRef,
            nth_range_of(text, "Helper", 2),
            [SmolStr::new("Helper")],
        ),
    ];
    let resolved = resolve_diagnostic_code_actions(
        db.db(),
        file,
        diagnostics.iter(),
        &FormatOptions::default(),
        |tx| Some(tx.file_edits[0].edits[0].new_text.clone()),
    );
    assert_eq!(resolved.len(), 2);
    assert_eq!(resolved[0].len(), 1);
    assert_eq!(resolved[1].len(), 1);
    assert_eq!(resolved[0][0].edit, "b.Helper");
    assert_eq!(resolved[1][0].edit, "b.Helper");
}

#[test]
fn compute_rejects_malformed_remove_import_qualify_name_and_replace_text() {
    let mut db = TestDb::new();
    let text = "// café\nclass A { int x = 1; }\n";
    let (file, file_id) = db.add_java(text);
    db.seal_workspace();

    let accented = text.find('é').expect("multi-byte character") as u32;
    let malformed = [
        CodeActionData::RemoveImport { start: 10, end: 5 },
        CodeActionData::QualifyName {
            fqn: SmolStr::new("Helper"),
            start: 0,
            end: 6,
        },
        CodeActionData::QualifyName {
            fqn: SmolStr::new("a."),
            start: 0,
            end: 2,
        },
        CodeActionData::QualifyName {
            fqn: SmolStr::new("a.Helper"),
            start: 10,
            end: 5,
        },
        CodeActionData::ReplaceText {
            start: 10,
            end: 10,
            text: SmolStr::new("y"),
            import: None,
        },
        CodeActionData::ReplaceText {
            start: accented + 1,
            end: accented + 3,
            text: SmolStr::new("e"),
            import: None,
        },
        CodeActionData::ReplaceText {
            start: 0,
            end: 9999,
            text: SmolStr::new("x"),
            import: None,
        },
    ];

    for data in &malformed {
        assert_eq!(
            compute_code_action(db.db(), file, data, &FormatOptions::default()),
            Err(TransactionError::StaleContent(file_id)),
            "expected StaleContent for {data:?}"
        );
    }
}
