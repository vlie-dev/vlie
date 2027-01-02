// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests covering `code_actions.rs`, `code_actions/organize.rs`,
//! `code_actions/builtin.rs`, `code_actions/compute.rs`, and
//! `code_actions/qualify.rs` edge cases and error paths.

use std::num::NonZeroU16;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_formatter::{FormatOptions, imports::ImportLayout};
use vlie_ide_code_actions::code_actions::*;
use vlie_ide_edit::transaction::{TransactionError, apply};
use vlie_salsa::{SourceFile, TestDb, VlieDatabase};

fn range_of(text: &str, needle: &str) -> TextRange {
    let start = text
        .find(needle)
        .unwrap_or_else(|| panic!("needle `{needle}` not found in:\n{text}"));
    TextRange::at(TextSize::from(start as u32), TextSize::of(needle))
}

fn rrange_of(text: &str, needle: &str) -> TextRange {
    let start = text
        .rfind(needle)
        .unwrap_or_else(|| panic!("needle `{needle}` not found in:\n{text}"));
    TextRange::at(TextSize::from(start as u32), TextSize::of(needle))
}

fn diag(kind: DiagnosticKind, text: &str, needle: &str, arg: &str) -> Diagnostic {
    Diagnostic::with_args(kind, rrange_of(text, needle), [SmolStr::new(arg)])
}

fn quick_fixes(db: &VlieDatabase, file: SourceFile, diagnostics: &[Diagnostic]) -> Vec<CodeAction> {
    code_actions(
        db,
        file,
        None,
        diagnostics,
        &[],
        &|kind| kind == CodeActionKind::QuickFix,
        &ImportLayout::default,
    )
}

#[test]
fn organize_imports_compute_returns_stale_content_when_already_organized() {
    let mut db = TestDb::new();
    let (file, file_id) = db.add_java("import a.A;\nimport b.B;\nclass C { A a; B b; }\n");
    db.seal_workspace();

    let data = CodeActionData::OrganizeImports {
        remove: Vec::new(),
        add: Vec::new(),
        thresholds: false,
    };
    let result = compute_code_action(db.db(), file, &data, &FormatOptions::default());
    assert_eq!(result, Err(TransactionError::StaleContent(file_id)));
}

#[test]
fn organize_imports_adds_unambiguous_java_missing_imports_and_honors_thresholds() {
    let mut db = TestDb::new();
    db.add_java("package p; public class One {}");
    db.add_java("package p; public class Two {}");
    let text = "class A { One o; Two t; }\n";
    let (file, _) = db.add_java(text);
    db.seal_workspace();

    let shown = [
        diag(DiagnosticKind::UnresolvedTypeRef, text, "One", "One"),
        diag(DiagnosticKind::UnresolvedTypeRef, text, "Two", "Two"),
    ];
    let layout = ImportLayout::default().with_thresholds(NonZeroU16::new(2), None);
    let options = FormatOptions::default().with_imports(layout);

    let actions = code_actions(
        db.db(),
        file,
        None,
        &[],
        &shown,
        &|kind| kind == CodeActionKind::OrganizeImports,
        &|| layout,
    );
    assert_eq!(actions.len(), 1);
    assert_eq!(
        actions[0].data,
        CodeActionData::OrganizeImports {
            remove: Vec::new(),
            add: vec![SmolStr::new("p.One"), SmolStr::new("p.Two")],
            thresholds: true,
        }
    );

    let tx_folded = compute_code_action(db.db(), file, &actions[0].data, &options).unwrap();
    let folded = apply(text, &tx_folded.file_edits[0].edits);
    assert!(
        folded.contains("import p.*;"),
        "expected wildcard import when thresholds=true:\n{folded}"
    );
    assert!(!folded.contains("import p.One;"));
    assert!(!folded.contains("import p.Two;"));

    let explicit_data = CodeActionData::OrganizeImports {
        remove: Vec::new(),
        add: vec![SmolStr::new("p.One"), SmolStr::new("p.Two")],
        thresholds: false,
    };
    let tx_explicit = compute_code_action(db.db(), file, &explicit_data, &options).unwrap();
    let explicit = apply(text, &tx_explicit.file_edits[0].edits);
    assert!(
        explicit.contains("import p.One;") && explicit.contains("import p.Two;"),
        "expected explicit imports when thresholds=false:\n{explicit}"
    );
    assert!(!explicit.contains("import p.*;"));
}

