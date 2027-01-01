// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a `(` opens: a cast, a lambda's parameters, a `yield` value or an
//! expression.

use vlie_syntax_kind::SyntaxKind;

use super::{annotations_end, is_name_like, is_primitive, is_primitive_or_void};
use vlie_syntax::parser::core::Parser;

/// What a `(` in expression position opens.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ParensKind {
    Cast,
    Lambda,
    Expression,
}

/// Classify the `(` at the cursor from the tokens after it, as javac's
/// `JavacParser.analyzeParens` does: a type followed by `)` and an operand is
/// a cast, a parameter declaration or `name) ->` is a lambda, and any token
/// that can start neither, such as a literal or an operator, makes the
/// parentheses an expression. Whether the `->` or the operand follows is the
/// chosen rule's to report.
pub(crate) fn classify_parens(p: &Parser) -> ParensKind {
    let mut depth = 0i32;
    let mut is_type = false;
    let mut default = ParensKind::Expression;
    let mut i = 0usize;
    loop {
        let next = p.nth(i + 1);
        match p.nth(i) {
            SyntaxKind::COMMA => is_type = true,
            SyntaxKind::EXTENDS_KW | SyntaxKind::SUPER_KW | SyntaxKind::DOT | SyntaxKind::AMP => {}
            SyntaxKind::QUESTION => {
                if matches!(next, SyntaxKind::EXTENDS_KW | SyntaxKind::SUPER_KW) {
                    is_type = true;
                }
            }
            kind if is_primitive_or_void(kind) => {
                if next == SyntaxKind::R_PAREN {
                    if p.nth(i + 2) == SyntaxKind::ARROW && !p.no_inferred_lambda() {
                        return ParensKind::Lambda;
                    }
                    return ParensKind::Cast;
                } else if is_name_like(next) {
                    return ParensKind::Lambda;
                }
            }
            SyntaxKind::L_PAREN => {
                if i != 0 {
                    return ParensKind::Expression;
                } else if next == SyntaxKind::R_PAREN {
                    return ParensKind::Lambda;
                }
            }
            SyntaxKind::R_PAREN => {
                return if is_type || is_cast_operand_start(next) {
                    ParensKind::Cast
                } else {
                    default
                };
            }
            kind if is_name_like(kind) => {
                if is_name_like(next) {
                    return ParensKind::Lambda;
                } else if next == SyntaxKind::R_PAREN && p.nth(i + 2) == SyntaxKind::ARROW {
                    return if p.no_inferred_lambda() {
                        ParensKind::Expression
                    } else {
                        ParensKind::Lambda
                    };
                } else if depth == 0 && next == SyntaxKind::COMMA {
                    default = ParensKind::Lambda;
                }
                is_type = false;
            }
            SyntaxKind::FINAL_KW | SyntaxKind::ELLIPSIS => return ParensKind::Lambda,
            SyntaxKind::AT => {
                is_type = true;
                // An annotation with no name is its `@` alone.
                i = annotations_end(p, i)
                    .filter(|&end| end > i)
                    .unwrap_or(i + 1);
                continue;
            }
            SyntaxKind::L_BRACKET => {
                if next != SyntaxKind::R_BRACKET {
                    return ParensKind::Expression;
                }
                match p.nth(i + 2) {
                    after if is_name_like(after) => return ParensKind::Lambda,
                    SyntaxKind::R_PAREN
                        if p.nth(i + 3) == SyntaxKind::ARROW && !p.no_inferred_lambda() =>
                    {
                        return ParensKind::Lambda;
                    }
                    SyntaxKind::R_PAREN | SyntaxKind::AMP => return ParensKind::Cast,
                    _ => {
                        is_type = true;
                        i += 1;
                    }
                }
            }
            SyntaxKind::LT => depth += 1,
            closer @ (SyntaxKind::GT | SyntaxKind::GT_GT | SyntaxKind::GT_GT_GT) => {
                depth -= match closer {
                    SyntaxKind::GT_GT_GT => 3,
                    SyntaxKind::GT_GT => 2,
                    _ => 1,
                };
                if depth == 0 {
                    let after = p.nth(i + 2);
                    if next == SyntaxKind::R_PAREN
                        && after == SyntaxKind::ARROW
                        && !p.no_inferred_lambda()
                    {
                        return ParensKind::Lambda;
                    } else if matches!(next, SyntaxKind::R_PAREN | SyntaxKind::AMP) {
                        return ParensKind::Cast;
                    } else if (is_name_like(next) && after == SyntaxKind::COMMA)
                        || (is_name_like(next)
                            && after == SyntaxKind::R_PAREN
                            && p.nth(i + 3) == SyntaxKind::ARROW)
                        || next == SyntaxKind::ELLIPSIS
                    {
                        return ParensKind::Lambda;
                    }
                    is_type = true;
                } else if depth < 0 {
                    return ParensKind::Expression;
                }
            }
            _ => return default,
        }
        i += 1;
    }
}

