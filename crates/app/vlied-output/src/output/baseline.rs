// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Apply baseline counts to diagnostics in their presentation order.

use std::path::Path;

use crate::FileDiagnostic;

use super::{labelled_message, limit, path_to_json_string, path_translation};

/// Removes recorded occurrences in the same deterministic order as reports.
/// Each call starts with the original baseline counts. Match the same path
/// and message spelling as the JSON report, including client path mapping.
///
/// # Errors
/// Returns an error if the worker's attachment policy cannot be decoded.
pub fn suppress_baseline(
    diagnostics: &mut Vec<FileDiagnostic>,
    baseline: &vlie_workspace::Baseline,
) -> std::io::Result<()> {
    let roots = vlie_sync_dispatch::path_map::SessionPaths::in_worker()?
        .map(|session| path_translation::mapped_roots(session.map()))
        .unwrap_or_default();
    let mut remaining = baseline.clone();
    diagnostics.sort_by(limit::report_order);
    diagnostics.retain(|d| {
        let message = labelled_message(d);
        if roots.is_empty() {
            !remaining.suppress(&d.path, d.diagnostic.code(), &message)
        } else {
            let file = path_translation::translate_text(&path_to_json_string(&d.path), &roots);
            let message = path_translation::translate_text(&message, &roots);
            !remaining.suppress(Path::new(&file), d.diagnostic.code(), &message)
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
    use vlie_workspace::Baseline;

    use super::*;

    fn sample_diag(path: &str, start: u32, kind: DiagnosticKind) -> FileDiagnostic {
        FileDiagnostic {
            fixes: Vec::new(),
            path: PathBuf::from(path),
            source: Arc::from("class A {\n  bad\n  bad\n}\n"),
            language: vlie_core::Language::Java,
            severity: Severity::Error,
            lint: kind.javac_lint(),
            related: Vec::new(),
            compilations: Vec::new(),
            partial: false,
            module: None,
            diagnostic: Diagnostic::new(
                kind,
                rowan::TextRange::new(start.into(), (start + 3).into()),
            ),
        }
    }

    #[test]
    fn suppress_baseline_consumes_duplicates_in_report_order_and_is_reusable() {
        let root = Path::new("/proj");
        let d_early = sample_diag("src/A.java", 12, DiagnosticKind::UnresolvedName);
        let d_late = sample_diag("src/A.java", 18, DiagnosticKind::UnresolvedName);
        let d_other = sample_diag("src/B.java", 12, DiagnosticKind::DuplicateClass);
        let msg = labelled_message(&d_early);

        let mut baseline = Baseline::new(root, root);
        baseline.record(
            Path::new("src/A.java"),
            d_early.diagnostic.code().to_owned(),
            &msg,
        );

        // Input in reverse order: report_order puts d_early before d_late, so
        // count=1 consumes d_early and leaves d_late + d_other.
        let mut first_run = vec![d_other, d_late.clone(), d_early.clone()];
        suppress_baseline(&mut first_run, &baseline).unwrap();
        assert_eq!(first_run.len(), 2);
        assert_eq!(first_run[0].path, PathBuf::from("src/A.java"));
        assert_eq!(u32::from(first_run[0].diagnostic.range.start()), 18);
        assert_eq!(first_run[1].path, PathBuf::from("src/B.java"));

        // Reusing the same Baseline starts from the original counts again.
        let mut second_run = vec![d_early.clone(), d_late.clone()];
        suppress_baseline(&mut second_run, &baseline).unwrap();
        assert_eq!(second_run.len(), 1);
        assert_eq!(u32::from(second_run[0].diagnostic.range.start()), 18);

        // Recording a second occurrence suppresses both duplicates.
        baseline.record(
            Path::new("src/A.java"),
            d_early.diagnostic.code().to_owned(),
            &msg,
        );
        let mut third_run = vec![d_early, d_late];
        suppress_baseline(&mut third_run, &baseline).unwrap();
        assert!(third_run.is_empty());
    }
}
