// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::sync::Arc;

use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};

use std::num::NonZeroUsize;
use std::path::Path;
use rustc_hash::FxHashSet;
use vlied_output::FileDiagnostic;
use vlied_output::output::labelled_message;
use vlied_output::output::limit::{Omitted, cut, report_order};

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

fn cut_to(
    mut diagnostics: Vec<FileDiagnostic>,
    limit: usize,
) -> (Vec<FileDiagnostic>, Option<Omitted>) {
    let omitted = cut(&mut diagnostics, NonZeroUsize::new(limit));
    (diagnostics, omitted)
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
            // `codeActions`, so tie-breaking stability across the cutoff is tested.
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
    // identical severity and report_order, distinguishable only by `codeActions`.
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