#[test]
fn organized_text_adds_unambiguous_java_missing_imports_for_type_ref_and_qualifier() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Alpha {}");
    db.add_java("package q; public class Helper { public static void run() {} }");
    let text = "class A { Alpha a; void f() { Helper.run(); } }\n";
    let (file, _) = db.add_java(text);
    db.seal_workspace();

    let shown = [
        diag(DiagnosticKind::UnresolvedTypeRef, text, "Alpha", "Alpha"),
        diag(
            DiagnosticKind::UnresolvedQualifierSegment,
            text,
            "Helper",
            "Helper",
        ),
    ];
    let after = organized_text(db.db(), file, &shown, &FormatOptions::default())
        .expect("should add missing Java imports");
    assert!(after.contains("import p.Alpha;"), "{after}");
    assert!(after.contains("import q.Helper;"), "{after}");

    // A dotted qualifier segment names a package path and is never auto-imported.
    let dotted = [Diagnostic::with_args(
        DiagnosticKind::UnresolvedQualifierSegment,
        range_of(text, "Helper"),
        [SmolStr::new("q.Helper")],
    )];
    assert_eq!(
        organized_text(db.db(), file, &dotted, &FormatOptions::default()),
        None
    );
}

#[test]
fn organized_text_skips_ambiguous_conflicting_and_locally_declared_java_types() {
    let mut db = TestDb::new();
    db.add_java("package p1; public class Dup {}");
    db.add_java("package p2; public class Dup {}");
    db.add_java("package p1; public class Conf {}");
    db.add_java("package p1; public class Local {}");
    db.add_java("package p1; public class Unique {}");
    let text = concat!(
        "import other.Conf;\n",
        "import other.Unused;\n",
        "class Local {}\n",
        "class A { Dup d; Conf c; Local l; Unique u; }\n",
    );
    let (file, _) = db.add_java(text);
    db.seal_workspace();

    let shown = [
        Diagnostic::with_args(
            DiagnosticKind::UnusedImport,
            range_of(text, "import other.Unused;"),
            [SmolStr::new("other.Unused")],
        ),
        diag(DiagnosticKind::UnresolvedTypeRef, text, "Dup", "Dup"),
        diag(DiagnosticKind::UnresolvedTypeRef, text, "Conf", "Conf"),
        diag(DiagnosticKind::UnresolvedTypeRef, text, "Local", "Local"),
        diag(DiagnosticKind::UnresolvedTypeRef, text, "Unique", "Unique"),
    ];
    let options = FormatOptions::default()
        .with_imports(ImportLayout::default().with_thresholds(NonZeroU16::new(1), None));

    let after = organized_text(db.db(), file, &shown, &options)
        .expect("should add p1.Unique while keeping other imports");
    assert!(after.contains("import p1.Unique;"), "{after}");
    assert!(!after.contains("import p1.*;"), "{after}");
    assert!(!after.contains("Dup;"), "{after}");
    assert!(!after.contains("p1.Conf"), "{after}");
    assert!(!after.contains("p1.Local"), "{after}");
    assert!(
        after.contains("import other.Unused;"),
        "unused imports stay when unresolved names exist:\n{after}"
    );
}

#[test]
fn organized_text_does_not_auto_add_kotlin_unresolved_type_ref() {
    let mut db = TestDb::new();
    db.add_kotlin("package p\nclass OnlyOne\n");
    let text = "class A(val x: OnlyOne)\n";
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();

    let shown = [diag(
        DiagnosticKind::KUnresolvedTypeRef,
        text,
        "OnlyOne",
        "OnlyOne",
    )];
    assert_eq!(
        organized_text(db.db(), file, &shown, &FormatOptions::default()),
        None
    );
}

