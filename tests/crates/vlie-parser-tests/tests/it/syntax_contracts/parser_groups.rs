// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_syntax::parser::ParseMode;
    use vlie_syntax::parser::core::Parser;
    use vlie_syntax::parser::token_source::TokenSource;
    use vlie_lexing::lexer;

    /// The end of the group that opens at the first token of `source`.
    fn end_of_first(source: &str) -> Option<usize> {
        let lexed = lexer::kotlin::token_stream(source);
        Parser::new(TokenSource::new(&lexed.tokens, source), ParseMode::Full).group_end(0)
    }

    #[test]
    fn a_group_ends_at_its_own_closer() {
        for (source, end) in [
            ("()", Some(2)),
            ("(a) b", Some(3)),
            ("[(a)] b", Some(5)),
            ("({ ( }) b", Some(5)),
            ("(a] b", Some(3)),
            ("( { ) }", Some(3)),
            ("(a } )", None),
            ("((a)", None),
            ("(", None),
            ("a()", None),
        ] {
            assert_eq!(end_of_first(source), end, "input: {source}");
        }
    }

    #[test]
    fn an_answer_for_an_inner_group_keeps_the_outer_one_right() {
        for (source, inner, end) in [
            ("((a) b) c", Some(4), Some(6)),
            ("({ ( }) b", None, Some(5)),
            ("((a", None, None),
        ] {
            let lexed = lexer::kotlin::token_stream(source);
            let p = Parser::new(TokenSource::new(&lexed.tokens, source), ParseMode::Full);
            let opener = source
                .rfind('(')
                .map(|at| source[..at].replace(' ', "").len());
            assert_eq!(
                opener.and_then(|at| p.group_end(at)),
                inner,
                "input: {source}"
            );
            assert_eq!(p.group_end(0), end, "input: {source}");
        }
    }
}
