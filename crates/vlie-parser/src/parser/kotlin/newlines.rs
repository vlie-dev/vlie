// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which binary operators let a Kotlin expression span a line break.
//!
//! A line break after a binary operator never ends the expression, whichever
//! operator it is: the grammar allows `{NL}` before every right operand, so the
//! Pratt loop parses the operand without looking for a break. A break before
//! the operator ends the expression unless the operator is one of the few that
//! can't start a statement. This module owns that set, kotlinc's
//! `ALLOW_NEWLINE_OPERATIONS`.

use vlie_common::SyntaxKind;

use crate::parser::core::Parser;

/// Whether an operator that starts a line continues the expression above it.
///
/// `==`, `<`, `*` and `..` don't, so a line that starts with one is a syntax
/// error, and `+`, `-`, `in`, `is`, `::` and the brackets don't because each
/// starts an expression or a `when` condition of its own.
pub(crate) fn is_continuation_op(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::DOT
            | SyntaxKind::SAFE_DOT
            | SyntaxKind::COLON
            | SyntaxKind::KT_AS_KW
            | SyntaxKind::KT_AS_SAFE_KW
            | SyntaxKind::ELVIS
            | SyntaxKind::AMP_AMP
            | SyntaxKind::PIPE_PIPE
    )
}

impl Parser<'_> {
    /// Whether a significant line break before the current token ends the
    /// expression being parsed.
    pub(crate) fn interrupted_with_newline(&self) -> bool {
        self.at_newline_boundary() && !is_continuation_op(self.current())
    }
}

#[cfg(test)]
mod tests {
    use vlie_common::SyntaxKind;

    use super::is_continuation_op;
    use crate::parser::{AstNode, ParseMode, parse_kotlin};

    /// The kinds of the statements in `fun f() { source }`.
    fn statements(source: &str) -> Vec<SyntaxKind> {
        let parse = parse_kotlin(&format!("fun f() {{ {source} }}"), ParseMode::Full);
        let tree = parse.tree();
        let block = tree
            .syntax()
            .descendants()
            .find(|n| n.kind() == SyntaxKind::KT_BLOCK)
            .expect("the function has a body");
        block.children().map(|n| n.kind()).collect()
    }

    /// Every binary operator, and whether kotlinc 2.4.20 lets it start a line.
    #[test]
    fn a_break_after_any_operator_continues_and_before_only_some() {
        let operators = [
            ("?:", true),
            ("&&", true),
            ("||", true),
            ("as", true),
            ("as?", true),
            ("==", false),
            ("!=", false),
            ("===", false),
            ("!==", false),
            ("<", false),
            ("<=", false),
            (">", false),
            (">=", false),
            ("+", false),
            ("-", false),
            ("*", false),
            ("/", false),
            ("%", false),
            ("..", false),
            ("..<", false),
            ("in", false),
            ("!in", false),
            ("is", false),
            ("!is", false),
        ];
        for (operator, continues) in operators {
            let after = statements(&format!("a {operator}\n b"));
            assert_eq!(after.len(), 1, "break after {operator}: {after:?}");
            let before = statements(&format!("a\n {operator} b"));
            assert_eq!(
                before.len() == 1,
                continues,
                "break before {operator}: {before:?}"
            );
            let bracketed = statements(&format!("(a\n {operator} b)"));
            assert_eq!(
                bracketed.len(),
                1,
                "in parentheses {operator}: {bracketed:?}"
            );
        }
    }

    #[test]
    fn selectors_continue_and_brackets_do_not() {
        for (source, count) in [
            ("a\n.b", 1),
            ("a\n?.b", 1),
            ("a.\nb", 1),
            ("a?.\nb", 1),
            ("a\n(b)", 2),
            ("a\n::b", 2),
            ("a\n{ b }", 2),
        ] {
            let kinds = statements(source);
            assert_eq!(kinds.len(), count, "input: {source:?}: {kinds:?}");
        }
    }

    #[test]
    fn a_colon_continues_and_the_end_of_the_file_does_not() {
        assert!(is_continuation_op(SyntaxKind::COLON));
        assert!(!is_continuation_op(SyntaxKind::EOF));
    }

    /// REQ-8116: a newline in `${ }` ends the expression unless parentheses
    /// around the string make it whitespace.
    #[test]
    fn an_interpolation_reads_newlines_as_the_code_around_its_string_does() {
        for (source, valid) in [
            ("\"${a\n + b}\"", false),
            ("(\"${a\n + b}\")", true),
            ("\"${(a\n + b)}\"", true),
            ("\"${\n a +\n b\n}\"", true),
            ("\"${a\n .b()\n}\"", true),
        ] {
            let parse = parse_kotlin(&format!("fun f() {{ {source} }}"), ParseMode::Full);
            assert_eq!(parse.errors().is_empty(), valid, "input: {source:?}");
        }
    }
}
