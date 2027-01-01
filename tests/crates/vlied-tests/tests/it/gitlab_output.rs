// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_diagnostics::{Diagnostic, DiagnosticKind};

use rustc_hash::FxHashSet;
use std::path::PathBuf;
use vlie::cli::OutputFormat;
use vlie_diagnostics::Severity;
use vlie_lsp_protocol::text_source::TextSource;
use vlied_output::FileDiagnostic;
use vlied_output::output::{format_gitlab, render_check};

fn sample_diag(path: &str, message_arg: &str) -> FileDiagnostic {
    FileDiagnostic {
        fixes: Vec::new(),
        path: PathBuf::from(path),
        source: Arc::from("class Foo {\n  bad\n}\n"),
        language: vlie_core::Language::Java,
        severity: Severity::Error,
        lint: DiagnosticKind::UnresolvedName.javac_lint(),
        related: Vec::new(),
        compilations: Vec::new(),
        partial: false,
        module: None,
        diagnostic: Diagnostic::with_args(
            DiagnosticKind::UnresolvedName,
            rowan::TextRange::new(14.into(), 17.into()),
            [message_arg.into()],
        ),
    }
}

#[test]
fn three_or_more_identical_collisions_get_distinct_stable_fingerprints() {
    let d = sample_diag("src/Foo.java", "dup");
    let items: Vec<serde_json::Value> =
        serde_json::from_str(&format_gitlab(&[d.clone(), d.clone(), d.clone(), d])).unwrap();
    assert_eq!(items.len(), 4);
    let fps: Vec<&str> = items
        .iter()
        .map(|item| item["fingerprint"].as_str().unwrap())
        .collect();
    let unique: FxHashSet<&str> = fps.iter().copied().collect();
    assert_eq!(
        unique.len(),
        4,
        "all 4 fingerprints must be distinct: {fps:?}"
    );
    for fp in &fps {
        assert_eq!(fp.len(), 16);
        assert!(
            fp.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "expected lowercase hex: {fp}"
        );
    }
    assert_eq!(fps[0], "153e8d044d6ce681");
}

#[test]
fn document_deduplicates_conflicting_text_sources_keeping_last() {
    let d = sample_diag("src/A.java", "x");
    let sources = [
        (PathBuf::from("src\\A.java"), TextSource::Disk),
        (PathBuf::from("src/A.java"), TextSource::Overlay),
    ];
    let doc: serde_json::Value = serde_json::from_str(&render_check(
        OutputFormat::Gitlab,
        &[d],
        false,
        "0.0.1-test",
        &[],
        &sources,
    ))
    .unwrap();
    let items = doc.as_array().unwrap();
    assert_eq!(
        items.len(),
        2,
        "1 diagnostic + 1 deduplicated provenance item"
    );
    assert_eq!(items[0]["text_source"], "overlay");
    assert_eq!(items[1]["check_name"], "text_source");
    assert_eq!(items[1]["location"]["path"], "src/A.java");
    assert_eq!(items[1]["text_source"], "overlay");
}
