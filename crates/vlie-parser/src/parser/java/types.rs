// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#[path = "types/driver.rs"]
mod driver;
#[path = "types/00_prelude.rs"]
mod s00_prelude;
#[path = "types/01_type_arguments.rs"]
mod s01_type_arguments;
#[path = "types/02_type_parameters.rs"]
mod s02_type_parameters;
#[path = "types/03_speculation.rs"]
mod s03_speculation;

pub(crate) use s00_prelude::*;
pub(crate) use s01_type_arguments::*;
pub(crate) use s02_type_parameters::*;
pub(crate) use s03_speculation::*;

#[cfg(test)]
mod tests {
    use vlie_common::SyntaxKind;

    use crate::lexer;
    use crate::parser::ParseMode;
    use crate::parser::core::Parser;
    use crate::parser::token_source::TokenSource;

    use super::parameterized_type_operand_at;

    #[test]
    fn java_type_argument_probe_rolls_back() {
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
        ] {
            let lex = lexer::java::token_stream(source);
            let tokens = TokenSource::new(&lex.tokens, source);
            let mut parser = Parser::new(tokens, ParseMode::Full);
            assert_eq!(
                parameterized_type_operand_at(&mut parser, 1),
                matched,
                "{source}"
            );
            assert_eq!(parser.current_token_start(), 0, "{source}");
            assert_eq!(parser.nth(1), SyntaxKind::LT, "{source}");
            assert!(parser.finish().is_empty(), "{source}");
        }
    }
}
