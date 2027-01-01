// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextRange;
use vlie_diagnostics::DiagnosticKind;
use vlie_lexing::lexer::java::token_stream;

#[test]
fn chained_malformed_fp_reports_once_per_chain() {
    let four_parts = token_stream("double d = 1.2.3.4.5;");
    let fp_diags: Vec<_> = four_parts
        .diagnostics
        .iter()
        .filter(|d| d.kind == DiagnosticKind::JMalformedFpLit)
        .collect();
    assert_eq!(fp_diags.len(), 1);
    assert_eq!(fp_diags[0].range, TextRange::new(11.into(), 14.into()));

    let separated = token_stream("double d = 1.2.3 + 4.5.6;");
    let sep_diags: Vec<_> = separated
        .diagnostics
        .iter()
        .filter(|d| d.kind == DiagnosticKind::JMalformedFpLit)
        .collect();
    assert_eq!(sep_diags.len(), 2);
}
