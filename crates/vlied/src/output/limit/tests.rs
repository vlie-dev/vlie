// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::sync::Arc;

use vlie_common::{Diagnostic, DiagnosticKind, Severity};

use super::*;

fn diag(path: &str, start: u32, kind: DiagnosticKind, severity: Severity) -> FileDiagnostic {
    FileDiagnostic {
        fixes: Vec::new(),
        path: PathBuf::from(path),
        source: Arc::from("class A {\n  int a;\n  int b;\n}\n"),
        language: vlie_common::Language::Java,
        severity,
        related: Vec::new(),
        compilations: Vec::new(),
        partial: false,
        module: None,
        diagnostic: Diagnostic::new(
            kind,
            rowan::TextRange::new(start.into(), (start + 1).into()),
        ),
    }
}

/// The `(path, start, code)` of each diagnostic, in the order given.
fn keys(diagnostics: &[FileDiagnostic]) -> Vec<(String, u32, &'static str)> {
    diagnostics
        .iter()
        .map(|d| {
            (
                d.path.display().to_string(),
                d.diagnostic.range.start().into(),
                d.diagnostic.code(),
            )
        })
        .collect()
}

fn cut_to(
    mut diagnostics: Vec<FileDiagnostic>,
    limit: usize,
) -> (Vec<FileDiagnostic>, Option<Omitted>) {
    let omitted = cut(&mut diagnostics, NonZeroUsize::new(limit));
    (diagnostics, omitted)
}

/// REQ-0727: the formats a person or an agent reads stop at 50, the
/// code-scanning ones are whole, and `--limit` overrides either, `0` lifting
/// it.
#[test]
fn the_default_limit_depends_on_the_format() {
    for format in [
        OutputFormat::Text,
        OutputFormat::Compact,
        OutputFormat::Json,
        OutputFormat::Agent,
    ] {
        assert_eq!(result_limit(None, format), NonZeroUsize::new(50));
    }
    let scanning = [
        OutputFormat::Sarif,
        OutputFormat::Github,
        OutputFormat::Gitlab,
    ];
    for format in scanning {
        assert_eq!(result_limit(None, format), None);
    }
    for format in scanning.into_iter().chain([OutputFormat::Json]) {
        assert_eq!(result_limit(Some(7), format), NonZeroUsize::new(7));
        assert_eq!(result_limit(Some(0), format), None);
    }
}

/// REQ-0728: a cut keeps error, then warning, information and hint.
#[test]
fn a_cut_keeps_the_most_severe() {
    let kind = DiagnosticKind::DuplicateClass;
    let all = vec![
        diag("A.java", 0, kind, Severity::Hint),
        diag("B.java", 0, kind, Severity::Information),
        diag("C.java", 0, kind, Severity::Warning),
        diag("D.java", 0, kind, Severity::Error),
    ];
    for (limit, first) in [(1, "D.java"), (2, "C.java"), (3, "B.java")] {
        let (kept, omitted) = cut_to(all.clone(), limit);
        assert_eq!(keys(&kept)[0].0, first, "limit {limit}");
        assert_eq!(kept.len(), limit);
        assert_eq!(omitted.map(|o| o.diagnostics), Some(4 - limit));
    }
}

/// REQ-0728, REQ-3216: equal severities break by file, line, column and code,
/// whatever order the list arrives in.
#[test]
fn ties_break_by_file_position_and_code() {
    let (low, high) = (
        DiagnosticKind::JUnexpectedChar,
        DiagnosticKind::DuplicateClass,
    );
    assert!(low.code() < high.code());
    let ordered = [
        diag("A.java", 12, high, Severity::Error),
        diag("A.java", 21, low, Severity::Error),
        diag("A.java", 21, high, Severity::Error),
        diag("B.java", 0, low, Severity::Error),
    ];
    for limit in 1..ordered.len() {
        let reversed = ordered.iter().rev().cloned().collect();
        let (mut kept, _) = cut_to(reversed, limit);
        kept.reverse();
        assert_eq!(keys(&kept), keys(&ordered[..limit]), "limit {limit}");
    }
}

/// The selection agrees with the order the formatters print in.
#[test]
fn ties_follow_the_printed_order() {
    let kind = DiagnosticKind::DuplicateClass;
    let mut labelled = diag("A.java", 12, kind, Severity::Error);
    labelled.compilations = vec!["jvm".to_string()];
    let all = vec![labelled, diag("A.java", 12, kind, Severity::Error)];
    let (kept, _) = cut_to(all.clone(), 1);
    let printed = super::super::format_compact(&all);
    assert_eq!(
        super::super::format_compact(&kept).lines().next(),
        printed.lines().next()
    );
}

/// REQ-0730: the omitted count names the diagnostics and the files holding
/// them, and nothing is said when everything fits.
#[test]
fn the_summary_counts_what_was_left_out() {
    let kind = DiagnosticKind::DuplicateClass;
    let all = vec![
        diag("A.java", 0, kind, Severity::Error),
        diag("A.java", 12, kind, Severity::Error),
        diag("B.java", 0, kind, Severity::Error),
        diag("B.java", 12, kind, Severity::Error),
    ];
    assert_eq!(cut_to(all.clone(), 4).1, None);
    assert_eq!(cut_to(all.clone(), 0).1, None);
    let (_, omitted) = cut_to(all.clone(), 1);
    assert_eq!(
        omitted.map(|o| o.to_string()).as_deref(),
        Some("vlie: 3 more diagnostics in 2 files not shown; pass --limit 0 or narrow the paths")
    );
    let (_, omitted) = cut_to(all, 3);
    assert_eq!(
        omitted.map(|o| o.to_string()).as_deref(),
        Some("vlie: 1 more diagnostic in 1 file not shown; pass --limit 0 or narrow the paths")
    );
}
