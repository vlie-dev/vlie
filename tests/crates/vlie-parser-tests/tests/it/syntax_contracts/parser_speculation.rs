// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_lexing::lexer;
    use vlie_syntax::parser::ParseMode;
    use vlie_syntax::parser::core::Parser;
    use vlie_syntax::parser::event::Event;
    use vlie_syntax::parser::token_source::TokenSource;

    fn try_declaration<'t>(
        parser: &mut Parser<'t>,
        declaration: impl FnOnce(&mut Parser<'t>) -> bool,
        run: impl FnOnce(&Parser<'t>) -> usize,
    ) -> bool {
        let Some((at, checkpoint)) = parser.begin_try_declaration() else {
            return false;
        };
        if declaration(parser) {
            return true;
        }
        parser.fail_try_declaration(at, checkpoint, run);
        false
    }

    /// A lookahead that finds nothing once the recursion budget is used up.
    fn within_budget(p: &mut Parser) -> bool {
        let Some(_depth) = vlie_runtime::depth::enter() else {
            p.depth_exceeded(DiagnosticKind::JInternalLimit);
            return false;
        };
        true
    }

    #[test]
    fn an_answer_found_past_the_budget_is_not_given_within_it() {
        let source = "a b c";
        let lex = lexer::java::token_stream(source);
        let mut p = Parser::new(TokenSource::new(&lex.tokens, source), ParseMode::Full);

        let held: Vec<_> = std::iter::from_fn(vlie_runtime::depth::enter).collect();
        assert!(!try_declaration(&mut p, within_budget, |_| 1));
        drop(held);

        assert!(try_declaration(&mut p, within_budget, |_| 1));
        assert_eq!(p.current_text(), "a");
        let errors = p.finish().into_iter();
        assert_eq!(
            errors.filter(|e| matches!(e, Event::Error { .. })).count(),
            0
        );
    }

    #[test]
    fn a_run_without_a_declaration_is_read_once() {
        let source = "a b c d";
        let lex = lexer::java::token_stream(source);
        let mut p = Parser::new(TokenSource::new(&lex.tokens, source), ParseMode::Full);

        let mut reads = 0;
        for _ in 0..4 {
            let found = try_declaration(
                &mut p,
                |_| {
                    reads += 1;
                    false
                },
                |_| 3,
            );
            assert!(!found);
            p.bump();
        }

        assert_eq!(reads, 2, "once for the run and once for the token after it");
    }
}
