// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_lexing::lexer;
    use vlie_syntax::parser::ParseMode;
    use vlie_syntax::parser::core::Parser;
    use vlie_syntax::parser::token_source::TokenSource;

    use vlie_parser_java::lookahead::angles::parameterized_type_operand_at;

    #[test]
    fn type_arguments_need_an_exact_closer_and_a_suffix() {
        // javac 25 compiles the references, shifts, and lone comparison.
        // It parses the comparison chains as operators and rejects a
        // relational operator's boolean left operand during attribution.
        for (source, matched) in [
            ("Box<T>::new", true),
            ("Box<List<T>>::new", true),
            ("Box<List<List<T>>>::new", true),
            ("a < b > c", false),
            ("a < b >> c[0]", false),
            ("a < b >>> c[0]", false),
            ("a < b < c >> d", false),
            ("a < b < c < d >>> e", false),
            ("a < b", false),
            // A comparison ahead of a reference in one argument list: the
            // scan of the first `<` answers for the second too.
            ("a < b, Box<T>::new", false),
        ] {
            let lex = lexer::java::token_stream(source);
            let tokens = TokenSource::new(&lex.tokens, source);
            let parser = Parser::new(tokens, ParseMode::Full);
            assert_eq!(
                parameterized_type_operand_at(&parser, 1),
                matched,
                "{source}"
            );
        }
    }
}
