// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use rowan::TextRange;
    use vlie_diagnostics::DiagnosticKind;
    use vlie_syntax_kind::SyntaxKind;

    use vlie_lexing::lexer::{
        Token,
        java::{lex_java_token, lex_with},
    };

    #[test]
    fn java_identifier_ignorable_characters_preserve_keyword_source_lengths() {
        use vlie_lexing::lexer::java::token_stream;
        for text in [r"cl\u200Bass", "cl\u{200b}ass", r"cl\u0061ss"] {
            let output = token_stream(text);
            assert_eq!(
                output.tokens,
                [Token::new(SyntaxKind::CLASS_KW, text.len() as u32)]
            );
            assert!(output.diagnostics.is_empty());
        }
    }

    #[test]
    fn stalled_dispatch_consumes_one_decoded_character_in_original_bytes() {
        let input = r"a🦀\u0062;";
        let mut expected = ['a', '🦀', 'b', ';'].into_iter();
        let output = lex_with(
            input,
            |cursor| {
                assert_eq!(Some(cursor.first()), expected.next());
                if cursor.first() == ';' {
                    lex_java_token(cursor)
                } else {
                    (SyntaxKind::IDENT, None)
                }
            },
            false,
        );
        assert_eq!(
            output.tokens,
            [
                Token::new(SyntaxKind::ERROR, 1),
                Token::new(SyntaxKind::ERROR, 4),
                Token::new(SyntaxKind::ERROR, 6),
                Token::new(SyntaxKind::SEMICOLON, 1),
            ]
        );
        assert_eq!(
            output.tokens.iter().map(|t| t.len).sum::<u32>(),
            input.len() as u32
        );
        assert_eq!(output.diagnostics.len(), 3);
        for (diag, range) in output.diagnostics.iter().zip([0u32..1, 1..5, 5..11]) {
            assert_eq!(diag.kind, DiagnosticKind::JUnexpectedChar);
            assert_eq!(diag.kind.code(), "J00001");
            assert_eq!(
                diag.range,
                TextRange::new(range.start.into(), range.end.into())
            );
        }
    }
}
