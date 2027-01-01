// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::sync::Arc;

use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};

use super::*;

fn diag(path: &str, start: u32, kind: DiagnosticKind, severity: Severity) -> FileDiagnostic {
    FileDiagnostic {
        fixes: Vec::new(),
        path: PathBuf::from(path),
        source: Arc::from("class A {\n  int a;\n  int b;\n}\n"),
        language: vlie_core::Language::Java,
        severity,
        lint: None,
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

#[test]
fn cut_handles_empty_none_boundaries_and_end_and_module_tie_breakers() {
    // Empty input and None limit never omit anything.
    let mut empty: Vec<FileDiagnostic> = Vec::new();
    assert_eq!(cut(&mut empty, NonZeroUsize::new(1)), None);
    assert!(empty.is_empty());

    let kind = DiagnosticKind::UnresolvedName;
    let mut one = vec![diag("A.java", 0, kind, Severity::Error)];
    assert_eq!(cut(&mut one, None), None);
    assert_eq!(one.len(), 1);
    assert_eq!(cut(&mut one, NonZeroUsize::new(1)), None);
    assert_eq!(one.len(), 1);

    // Tie-break by end offset when path, start, and code match.
    let mut short_end = diag("A.java", 12, kind, Severity::Error);
    short_end.diagnostic = Diagnostic::new(kind, rowan::TextRange::new(12.into(), 13.into()));
    let mut long_end = diag("A.java", 12, kind, Severity::Error);
    long_end.diagnostic = Diagnostic::new(kind, rowan::TextRange::new(12.into(), 16.into()));
    let (kept, omitted) = cut_to(vec![long_end, short_end], 1);
    assert_eq!(
        omitted,
        Some(Omitted {
            diagnostics: 1,
            files: 1
        })
    );
    assert_eq!(u32::from(kept[0].diagnostic.range.end()), 13);

    // Tie-break by module when path, range, code, and message match.
    let mut mod_b = diag("pom.xml", 0, kind, Severity::Error);
    mod_b.module = Some(":b".to_string());
    let mut mod_a = diag("pom.xml", 0, kind, Severity::Error);
    mod_a.module = Some(":a".to_string());
    let (kept, omitted) = cut_to(vec![mod_b, mod_a], 1);
    assert_eq!(
        omitted,
        Some(Omitted {
            diagnostics: 1,
            files: 1
        })
    );
    assert_eq!(kept[0].module.as_deref(), Some(":a"));
}

#[test]
fn cut_property_keeps_exact_top_k_in_original_relative_order() {
    let paths = ["A.java", "B.java", "C.java", "D.java"];
    let kinds = [
        DiagnosticKind::JUnexpectedChar,
        DiagnosticKind::DuplicateClass,
        DiagnosticKind::UnresolvedName,
    ];
    let severities = [
        Severity::Error,
        Severity::Warning,
        Severity::Information,
        Severity::Hint,
    ];
    let mut state: u64 = 0xDEAD_BEEF_1020_3040;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for case in 0..100 {
        let n = (next() % 25) as usize;
        let mut all: Vec<FileDiagnostic> = Vec::with_capacity(n);
        for i in 0..n {
            // Make a subset of cases contain exact rank ties (identical path,
            // start, kind, severity, and module) distinguishable only by
            // `fixes`, so tie-breaking stability across the cutoff is tested.
            let mut d = if case % 4 == 0 && i > 0 && (next() % 2 == 0) {
                let template = &all[0];
                diag(
                    template.path.to_str().unwrap(),
                    u32::from(template.diagnostic.range.start()),
                    template.diagnostic.kind,
                    template.severity,
                )
            } else {
                let path = paths[(next() as usize) % paths.len()];
                let start = (next() as u32) % 25;
                let kind = kinds[(next() as usize) % kinds.len()];
                let severity = severities[(next() as usize) % severities.len()];
                diag(path, start, kind, severity)
            };
            d.fixes
                .push(serde_json::json!({ "id": format!("fix-{i}") }));
            all.push(d);
        }
        let limit = (next() % 28) as usize;
        let mut expected_ranked: Vec<usize> = (0..n).collect();
        expected_ranked.sort_by(|&a, &b| {
            let (da, db) = (&all[a], &all[b]);
            da.severity
                .cmp(&db.severity)
                .then_with(|| report_order(da, db))
                .then(a.cmp(&b))
        });

        let snapshot = |d: &FileDiagnostic| {
            (
                d.severity,
                d.path.clone(),
                u32::from(d.diagnostic.range.start()),
                d.diagnostic.code(),
                labelled_message(d),
                d.module.clone(),
                d.fixes.clone(),
            )
        };
        let (kept, omitted) = cut_to(all.clone(), limit);
        if limit == 0 || n <= limit {
            assert_eq!(omitted, None);
            let expected: Vec<_> = all.iter().map(snapshot).collect();
            let actual: Vec<_> = kept.iter().map(snapshot).collect();
            assert_eq!(actual, expected);
        } else {
            let mut expected_kept_indices = expected_ranked[..limit].to_vec();
            expected_kept_indices.sort_unstable();
            let dropped_indices = &expected_ranked[limit..];
            let expected_files: FxHashSet<&Path> = dropped_indices
                .iter()
                .map(|&i| all[i].path.as_path())
                .collect();
            assert_eq!(
                omitted,
                Some(Omitted {
                    diagnostics: n - limit,
                    files: expected_files.len(),
                })
            );
            let expected: Vec<_> = expected_kept_indices
                .iter()
                .map(|&i| snapshot(&all[i]))
                .collect();
            let actual: Vec<_> = kept.iter().map(snapshot).collect();
            assert_eq!(actual, expected);
        }
    }

    // Explicit exact-tie regression spanning the cutoff: 4 diagnostics with
    // identical severity and report_order, distinguishable only by `fixes`.
    let tied: Vec<FileDiagnostic> = (0..4)
        .map(|i| {
            let mut d = diag(
                "A.java",
                1,
                DiagnosticKind::JUnexpectedChar,
                Severity::Error,
            );
            d.fixes
                .push(serde_json::json!({ "id": format!("tie-{i}") }));
            d
        })
        .collect();
    let (kept, omitted) = cut_to(tied, 2);
    assert_eq!(
        omitted,
        Some(Omitted {
            diagnostics: 2,
            files: 1
        })
    );
    let kept_ids: Vec<&str> = kept
        .iter()
        .map(|d| d.fixes[0]["id"].as_str().unwrap())
        .collect();
    assert_eq!(kept_ids, vec!["tie-0", "tie-1"]);
}
