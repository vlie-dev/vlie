// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Skipping bodies in diet mode.

use vlie_common::SyntaxKind;

use super::Parser;
use crate::parser::ParseMode;
use crate::parser::marker::Marker;

/// Whether a Kotlin token can be the last token of an expression, so that a newline after
/// it may end the expression.
fn can_end_expression(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::INT_LITERAL
            | SyntaxKind::LONG_LITERAL
            | SyntaxKind::UINT_LITERAL
            | SyntaxKind::ULONG_LITERAL
            | SyntaxKind::FLOAT_LITERAL
            | SyntaxKind::DOUBLE_LITERAL
            | SyntaxKind::CHAR_LITERAL
            | SyntaxKind::STRING_LITERAL
            | SyntaxKind::TEXT_BLOCK
            | SyntaxKind::STRING_TEMPLATE_END
            | SyntaxKind::IDENT
            | SyntaxKind::R_PAREN
            | SyntaxKind::R_BRACKET
            | SyntaxKind::R_BRACE
            | SyntaxKind::GT
            | SyntaxKind::QUESTION
            | SyntaxKind::BANG_BANG
            | SyntaxKind::PLUS_PLUS
            | SyntaxKind::MINUS_MINUS
            | SyntaxKind::KT_THIS_KW
            | SyntaxKind::KT_SUPER_KW
            | SyntaxKind::KT_NULL_KW
            | SyntaxKind::KT_TRUE_KW
            | SyntaxKind::KT_FALSE_KW
            | SyntaxKind::KT_CLASS_KW
            | SyntaxKind::KT_BREAK_KW
            | SyntaxKind::KT_CONTINUE_KW
            | SyntaxKind::KT_RETURN_KW
    )
}

impl<'t> Parser<'t> {
    /// Returns `true` when the parser is in diet mode (body-skipping mode).
    ///
    /// A body kept in full inside a diet parse (a Kotlin `inline` function's) reports
    /// `false`, so every declaration inside it parses as it does in a full parse.
    #[inline]
    pub(crate) fn is_diet(&self) -> bool {
        self.mode == ParseMode::Diet && self.full_body_depth == 0
    }

