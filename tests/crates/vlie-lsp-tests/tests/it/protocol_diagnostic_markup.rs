// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_lsp_protocol::diagnostics::markdown_message;

/// REQ-9877: the quoted code becomes a code span, its quotes go, and
/// the template's text is escaped.
#[test]
fn a_markdown_message_quotes_its_arguments_as_code() {
    let kind = DiagnosticKind::ALL
        .iter()
        .copied()
        .find(|k| k.message().contains("'{0}'"))
        .expect("some message quotes its first argument");
    let diagnostic = Diagnostic::with_args(
        kind,
        rowan::TextRange::new(0.into(), 1.into()),
        [smol_str::SmolStr::from("Map<K, V>")],
    );
    let rendered = markdown_message(&diagnostic);
    assert!(rendered.contains("`Map<K, V>`"), "{rendered}");
    assert!(!rendered.contains("'`"), "{rendered}");
}