#[test]
fn organized_text_for_java_kotlin_and_kotlin_script_including_already_organized() {
    let mut db = TestDb::new();
    let java_unsorted = "import z.Z;\nimport a.A;\nimport u.Unused;\nclass C { A a; Z z; }\n";
    let java_sorted = "import a.A;\nimport z.Z;\nclass C { A a; Z z; }\n";
    let kt_unsorted = "import z.Z\nimport a.A\nimport u.Unused\nclass C(val a: A, val z: Z)\n";
    let kt_sorted = "import a.A\nimport z.Z\nclass C(val a: A, val z: Z)\n";
    let kts_unsorted = "import z.Z\nimport a.A\nval x = 1\n";
    let kts_sorted = "import a.A\nimport z.Z\nval x = 1\n";

    let (j_u, _) = db.add_java(java_unsorted);
    let (j_s, _) = db.add_java(java_sorted);
    let (k_u, _) = db.add_kotlin(kt_unsorted);
    let (k_s, _) = db.add_kotlin(kt_sorted);
    let (s_u, _) = db.add_file_lang(kts_unsorted, Language::KotlinScript);
    let (s_s, _) = db.add_file_lang(kts_sorted, Language::KotlinScript);
    db.seal_workspace();

    let j_shown = [Diagnostic::with_args(
        DiagnosticKind::UnusedImport,
        range_of(java_unsorted, "import u.Unused;"),
        [SmolStr::new("u.Unused")],
    )];
    assert_eq!(
        organized_text(db.db(), j_u, &j_shown, &FormatOptions::default()).as_deref(),
        Some(java_sorted)
    );
    assert_eq!(
        organized_text(db.db(), j_s, &[], &FormatOptions::default()),
        None
    );

    let k_shown = [Diagnostic::with_args(
        DiagnosticKind::KUnusedImport,
        range_of(kt_unsorted, "import u.Unused"),
        [SmolStr::new("u.Unused")],
    )];
    assert_eq!(
        organized_text(db.db(), k_u, &k_shown, &FormatOptions::default()).as_deref(),
        Some(kt_sorted)
    );
    assert_eq!(
        organized_text(db.db(), k_s, &[], &FormatOptions::default()),
        None
    );

    assert_eq!(
        organized_text(db.db(), s_u, &[], &FormatOptions::default()).as_deref(),
        Some(kts_sorted)
    );
    assert_eq!(
        organized_text(db.db(), s_s, &[], &FormatOptions::default()),
        None
    );
}

#[test]
fn add_import_ignores_empty_args_and_dotted_names_in_kotlin_and_java() {
    let mut db = TestDb::new();
    db.add_java("package p; public class JTarget {}");
    db.add_kotlin("package p\nclass KTarget\n");
    let java_text = "class A { JTarget t; }\n";
    let kt_text = "class B(val t: KTarget)\n";
    let (java_file, _) = db.add_java(java_text);
    let (kt_file, _) = db.add_kotlin(kt_text);
    db.seal_workspace();

    let java_empty = Diagnostic::with_args(
        DiagnosticKind::UnresolvedTypeRef,
        range_of(java_text, "JTarget"),
        [] as [SmolStr; 0],
    );
    let java_dotted = Diagnostic::with_args(
        DiagnosticKind::UnresolvedQualifierSegment,
        range_of(java_text, "JTarget"),
        [SmolStr::new("p.JTarget")],
    );
    assert!(quick_fixes(db.db(), java_file, &[java_empty, java_dotted]).is_empty());

    let kt_empty = Diagnostic::with_args(
        DiagnosticKind::KUnresolvedTypeRef,
        range_of(kt_text, "KTarget"),
        [] as [SmolStr; 0],
    );
    let kt_dotted_type = Diagnostic::with_args(
        DiagnosticKind::KUnresolvedTypeRef,
        range_of(kt_text, "KTarget"),
        [SmolStr::new("p.KTarget")],
    );
    let kt_dotted_ref = Diagnostic::with_args(
        DiagnosticKind::KUnresolvedReference,
        range_of(kt_text, "KTarget"),
        [SmolStr::new("p.KTarget")],
    );
    assert!(quick_fixes(db.db(), kt_file, &[kt_empty, kt_dotted_type, kt_dotted_ref]).is_empty());
}

#[test]
fn add_import_skips_qualify_when_name_use_find_returns_none() {
    let mut db = TestDb::new();
    db.add_java("package b; public class Helper {}");
    let text = "import a.Helper;\nclass A { Helper h; }\n";
    let (file, _) = db.add_java(text);
    db.seal_workspace();

    // Conflicting import forces `qualify == true`, while the range points at
    // `class A` where no `Helper` token exists, so `NameUse::find` returns `None`.
    let mismatched_range = Diagnostic::with_args(
        DiagnosticKind::UnresolvedTypeRef,
        range_of(text, "class A"),
        [SmolStr::new("Helper")],
    );
    let out_of_bounds = Diagnostic::with_args(
        DiagnosticKind::UnresolvedTypeRef,
        TextRange::new(TextSize::from(500), TextSize::from(506)),
        [SmolStr::new("Helper")],
    );
    assert!(quick_fixes(db.db(), file, &[mismatched_range, out_of_bounds]).is_empty());
}

