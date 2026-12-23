// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Kotlin newline significance — continuation operators and helpers.
//
// Kotlin uses significant newlines: a newline terminates an expression unless
// the next token is a "continuation operator" (one that can only appear as an
// infix/postfix, never as the start of a new statement). This module defines
// which operators allow continuation across newlines.
//
// Reference: the Kotlin compiler's `KotlinExpressionParsing.java`.

use vlie_common::SyntaxKind;

use crate::parser::core::Parser;

/// Returns `true` if `kind` is a continuation operator that allows an expression
/// to span across a newline boundary.
///
/// These are operators that cannot start a new expression/statement, so seeing
/// them after a newline means the previous expression continues.
///
/// **Included:**
/// - `DOT` (`.`) — member access
/// - `SAFE_DOT` (`?.`) — safe access
/// - `COLON` (`:`) — type annotation in some contexts
/// - `KT_AS_KW` (`as`) — type cast
/// - `KT_AS_SAFE_KW` (`as?`) — safe type cast
/// - `ELVIS` (`?:`) — elvis operator
/// - `AMP_AMP` (`&&`) — logical and
/// - `PIPE_PIPE` (`||`) — logical or
///
/// **Explicitly excluded:**
/// - `KT_IN_KW`, `KT_NOT_IN` — would break `when` entry conditions
/// - `KT_IS_KW`, `KT_NOT_IS` — same reason
/// - `COLON_COLON` (`::`) — starts a new callable reference expression
/// - Arithmetic operators (`+`, `-`, `*`, `/`, `%`) — newline terminates
/// - `L_PAREN`, `L_BRACE`, `L_BRACKET` — only continue on same line
#[inline]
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
    /// Check if the current expression should stop because of a significant
    /// newline before a non-continuation token.
    ///
    /// Returns `true` when:
    /// 1. Newlines are significant (not inside `()`, `[]`, `<>`, or lambda param `{}`).
    /// 2. There IS a newline in trivia before the current token.
    /// 3. The current token is NOT a continuation operator.
    ///
    /// Used by the Kotlin Pratt expression loop to decide whether to keep
    /// parsing infix/postfix operators or to terminate the expression.
    #[inline]
    pub fn interrupted_with_newline(&self) -> bool {
        self.at_newline_boundary() && !is_continuation_op(self.current())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer;
    use crate::parser::core::Parser;
    use crate::parser::token_source::TokenSource;

    /// Helper: lex Kotlin source, create a parser, advance `n` meaningful tokens,
    /// then return `interrupted_with_newline()` at that position.
    fn check_interrupted(source: &str, advance: usize) -> bool {
        let lex_output = lexer::kotlin::token_stream(source);
        let token_source = TokenSource::new(&lex_output.tokens, source);
        let mut p = Parser::new(token_source, crate::parser::ParseMode::Full);
        for _ in 0..advance {
            p.bump();
        }
        p.interrupted_with_newline()
    }

    /// Helper: lex Kotlin source, create a parser, disable newlines,
    /// advance `n` meaningful tokens, then return `interrupted_with_newline()`.
    fn check_interrupted_disabled(source: &str, advance: usize) -> bool {
        let lex_output = lexer::kotlin::token_stream(source);
        let token_source = TokenSource::new(&lex_output.tokens, source);
        let mut p = Parser::new(token_source, crate::parser::ParseMode::Full);
        p.disable_newlines();
        for _ in 0..advance {
            p.bump();
        }
        p.interrupted_with_newline()
    }

    #[test]
    fn continuation_ops_are_recognized() {
        assert!(is_continuation_op(SyntaxKind::DOT));
        assert!(is_continuation_op(SyntaxKind::SAFE_DOT));
        assert!(is_continuation_op(SyntaxKind::COLON));
        assert!(is_continuation_op(SyntaxKind::KT_AS_KW));
        assert!(is_continuation_op(SyntaxKind::KT_AS_SAFE_KW));
        assert!(is_continuation_op(SyntaxKind::ELVIS));
        assert!(is_continuation_op(SyntaxKind::AMP_AMP));
        assert!(is_continuation_op(SyntaxKind::PIPE_PIPE));
    }

    #[test]
    fn excluded_ops_are_not_continuation() {
        // Arithmetic
        assert!(!is_continuation_op(SyntaxKind::PLUS));
        assert!(!is_continuation_op(SyntaxKind::MINUS));
        assert!(!is_continuation_op(SyntaxKind::STAR));
        assert!(!is_continuation_op(SyntaxKind::SLASH));
        assert!(!is_continuation_op(SyntaxKind::PERCENT));

        // Excluded keywords
        assert!(!is_continuation_op(SyntaxKind::KT_IN_KW));
        assert!(!is_continuation_op(SyntaxKind::KT_IS_KW));

        // Brackets (continue only on same line)
        assert!(!is_continuation_op(SyntaxKind::L_PAREN));
        assert!(!is_continuation_op(SyntaxKind::L_BRACE));
        assert!(!is_continuation_op(SyntaxKind::L_BRACKET));

        // COLON_COLON starts new expression
        assert!(!is_continuation_op(SyntaxKind::COLON_COLON));
    }

    #[test]
    fn eof_is_not_continuation() {
        assert!(!is_continuation_op(SyntaxKind::EOF));
    }

    // === Integration tests: interrupted_with_newline with real lexer ===

    #[test]
    fn dot_continues_across_newline() {
        // `a\n.b` — after bumping `a`, current is `.` (DOT) which is a continuation op
        // Token stream: IDENT("a") NEWLINE DOT IDENT("b")
        // Meaningful: IDENT("a"), DOT, IDENT("b")
        // After bumping 1 (past "a"), current = DOT, has newline before → NOT interrupted
        assert!(!check_interrupted("a\n.b", 1));
    }

    #[test]
    fn safe_access_continues_across_newline() {
        // `a\n?.b` — SAFE_DOT is a continuation op
        assert!(!check_interrupted("a\n?.b", 1));
    }

    #[test]
    fn elvis_continues_across_newline() {
        // `a\n?: b` — ELVIS is continuation op
        assert!(!check_interrupted("a\n?: b", 1));
    }

    #[test]
    fn and_and_continues_across_newline() {
        // `a\n&& b` — AMP_AMP is continuation op
        assert!(!check_interrupted("a\n&& b", 1));
    }

    #[test]
    fn or_or_continues_across_newline() {
        // `a\n|| b` — PIPE_PIPE is continuation op
        assert!(!check_interrupted("a\n|| b", 1));
    }

    #[test]
    fn colon_continues_across_newline() {
        assert!(!check_interrupted("a\n: b", 1));
    }

    #[test]
    fn as_continues_across_newline() {
        assert!(!check_interrupted("a\nas B", 1));
    }

    #[test]
    fn as_safe_continues_across_newline() {
        assert!(!check_interrupted("a\nas? B", 1));
    }

    #[test]
    fn continuation_operator_before_newline_keeps_expression_open() {
        // `a <op>\n b`: a newline after the operator never ends the expression,
        // so one expression node spans the whole source.
        for src in [
            "a.\nb", "a?.\nb", "a as\nB", "a as?\nB", "a ?:\nb", "a &&\nb", "a ||\nb",
        ] {
            let parse = crate::parser::parse_kotlin_expr(src);
            let root = crate::parser::SyntaxNode::new_root(parse.green().clone());
            let expr = root.children().next().expect("expression node");
            assert_eq!(expr.text().to_string(), src, "{src:?}");
            assert!(parse.ok(), "{src:?}");
        }
    }

    #[test]
    fn leading_logical_and_or_continue_across_newline() {
        assert!(!check_interrupted("a\n&& b", 1));
        assert!(!check_interrupted("a\n|| b", 1));
    }

    #[test]
    fn plus_breaks_at_newline() {
        // `a\n+b` — PLUS is not continuation op → interrupted
        assert!(check_interrupted("a\n+b", 1));
    }

    #[test]
    fn in_keyword_breaks_at_newline() {
        // `a\nin range` — IN_KW excluded → interrupted
        assert!(check_interrupted("a\nin range", 1));
    }

    #[test]
    fn is_keyword_breaks_at_newline() {
        // `a\nis Type` — IS_KW excluded → interrupted
        assert!(check_interrupted("a\nis Type", 1));
    }

    #[test]
    fn paren_breaks_at_newline() {
        // `a\n(b)` — L_PAREN not continuation → interrupted
        assert!(check_interrupted("a\n(b)", 1));
    }

    #[test]
    fn brace_breaks_at_newline() {
        // `a\n{ x }` — L_BRACE not continuation → interrupted
        assert!(check_interrupted("a\n{ x }", 1));
    }

    #[test]
    fn no_newline_never_interrupted() {
        // `a .b` — no newline, so at_newline_boundary is false → not interrupted
        assert!(!check_interrupted("a + b", 1));
    }

    #[test]
    fn disabled_newlines_suppresses_interruption() {
        // `a\n+b` with newlines disabled (inside parens) → not interrupted
        assert!(!check_interrupted_disabled("a\n+b", 1));
    }
}