    /// Run `f` with bodies kept in full even in diet mode.
    pub(crate) fn with_full_bodies<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        self.enter_full_bodies();
        let result = f(self);
        self.leave_full_bodies();
        result
    }

    /// Increment `full_body_depth` for explicit-stack drivers; pair with `leave_full_bodies`.
    pub(crate) fn enter_full_bodies(&mut self) {
        self.full_body_depth += 1;
    }

    /// Decrement `full_body_depth` entered by `enter_full_bodies`.
    pub(crate) fn leave_full_bodies(&mut self) {
        self.full_body_depth -= 1;
    }

    /// Skip a brace-delimited block in diet mode, emitting a `BLOCK_STUB` node.
    ///
    /// The current token must be `{`. The scan ends after its matching `}` or at EOF.
    pub(crate) fn diet_skip_block(&mut self) {
        debug_assert!(self.at(SyntaxKind::L_BRACE));
        let m = self.start();
        let mut depth: u32 = 0;
        loop {
            match self.current() {
                SyntaxKind::L_BRACE => {
                    depth += 1;
                    self.bump();
                }
                SyntaxKind::R_BRACE => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                    self.bump();
                    if depth == 0 {
                        break;
                    }
                }
                SyntaxKind::EOF => break,
                _ => self.bump(),
            }
        }
        m.complete(self, SyntaxKind::BLOCK_STUB);
    }

    /// Skip a Kotlin expression body (`= expr`) in diet mode, emitting an `EXPRESSION_BODY_STUB` node.
    ///
    /// Precondition: current token is `=`.
    pub(crate) fn diet_skip_expression_body(&mut self) {
        debug_assert!(self.at(SyntaxKind::EQ));
        let m = self.start();
        self.bump(); // =
        self.diet_skip_expression(m);
    }

    /// Skip a Kotlin expression after `=` or `by` into the open stub marker.
    ///
    /// The scan is balanced over `()`, `[]` and `{}` and ends where the full parser
    /// ends the expression: at a `;`, an unmatched closer, EOF, a declaration that an
    /// unclosed `(` or `[` runs into, or the start of a line when the expression is
    /// complete and the line's first token cannot continue it
    /// (see [`Parser::expression_ends_before_newline`]). Between braces only braces
    /// count, because the full parser ends a list left open there at the `}`.
    pub(crate) fn diet_skip_expression(&mut self, m: Marker) {
        if self.at_non_expr_declaration_keyword() || self.at_declaration_for_operand(false) {
            m.complete(self, SyntaxKind::EXPRESSION_BODY_STUB);
            return;
        }
        let mut paren_depth: u32 = 0;
        let mut bracket_depth: u32 = 0;
        let mut brace_depth: u32 = 0;
        // An expression can start on the next line with a token such as `object`.
        let start = self.pos;
        // `if (...)`, `while (...)`, `for (...)`, `when (...)` and `catch (...)` need a body
        // after their parenthesized header, so the `)` that closes one does not end an
        // expression.
        let mut header_pending = false;
        let mut in_header = false;
        let mut header_close: Option<usize> = None;
        loop {
            let top = paren_depth == 0 && bracket_depth == 0 && brace_depth == 0;
            let kind = self.current();
            match kind {
                SyntaxKind::EOF => break,
                SyntaxKind::R_PAREN if brace_depth == 0 && paren_depth == 0 => break,
                SyntaxKind::R_BRACKET if brace_depth == 0 && bracket_depth == 0 => break,
                SyntaxKind::R_BRACE if brace_depth == 0 => break,
                SyntaxKind::SEMICOLON if brace_depth == 0 => break,
                _ => {}
            }
            if !top && brace_depth == 0 && self.at_declaration_in_open_list() {
                break;
            }
            if top && self.pos != start {
                // A keyword that cannot start an expression ends it wherever it stands, as
                // the full parser leaves it to the enclosing declaration list. After `.`,
                // `?.` or `::` the full parser reads any keyword as a member name instead.
                let member_name = matches!(
                    self.source.kind_at(self.pos - 1),
                    SyntaxKind::DOT | SyntaxKind::SAFE_DOT | SyntaxKind::COLON_COLON
                );
                let after_header = header_close == Some(self.pos - 1)
                    || self.source.kind_at(self.pos - 1) == SyntaxKind::KT_ELSE_KW;
                if member_name
                    && crate::parser::kotlin::statements::declaration_on_new_line(self).is_some()
                {
                    break;
                }
                if !member_name
                    && (self.at_non_expr_declaration_keyword()
                        || self.at_declaration_for_operand(after_header))
                {
                    break;
                }
                if self.source.has_newline_before(self.pos)
                    && self.expression_ends_before_newline(header_close)
                {
                    break;
                }
            }
            match kind {
                SyntaxKind::L_BRACE => brace_depth += 1,
                SyntaxKind::R_BRACE => brace_depth -= 1,
                _ if brace_depth > 0 => {}
                SyntaxKind::L_PAREN => {
                    if top && header_pending {
                        in_header = true;
                    }
                    paren_depth += 1;
                }
                SyntaxKind::R_PAREN => {
                    paren_depth -= 1;
                    if paren_depth == 0 && in_header {
                        in_header = false;
                        header_close = Some(self.pos);
                    }
                }
                SyntaxKind::L_BRACKET => bracket_depth += 1,
                SyntaxKind::R_BRACKET => bracket_depth -= 1,
                _ => {}
            }
            header_pending = top
                && (matches!(
                    kind,
                    SyntaxKind::KT_IF_KW
                        | SyntaxKind::KT_WHILE_KW
                        | SyntaxKind::KT_FOR_KW
                        | SyntaxKind::KT_WHEN_KW
                ) || (kind == SyntaxKind::IDENT && self.current_text() == "catch"));
            self.bump();
        }
        m.complete(self, SyntaxKind::EXPRESSION_BODY_STUB);
    }

    /// Whether a declaration on its own line stands where an operand or branch body is required.
    fn at_declaration_for_operand(&self, body: bool) -> bool {
        (body
            || matches!(
                self.current(),
                SyntaxKind::KT_FUN_KW | SyntaxKind::KT_OBJECT_KW
            ))
            && crate::parser::kotlin::statements::declaration_on_new_line(self).is_some()
    }

    /// Whether a declaration starts at the current token, between a `(` or a `[` and its
    /// closer, and so shows that the closer is missing. The `val` that opens the subject
    /// of a `when` belongs there, and so does the function an operator takes as its
    /// operand.
    fn at_declaration_in_open_list(&self) -> bool {
        let previous = self.source.kind_at(self.pos - 1);
        let opens_when_subject = self.pos > 1
            && previous == SyntaxKind::L_PAREN
            && self.source.kind_at(self.pos - 2) == SyntaxKind::KT_WHEN_KW;
        if opens_when_subject {
            return false;
        }
        let awaits_operand = !can_end_expression(previous)
            && !matches!(
                previous,
                SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET | SyntaxKind::COMMA
            );
        match crate::parser::kotlin::statements::declaration_on_new_line(self) {
            Some(SyntaxKind::KT_FUN_KW) if awaits_operand => false,
            _ => crate::parser::kotlin::statements::at_declaration_after_unclosed_list(self),
        }
    }

    /// Whether an expression ends at the newline before the current token, as the full
    /// Kotlin parser ends it: the previous token can end an expression (an operator, `as`,
    /// `else` or an `if (...)` header still awaits an operand, as does a trailing `and`/`shl`-style infix name) and
    /// the current token is not one that continues an expression across a newline (a token
    /// accepted by `kotlin::newlines::is_continuation_op`, or `else`, `catch` or `finally`).
    fn expression_ends_before_newline(&self, header_close: Option<usize>) -> bool {
        debug_assert!(self.pos > 0);
        let prev = self.pos - 1;
        if !can_end_expression(self.source.kind_at(prev)) || header_close == Some(prev) {
            return false;
        }
        // `a and\n b`: a well-known infix function name at the end of a line waits for its
        // right operand.
        if self.source.kind_at(prev) == SyntaxKind::IDENT
            && prev > 0
            && can_end_expression(self.source.kind_at(prev - 1))
            && matches!(
                self.source.text_at(prev),
                "and" | "or" | "xor" | "shl" | "shr" | "ushr" | "to" | "until" | "downTo" | "step"
            )
        {
            return false;
        }
        let current = self.current();
        !(crate::parser::kotlin::newlines::is_continuation_op(current)
            || current == SyntaxKind::KT_ELSE_KW
            || (current == SyntaxKind::IDENT && matches!(self.current_text(), "catch" | "finally")))
    }

    /// Returns `true` when the current token is a hard Kotlin declaration
    /// keyword that can never start an expression (so an empty expression body
    /// like `fun f() =\nval x = 1` ends immediately in diet mode, matching full
    /// mode).
    fn at_non_expr_declaration_keyword(&self) -> bool {
        matches!(
            self.current(),
            SyntaxKind::KT_VAL_KW
                | SyntaxKind::KT_VAR_KW
                | SyntaxKind::KT_CLASS_KW
                | SyntaxKind::KT_INTERFACE_KW
                | SyntaxKind::KT_TYPEALIAS_KW
                | SyntaxKind::IMPORT_KW
                | SyntaxKind::PACKAGE_KW
        )
    }
}
