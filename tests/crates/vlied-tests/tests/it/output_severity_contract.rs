// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API contract tests for `vlied_output::output::severity` and
//! `vlied_output::{relativize, stale_model_diagnostic, STDIN_NAME}`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rowan::TextRange;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_sync_dispatch::{InputChange, StaleInput};
use vlied_output::output::severity::{SeverityCounts, drop_below};
use vlied_output::{FileDiagnostic, STDIN_NAME, relativize, stale_model_diagnostic};

fn make_diag(kind: DiagnosticKind, severity: Severity) -> FileDiagnostic {
    FileDiagnostic {
        path: PathBuf::from("src/A.java"),
        source: Arc::from("class A {}"),
        language: Language::Java,
        severity,
        lint: kind.javac_lint(),
        related: Vec::new(),
        fixes: Vec::new(),
        compilations: Vec::new(),
        partial: false,
        module: None,
        diagnostic: Diagnostic::new(kind, TextRange::new(0.into(), 5.into())),
    }
}

#[test]
fn severity_counts_tallies_all_four_levels_and_formats_display_line() {
    assert_eq!(SeverityCounts::of(&[]), SeverityCounts::default());
    assert_eq!(
        SeverityCounts::default().to_string(),
        "Found 0 error(s), 0 warning(s), 0 information and 0 hint(s) before --min-severity and --limit."
    );

    let diags = vec![
        make_diag(DiagnosticKind::UnresolvedName, Severity::Error),
        make_diag(DiagnosticKind::DuplicateClass, Severity::Error),
        make_diag(DiagnosticKind::UnusedImport, Severity::Warning),
        make_diag(DiagnosticKind::UnusedImport, Severity::Warning),
        make_diag(DiagnosticKind::UnusedImport, Severity::Warning),
        make_diag(DiagnosticKind::ProjectModelStale, Severity::Information),
        make_diag(DiagnosticKind::RedundantCast, Severity::Hint),
    ];
    let counts = SeverityCounts::of(&diags);
    assert_eq!(
        counts,
        SeverityCounts {
            errors: 2,
            warnings: 3,
            information: 1,
            hints: 1,
        }
    );
    assert_eq!(
        counts.to_string(),
        "Found 2 error(s), 3 warning(s), 1 information and 1 hint(s) before --min-severity and --limit."
    );
}

#[test]
fn drop_below_enforces_floor_and_werror_summary_rule() {
    let sample = || {
        vec![
            make_diag(DiagnosticKind::UnresolvedName, Severity::Error),
            make_diag(DiagnosticKind::WarningsWithWerror, Severity::Error),
            make_diag(DiagnosticKind::UnusedImport, Severity::Warning),
            make_diag(DiagnosticKind::ProjectModelStale, Severity::Information),
            make_diag(DiagnosticKind::RedundantCast, Severity::Hint),
        ]
    };

    // Floor = Error: drops Warning, Information, Hint AND drops WarningsWithWerror
    // because its underlying warnings are hidden.
    let mut only_errors = sample();
    drop_below(&mut only_errors, Severity::Error);
    let kinds: Vec<DiagnosticKind> = only_errors.iter().map(|d| d.diagnostic.kind).collect();
    assert_eq!(kinds, vec![DiagnosticKind::UnresolvedName]);

    // Floor = Warning: retains Errors, WarningsWithWerror, and Warnings; drops Info & Hint.
    let mut warnings_up = sample();
    drop_below(&mut warnings_up, Severity::Warning);
    let kinds: Vec<DiagnosticKind> = warnings_up.iter().map(|d| d.diagnostic.kind).collect();
    assert_eq!(
        kinds,
        vec![
            DiagnosticKind::UnresolvedName,
            DiagnosticKind::WarningsWithWerror,
            DiagnosticKind::UnusedImport,
        ]
    );

    // Floor = Information: drops only Hint, retains WarningsWithWerror.
    let mut info_up = sample();
    drop_below(&mut info_up, Severity::Information);
    let kinds: Vec<DiagnosticKind> = info_up.iter().map(|d| d.diagnostic.kind).collect();
    assert_eq!(
        kinds,
        vec![
            DiagnosticKind::UnresolvedName,
            DiagnosticKind::WarningsWithWerror,
            DiagnosticKind::UnusedImport,
            DiagnosticKind::ProjectModelStale,
        ]
    );

    // Floor = Hint: keeps every diagnostic.
    let mut all = sample();
    drop_below(&mut all, Severity::Hint);
    assert_eq!(all.len(), 5);

    // Empty input remains empty across all floors.
    for least in [
        Severity::Error,
        Severity::Warning,
        Severity::Information,
        Severity::Hint,
    ] {
        let mut empty = Vec::new();
        drop_below(&mut empty, least);
        assert!(empty.is_empty());
    }
}

#[test]
fn relativize_handles_nested_equal_relative_and_sibling_prefix_paths() {
    assert_eq!(STDIN_NAME, "<stdin>");
    assert_eq!(
        relativize(Path::new("/work/proj/src/A.java"), Path::new("/work/proj")),
        PathBuf::from("src/A.java")
    );
    assert_eq!(
        relativize(Path::new("/work/proj"), Path::new("/work/proj")),
        PathBuf::from("")
    );
    assert_eq!(
        relativize(
            Path::new("/work/proj-other/A.java"),
            Path::new("/work/proj")
        ),
        PathBuf::from("/work/proj-other/A.java")
    );
    assert_eq!(
        relativize(Path::new("src/A.java"), Path::new("/work/proj")),
        PathBuf::from("src/A.java")
    );
    assert_eq!(
        relativize(Path::new("sub/A.java"), Path::new("sub")),
        PathBuf::from("A.java")
    );
}

#[test]
fn stale_model_diagnostic_respects_anchors_and_min_severity_thresholds() {
    let root = Path::new("/work/proj");
    let changed = vec![
        StaleInput {
            path: PathBuf::from("/work/proj/pom.xml"),
            change: InputChange::Changed,
        },
        StaleInput {
            path: PathBuf::from("/work/proj/sub/pom.xml"),
            change: InputChange::Changed,
        },
    ];

    // Empty changed list produces None regardless of min_severity.
    assert!(stale_model_diagnostic(root, &[], None).is_none());
    assert!(stale_model_diagnostic(root, &[], Some(Severity::Hint)).is_none());

    // Floor stricter than Information suppresses the diagnostic.
    assert!(stale_model_diagnostic(root, &changed, Some(Severity::Error)).is_none());
    assert!(stale_model_diagnostic(root, &changed, Some(Severity::Warning)).is_none());

    // None, Information, and Hint floors all emit using the first changed file.
    for min_severity in [None, Some(Severity::Information), Some(Severity::Hint)] {
        let diag = stale_model_diagnostic(root, &changed, min_severity)
            .expect("expected stale model diagnostic");
        assert_eq!(diag.path, PathBuf::from("pom.xml"));
        assert_eq!(diag.source.as_ref(), "");
        assert_eq!(diag.language, Language::Java);
        assert_eq!(diag.severity, Severity::Information);
        assert_eq!(diag.diagnostic.kind, DiagnosticKind::ProjectModelStale);
        assert_eq!(diag.lint, DiagnosticKind::ProjectModelStale.javac_lint());
        assert!(diag.related.is_empty());
        assert!(diag.fixes.is_empty());
        assert!(diag.compilations.is_empty());
        assert!(!diag.partial);
        assert!(diag.module.is_none());
    }
}
