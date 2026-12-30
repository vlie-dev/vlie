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

    #[test]
    fn a_colon_continues_and_the_end_of_the_file_does_not() {
        assert!(is_continuation_op(SyntaxKind::COLON));
        assert!(!is_continuation_op(SyntaxKind::EOF));
    }
}
