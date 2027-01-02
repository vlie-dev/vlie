// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Skipping Kotlin expression bodies in diet mode.

use vlie_syntax::parser::core::Parser;
use vlie_syntax::parser::marker::Marker;
use vlie_syntax_kind::SyntaxKind;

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

/// Skip a Kotlin expression body (`= expr`) in diet mode, emitting an `EXPRESSION_BODY_STUB` node.
///
/// Precondition: current token is `=`.
pub(crate) fn diet_skip_expression_body(p: &mut Parser) {
    debug_assert!(p.at(SyntaxKind::EQ));
    let m = p.start();
    p.bump(); // =
    diet_skip_expression(p, m);
}

/// Skip a Kotlin expression after `=` or `by` into the open stub marker.
///
/// The scan is balanced over `()`, `[]` and `{}` and ends where the full parser
/// ends the expression: at a `;`, an unmatched closer, EOF, a declaration that an
/// unclosed `(` or `[` runs into, or the start of a line when the expression is
/// complete and the line's first token cannot continue it
/// (see [`expression_ends_before_newline`]). Between braces only braces
/// count, because the full parser ends a list left open there at the `}`.
pub(crate) fn diet_skip_expression(p: &mut Parser, m: Marker) {
    if at_non_expr_declaration_keyword(p) || at_declaration_for_operand(p, false) {
        m.complete(p, SyntaxKind::EXPRESSION_BODY_STUB);
        return;
    }
    let mut paren_depth: u32 = 0;
    let mut bracket_depth: u32 = 0;
    let mut brace_depth: u32 = 0;
    // An expression can start on the next line with a token such as `object`.
    let start = p.current_pos();
    // `if (...)`, `while (...)`, `for (...)`, `when (...)` and `catch (...)` need a body
    // after their parenthesized header, so the `)` that closes one does not end an
    // expression.
    let mut header_pending = false;
    let mut in_header = false;
    let mut header_close: Option<usize> = None;
    loop {
        let top = paren_depth == 0 && bracket_depth == 0 && brace_depth == 0;
        let kind = p.current();
        match kind {
            SyntaxKind::EOF => break,
            SyntaxKind::R_PAREN if brace_depth == 0 && paren_depth == 0 => break,
            SyntaxKind::R_BRACKET if brace_depth == 0 && bracket_depth == 0 => break,
            SyntaxKind::R_BRACE if brace_depth == 0 => break,
            SyntaxKind::SEMICOLON if brace_depth == 0 => break,
            _ => {}
        }
        if !top && brace_depth == 0 && at_declaration_in_open_list(p) {
            break;
        }
        let pos = p.current_pos();
        if top && pos != start {
            // A keyword that cannot start an expression ends it wherever it stands, as
            // the full parser leaves it to the enclosing declaration list. After `.`,
            // `?.` or `::` the full parser reads any keyword as a member name instead.
            let member_name = matches!(
                p.kind_at(pos - 1),
                SyntaxKind::DOT | SyntaxKind::SAFE_DOT | SyntaxKind::COLON_COLON
            );
            let after_header =
                header_close == Some(pos - 1) || p.kind_at(pos - 1) == SyntaxKind::KT_ELSE_KW;
            if member_name
                && (crate::statements::declaration_on_new_line(p).is_some()
                    || (p.has_newline_before_nth(0) && at_non_expr_declaration_keyword(p)))
            {
                break;
            }
            if !member_name
                && (at_non_expr_declaration_keyword(p)
                    || at_declaration_for_operand(p, after_header))
            {
                break;
            }
            if p.has_newline_before(pos) && expression_ends_before_newline(p, header_close) {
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
                    header_close = Some(pos);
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
            ) || (kind == SyntaxKind::IDENT && p.current_text() == "catch"));
        p.bump();
    }
    m.complete(p, SyntaxKind::EXPRESSION_BODY_STUB);
}

/// Whether a declaration on its own line stands where an operand or branch body is required.
fn at_declaration_for_operand(p: &Parser, body: bool) -> bool {
    (body
        || matches!(
            p.current(),
            SyntaxKind::KT_FUN_KW | SyntaxKind::KT_OBJECT_KW
        ))
        && crate::statements::declaration_on_new_line(p).is_some()
}

/// Whether a declaration starts at the current token, between a `(` or a `[` and its
/// closer, and so shows that the closer is missing. The `val` that opens the subject
/// of a `when` belongs there, and so does the function an operator takes as its
/// operand.
fn at_declaration_in_open_list(p: &Parser) -> bool {
    let pos = p.current_pos();
    let previous = p.kind_at(pos - 1);
    let opens_when_subject =
        pos > 1 && previous == SyntaxKind::L_PAREN && p.kind_at(pos - 2) == SyntaxKind::KT_WHEN_KW;
    if opens_when_subject {
        return false;
    }
    let awaits_operand = !can_end_expression(previous)
        && !matches!(
            previous,
            SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET | SyntaxKind::COMMA
        );
    match crate::statements::declaration_on_new_line(p) {
        Some(SyntaxKind::KT_FUN_KW) if awaits_operand => false,
        _ => crate::statements::at_declaration_after_unclosed_list(p),
    }
}

/// Whether an expression ends at the newline before the current token, as the full
/// Kotlin parser ends it: the previous token can end an expression (an operator, `as`,
/// `else` or an `if (...)` header still awaits an operand, as does a trailing `and`/`shl`-style
/// infix name) and the current token is not one that continues an expression across a newline
/// (a token accepted by `newlines::is_continuation_op`, or `else`, `catch` or `finally`).
fn expression_ends_before_newline(p: &Parser, header_close: Option<usize>) -> bool {
    let pos = p.current_pos();
    debug_assert!(pos > 0);
    let prev = pos - 1;
    if !can_end_expression(p.kind_at(prev)) || header_close == Some(prev) {
        return false;
    }
    // `a and\n b`: a well-known infix function name at the end of a line waits for its
    // right operand.
    if p.kind_at(prev) == SyntaxKind::IDENT
        && prev > 0
        && can_end_expression(p.kind_at(prev - 1))
        && matches!(
            p.text_at(prev),
            "and" | "or" | "xor" | "shl" | "shr" | "ushr" | "to" | "until" | "downTo" | "step"
        )
    {
        return false;
    }
    let current = p.current();
    !(crate::newlines::is_continuation_op(current)
        || current == SyntaxKind::KT_ELSE_KW
        || (current == SyntaxKind::IDENT && matches!(p.current_text(), "catch" | "finally")))
}

/// Returns `true` when the current token is a hard Kotlin declaration
/// keyword that can never start an expression (so an empty expression body
/// like `fun f() =\nval x = 1` ends immediately in diet mode, matching full
/// mode).
fn at_non_expr_declaration_keyword(p: &Parser) -> bool {
    matches!(
        p.current(),
        SyntaxKind::KT_VAL_KW
            | SyntaxKind::KT_VAR_KW
            | SyntaxKind::KT_CLASS_KW
            | SyntaxKind::KT_INTERFACE_KW
            | SyntaxKind::KT_TYPEALIAS_KW
            | SyntaxKind::KT_PACKAGE_KW
    )
}
