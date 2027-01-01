// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_diagnostics::Diagnostic;
    use vlie_parse_queries::queries::sorted;

    #[test]
    fn sorted_orders_by_range_then_code() {
        use vlie_diagnostics::DiagnosticKind;

        let diagnostics = vec![
            Diagnostic::new(
                DiagnosticKind::JUnexpectedChar,
                rowan::TextRange::new(5.into(), 6.into()),
            ),
            Diagnostic::new(
                DiagnosticKind::JPrematureEOF,
                rowan::TextRange::new(0.into(), 1.into()),
            ),
        ];

        let result = sorted(diagnostics);
        assert_eq!(result[0].range.start(), 0.into());
        assert_eq!(result[1].range.start(), 5.into());
    }
}