/// Whether `kind` after `(Type)` makes it a cast (JLS 15.16): `+`, `-`, `++`
/// and `--` don't, because the parentheses may hold an operand of theirs.
fn is_cast_operand_start(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::BANG
            | SyntaxKind::TILDE
            | SyntaxKind::L_PAREN
            | SyntaxKind::THIS_KW
            | SyntaxKind::SUPER_KW
            | SyntaxKind::INT_LITERAL
            | SyntaxKind::LONG_LITERAL
            | SyntaxKind::FLOAT_LITERAL
            | SyntaxKind::DOUBLE_LITERAL
            | SyntaxKind::CHAR_LITERAL
            | SyntaxKind::STRING_LITERAL
            | SyntaxKind::TEXT_BLOCK
            | SyntaxKind::BOOL_LITERAL
            | SyntaxKind::NULL_LITERAL
            | SyntaxKind::NEW_KW
            | SyntaxKind::SWITCH_KW
    ) || is_name_like(kind)
        || is_primitive_or_void(kind)
}

/// Whether `yield` at the cursor starts a `yield` statement rather than a
/// statement that names a variable, a method or a label `yield`, by the tokens
/// javac's parser accepts after it (`JavacParser.blockStatement`).
pub(crate) fn looks_like_yield_stmt(p: &Parser) -> bool {
    match p.nth(1) {
        SyntaxKind::PLUS
        | SyntaxKind::MINUS
        | SyntaxKind::STRING_LITERAL
        | SyntaxKind::TEXT_BLOCK
        | SyntaxKind::CHAR_LITERAL
        | SyntaxKind::INT_LITERAL
        | SyntaxKind::LONG_LITERAL
        | SyntaxKind::FLOAT_LITERAL
        | SyntaxKind::DOUBLE_LITERAL
        | SyntaxKind::BOOL_LITERAL
        | SyntaxKind::NULL_LITERAL
        | SyntaxKind::IDENT
        | SyntaxKind::NEW_KW
        | SyntaxKind::SWITCH_KW
        | SyntaxKind::THIS_KW
        | SyntaxKind::SUPER_KW
        | SyntaxKind::BANG
        | SyntaxKind::TILDE
        | SyntaxKind::VOID_KW
        // Not a statement, but no other statement is meant either.
        | SyntaxKind::SEMICOLON => true,
        // `yield ++x;` yields a pre-increment, while `yield++;` increments a
        // variable named `yield`: only a `;` after the operator decides.
        SyntaxKind::PLUS_PLUS | SyntaxKind::MINUS_MINUS => p.nth(2) != SyntaxKind::SEMICOLON,
        SyntaxKind::L_PAREN => parenthesized_yield_value(p),
        kind => is_primitive(kind),
    }
}

/// Whether the `(` after `yield` opens a value rather than the arguments of a
/// call: it holds something, with no comma outside nested parentheses and type
/// arguments, or an `->` follows its `)`.
fn parenthesized_yield_value(p: &Parser) -> bool {
    let Some(close) = p.closing_paren(1) else {
        return true;
    };
    if p.nth(close + 1) == SyntaxKind::ARROW {
        return true;
    }
    let mut in_type_args = false;
    let mut next = 2;
    while next < close {
        match p.nth(next) {
            SyntaxKind::COMMA if !in_type_args => return false,
            SyntaxKind::LT => in_type_args = true,
            SyntaxKind::GT => in_type_args = false,
            SyntaxKind::L_PAREN => next = p.closing_paren(next).unwrap_or(next),
            _ => {}
        }
        next += 1;
    }
    close > 2
}