#[test]
fn remove_import_handles_empty_diagnostic_args() {
    let mut db = TestDb::new();
    let text = "import a.Unused;\nclass A {}\n";
    let (file, _) = db.add_java(text);
    db.seal_workspace();

    let range = range_of(text, "import a.Unused;");
    let diagnostic = Diagnostic::with_args(DiagnosticKind::UnusedImport, range, [] as [SmolStr; 0]);
    let actions = quick_fixes(db.db(), file, &[diagnostic]);
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].title, "Remove unused import ''");
    assert_eq!(
        actions[0].data,
        CodeActionData::RemoveImport {
            start: range.start().into(),
            end: range.end().into(),
        }
    );

    let tx =
        compute_code_action(db.db(), file, &actions[0].data, &FormatOptions::default()).unwrap();
    assert_eq!(apply(text, &tx.file_edits[0].edits), "class A {}\n");
}

#[test]
fn compute_code_action_with_options_rejects_options_for_quickfix() {
    let mut db = TestDb::new();
    let text = "import a.Unused;\nclass A {}\n";
    let (file, _) = db.add_java(text);
    db.seal_workspace();

    let range = range_of(text, "import a.Unused;");
    let data = CodeActionData::RemoveImport {
        start: range.start().into(),
        end: range.end().into(),
    };
    let err = compute_code_action_with_options(
        db.db(),
        file,
        &data,
        &FormatOptions::default(),
        &[("name".to_owned(), "value".to_owned())],
    )
    .expect_err("quickfix should reject refactor options");
    match err {
        TransactionError::InvalidOption { key, reason } => {
            assert_eq!(key, "name");
            assert!(reason.contains("remove-import"), "{reason}");
            assert!(reason.contains("name"), "{reason}");
        }
        other => panic!("expected InvalidOption, got {other:?}"),
    }
}

#[test]
fn compute_code_action_returns_stale_content_when_no_provider_owns_quickfix() {
    let mut db = TestDb::new();
    let (file, file_id) = db.add_java("class A { List x; }\n");
    db.seal_workspace();

    let empty = CodeActionRegistry::new(&[]);
    let data = CodeActionData::AddImport {
        fqn: SmolStr::new("java.util.List"),
    };
    assert_eq!(
        empty.compute_code_action(db.db(), file, &data, &FormatOptions::default()),
        Err(TransactionError::StaleContent(file_id))
    );
}

#[test]
fn qualify_name_rejects_uses_preceded_by_dot_safe_dot_and_colon_colon() {
    let mut db = TestDb::new();
    db.add_java("package b; public class Helper {}");
    db.add_kotlin("package b\nclass Helper\n");

    let java_text = "import a.Helper;\nclass A { void f() { Object x = obj.Helper; } }\n";
    let (java_file, java_id) = db.add_java(java_text);
    let kt_text =
        "import a.Helper\nfun f(x: Any?) {\n    x.Helper\n    x?.Helper\n    x::Helper\n}\n";
    let (kt_file, kt_id) = db.add_kotlin(kt_text);
    db.seal_workspace();

    // Java: preceded by `.` (DOT)
    let j_range = rrange_of(java_text, "Helper");
    let j_diag = Diagnostic::with_args(
        DiagnosticKind::UnresolvedName,
        j_range,
        [SmolStr::new("Helper")],
    );
    assert!(quick_fixes(db.db(), java_file, &[j_diag]).is_empty());
    let j_data = CodeActionData::QualifyName {
        fqn: SmolStr::new("b.Helper"),
        start: j_range.start().into(),
        end: j_range.end().into(),
    };
    assert_eq!(
        compute_code_action(db.db(), java_file, &j_data, &FormatOptions::default()),
        Err(TransactionError::StaleContent(java_id))
    );

    // Kotlin: preceded by `.` (DOT), `?.` (SAFE_DOT), and `::` (COLON_COLON)
    for snippet in ["x.Helper", "x?.Helper", "x::Helper"] {
        let base = kt_text.find(snippet).expect(snippet);
        let offset = base + snippet.len() - "Helper".len();
        let range = TextRange::at(TextSize::from(offset as u32), TextSize::of("Helper"));
        let k_diag = Diagnostic::with_args(
            DiagnosticKind::KUnresolvedTypeRef,
            range,
            [SmolStr::new("Helper")],
        );
        assert!(
            quick_fixes(db.db(), kt_file, &[k_diag]).is_empty(),
            "expected no qualify offer for `{snippet}`"
        );
        let k_data = CodeActionData::QualifyName {
            fqn: SmolStr::new("b.Helper"),
            start: range.start().into(),
            end: range.end().into(),
        };
        assert_eq!(
            compute_code_action(db.db(), kt_file, &k_data, &FormatOptions::default()),
            Err(TransactionError::StaleContent(kt_id)),
            "expected StaleContent for `{snippet}`"
        );
    }
}
