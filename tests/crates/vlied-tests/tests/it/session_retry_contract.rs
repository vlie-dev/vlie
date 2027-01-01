// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use vlie_diagnostics::DiagnosticKind;

use vlied_engine::Session;

#[test]
fn partial_report_is_not_cached_and_retries_on_next_call() {
    let _cache = crate::engine_test_cache();
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(
        tmp.path().join("A.java"),
        "import java.util.List;\nclass A {}\n",
    )
    .unwrap();
    let session = Session::open(tmp.path(), None, Some(1), |_| {}).unwrap();
    let files = session.files().to_vec();

    // First call injects a one-time partial report (e.g., recovered panic).
    let partial = session
        .diagnostics_with(&files, |_, units, _| {
            let [unit] = units else {
                panic!("expected one unit");
            };
            Ok(vec![vlie_analysis::UnitReport {
                unit: *unit,
                diagnostics: vec![vlie_diagnostics::Diagnostic::new(
                    DiagnosticKind::JInternalError,
                    rowan::TextRange::up_to(6.into()),
                )]
                .into(),
                elapsed: Duration::ZERO,
                partial: true,
                capped: false,
            }])
        })
        .unwrap();
    let partial_for_a: Vec<_> = partial
        .iter()
        .filter(|d| d.path.ends_with("A.java"))
        .collect();
    assert_eq!(partial_for_a.len(), 1);
    assert_eq!(
        partial_for_a[0].diagnostic.kind,
        DiagnosticKind::JInternalError
    );
    assert!(partial_for_a[0].partial);

    // Next call must NOT serve the cached partial report; it retries and
    // produces the real non-partial diagnostics.
    let recovered = session.diagnostics(&files).unwrap();
    let recovered_for_a: Vec<_> = recovered
        .iter()
        .filter(|d| d.path.ends_with("A.java"))
        .collect();
    let codes: Vec<_> = recovered_for_a
        .iter()
        .map(|d| (d.diagnostic.code(), d.partial))
        .collect();
    assert!(
        recovered_for_a
            .iter()
            .all(|d| !d.partial && d.diagnostic.kind != DiagnosticKind::JInternalError),
        "{codes:?}"
    );
    assert!(
        recovered_for_a
            .iter()
            .any(|d| d.diagnostic.kind == DiagnosticKind::UnusedImport),
        "{codes:?}"
    );
}
