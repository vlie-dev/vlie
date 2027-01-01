// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use rowan::TextRange;
    use vlie_diagnostics::DiagnosticKind;
    use vlie_syntax_kind::SyntaxKind;

    use vlie_lexing::lexer::{
        Token,
        kotlin::{Mode, lex_with},
    };

    #[test]
    fn stalled_string_opener_keeps_its_diagnostic_and_clears_the_prefix() {
        let mut stalled = false;
        let output = lex_with(
            "$$\"\"$x\"",
            |state, cursor| {
                if cursor.pos_within_token() == 2 {
                    assert!(!stalled, "stalled at the same opening quote twice");
                    stalled = true;
                    (
                        SyntaxKind::STRING_TEMPLATE_START,
                        Some(DiagnosticKind::KUnterminatedString),
                    )
                } else {
                    state.next_token(cursor)
                }
            },
            false,
        );
        assert_eq!(
            output.tokens,
            [
                Token::new(SyntaxKind::INTERPOLATION_PREFIX, 2),
                Token::new(SyntaxKind::ERROR, 1),
                Token::new(SyntaxKind::STRING_TEMPLATE_START, 1),
                Token::new(SyntaxKind::STRING_REF, 2),
                Token::new(SyntaxKind::STRING_TEMPLATE_END, 1),
            ]
        );
        assert_eq!(output.diagnostics.len(), 1);
        assert_eq!(
            output.diagnostics[0].kind,
            DiagnosticKind::KUnterminatedString
        );
        assert_eq!(
            output.diagnostics[0].range,
            TextRange::new(2u32.into(), 3u32.into())
        );
    }

    #[test]
    fn stalled_dispatch_recovers_in_code_and_string_templates() {
        let input = "a\"🦀$x\"";
        let mut previous = None;
        let output = lex_with(
            input,
            |state, cursor| {
                let offset = cursor.pos_within_token();
                assert_ne!(previous, Some(offset), "stalled at byte {offset}");
                previous = Some(offset);
                match (state.mode(), cursor.first()) {
                    (Mode::Normal, 'a') | (Mode::SingleLineString { .. }, '🦀') => {
                        (SyntaxKind::IDENT, None)
                    }
                    _ => state.next_token(cursor),
                }
            },
            false,
        );
        assert_eq!(
            output.tokens,
            [
                Token::new(SyntaxKind::ERROR, 1),
                Token::new(SyntaxKind::STRING_TEMPLATE_START, 1),
                Token::new(SyntaxKind::ERROR, 4),
                Token::new(SyntaxKind::STRING_REF, 2),
                Token::new(SyntaxKind::STRING_TEMPLATE_END, 1),
            ]
        );
        assert_eq!(
            output.tokens.iter().map(|t| t.len).sum::<u32>(),
            input.len() as u32
        );
        assert_eq!(output.diagnostics.len(), 2);
        for (diag, range) in output.diagnostics.iter().zip([0u32..1, 2..6]) {
            assert_eq!(diag.kind, DiagnosticKind::KUnexpectedChar);
            assert_eq!(diag.kind.code(), "K00001");
            assert_eq!(
                diag.range,
                TextRange::new(range.start.into(), range.end.into())
            );
        }
    }
}
