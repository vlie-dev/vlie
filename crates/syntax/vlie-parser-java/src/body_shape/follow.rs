// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which tokens can stand next to each other in a well-formed body.

use vlie_syntax_kind::SyntaxKind::{self, *};

use crate::lookahead::{is_modifier_keyword, is_primitive, is_primitive_or_void};

pub(super) fn starts_only_statement(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        IF_KW
            | ELSE_KW
            | FOR_KW
            | WHILE_KW
            | DO_KW
            | TRY_KW
            | RETURN_KW
            | THROW_KW
            | BREAK_KW
            | CONTINUE_KW
            | ASSERT_KW
    )
}

/// Whether `kind` after `previous` opens a level of nesting that no bracket
/// shows.
pub(super) fn nests_without_bracket(previous: SyntaxKind, kind: SyntaxKind) -> bool {
    matches!(
        kind,
        IF_KW | ELSE_KW | WHILE_KW | FOR_KW | DO_KW | QUESTION | ARROW | BANG | TILDE
    ) || (kind == EQ && previous == IDENT)
        || (matches!(kind, PLUS | MINUS | PLUS_PLUS | MINUS_MINUS) && !ends_operand(previous))
}

pub(super) fn is_literal(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        INT_LITERAL
            | LONG_LITERAL
            | FLOAT_LITERAL
            | DOUBLE_LITERAL
            | CHAR_LITERAL
            | STRING_LITERAL
            | TEXT_BLOCK
            | BOOL_LITERAL
            | NULL_LITERAL
    )
}

fn ends_operand(kind: SyntaxKind) -> bool {
    is_literal(kind)
        || matches!(
            kind,
            IDENT | R_PAREN | R_BRACKET | R_BRACE | THIS_KW | SUPER_KW | CLASS_KW
        )
}

fn is_binary_operator(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        PLUS | MINUS
            | STAR
            | SLASH
            | PERCENT
            | AMP
            | PIPE
            | CARET
            | AMP_AMP
            | PIPE_PIPE
            | EQ_EQ
            | BANG_EQ
            | LT
            | LT_EQ
            | GT_EQ
            | LT_LT
            | EQ
            | PLUS_EQ
            | MINUS_EQ
            | STAR_EQ
            | SLASH_EQ
            | PERCENT_EQ
            | AMP_EQ
            | PIPE_EQ
            | CARET_EQ
            | LT_LT_EQ
            | GT_GT_EQ
            | GT_GT_GT_EQ
    )
}

/// Whether `kind` can start an operand of an expression.
pub(super) fn starts_operand(kind: SyntaxKind) -> bool {
    is_literal(kind)
        || is_primitive_or_void(kind)
        || matches!(
            kind,
            IDENT
                | THIS_KW
                | SUPER_KW
                | NEW_KW
                | SWITCH_KW
                | L_PAREN
                | PLUS
                | MINUS
                | PLUS_PLUS
                | MINUS_MINUS
                | BANG
                | TILDE
        )
}

/// Whether `kind` can come after a complete operand or type.
pub(super) fn follows_operand(kind: SyntaxKind) -> bool {
    is_binary_operator(kind)
        || matches!(
            kind,
            GT | GT_GT
                | GT_GT_GT
                | PLUS_PLUS
                | MINUS_MINUS
                | DOT
                | COLON_COLON
                | QUESTION
                | COLON
                | COMMA
                | SEMICOLON
                | R_PAREN
                | R_BRACKET
                | R_BRACE
                | L_BRACKET
                | INSTANCEOF_KW
                | ARROW
        )
}

/// Whether `kind` can start a statement or a member.
fn starts_statement(kind: SyntaxKind) -> bool {
    starts_operand(kind) && !matches!(kind, PLUS | MINUS | BANG | TILDE)
        || starts_only_statement(kind)
        || is_modifier_keyword(kind)
        || matches!(
            kind,
            SEMICOLON
                | L_BRACE
                | R_BRACE
                | AT
                | LT
                | CLASS_KW
                | INTERFACE_KW
                | ENUM_KW
                | CASE_KW
                | DEFAULT_KW
        )
}

/// Whether a well-formed body can have `kind` right after `previous`.
pub(super) fn can_follow(previous: SyntaxKind, kind: SyntaxKind) -> bool {
    if kind == ERROR || kind == EOF {
        return false;
    }
    match previous {
        IDENT => {
            follows_operand(kind)
                || is_modifier_keyword(kind)
                || is_primitive_or_void(kind)
                || matches!(
                    kind,
                    IDENT
                        | L_PAREN
                        | L_BRACE
                        | AT
                        | ELLIPSIS
                        | EXTENDS_KW
                        | IMPLEMENTS_KW
                        | THROWS_KW
                        | CLASS_KW
                        | INTERFACE_KW
                        | ENUM_KW
                )
        }
        R_PAREN => {
            (follows_operand(kind) || starts_statement(kind) || starts_operand(kind))
                || matches!(kind, EXTENDS_KW | IMPLEMENTS_KW | THROWS_KW)
        }
        R_BRACKET => {
            follows_operand(kind)
                || matches!(kind, IDENT | L_BRACE | THIS_KW | ELLIPSIS | AT | THROWS_KW)
        }
        R_BRACE => {
            starts_statement(kind) || follows_operand(kind) || matches!(kind, CATCH_KW | FINALLY_KW)
        }
        GT | GT_GT | GT_GT_GT => {
            starts_operand(kind)
                || matches!(
                    kind,
                    L_BRACE
                        | R_PAREN
                        | COMMA
                        | DOT
                        | GT
                        | GT_GT
                        | GT_GT_GT
                        | AMP
                        | QUESTION
                        | L_BRACKET
                        | COLON_COLON
                        | ELLIPSIS
                        | AT
                        | EXTENDS_KW
                        | IMPLEMENTS_KW
                        | SEMICOLON
                )
                || is_modifier_keyword(kind)
        }
        THIS_KW | SUPER_KW => follows_operand(kind) || kind == L_PAREN || kind == IDENT,
        _ if is_literal(previous) => follows_operand(kind),
        _ if is_primitive_or_void(previous) => {
            matches!(
                kind,
                IDENT
                    | L_BRACKET
                    | DOT
                    | R_PAREN
                    | ELLIPSIS
                    | AT
                    | COLON_COLON
                    | COMMA
                    | ARROW
                    | AMP
                    | AMP_AMP
                    | PIPE_PIPE
                    | SEMICOLON
            )
        }
        DEFAULT_KW => {
            matches!(kind, COLON | ARROW | LT | AT | IDENT | L_BRACE)
                || is_modifier_keyword(kind)
                || is_primitive_or_void(kind)
                || is_literal(kind)
        }
        _ if is_modifier_keyword(previous) => {
            is_modifier_keyword(kind)
                || is_primitive_or_void(kind)
                || matches!(
                    kind,
                    IDENT | AT | LT | CLASS_KW | INTERFACE_KW | ENUM_KW | DEFAULT_KW | L_BRACE
                )
                || (previous == SYNCHRONIZED_KW && kind == L_PAREN)
        }
        CLASS_KW => kind == IDENT || follows_operand(kind),
        INTERFACE_KW | ENUM_KW | BREAK_KW | CONTINUE_KW => {
            kind == IDENT || (kind == SEMICOLON && matches!(previous, BREAK_KW | CONTINUE_KW))
        }
        EXTENDS_KW | IMPLEMENTS_KW | THROWS_KW => {
            kind == IDENT || kind == AT || is_primitive_or_void(kind)
        }
        SEMICOLON => starts_statement(kind) || kind == R_PAREN || starts_operand(kind),
        L_BRACE => starts_statement(kind) || starts_operand(kind) || kind == COMMA,
        COLON => starts_statement(kind) || starts_operand(kind),
        ARROW => starts_operand(kind) || matches!(kind, L_BRACE | THROW_KW),
        ELSE_KW | DO_KW => {
            starts_statement(kind) && !matches!(kind, R_BRACE | CASE_KW | DEFAULT_KW)
        }
        IF_KW | FOR_KW | WHILE_KW | SWITCH_KW | CATCH_KW => kind == L_PAREN,
        TRY_KW => matches!(kind, L_PAREN | L_BRACE),
        FINALLY_KW => kind == L_BRACE,
        CASE_KW => starts_operand(kind) || matches!(kind, AT | FINAL_KW | DEFAULT_KW),
        RETURN_KW => starts_operand(kind) || kind == SEMICOLON,
        THROW_KW | ASSERT_KW => starts_operand(kind),
        NEW_KW => matches!(kind, IDENT | LT) || is_primitive(kind),
        INSTANCEOF_KW => matches!(kind, IDENT | AT | FINAL_KW) || is_primitive(kind),
        DOT => matches!(
            kind,
            IDENT | THIS_KW | SUPER_KW | NEW_KW | CLASS_KW | LT | AT | STAR
        ),
        COLON_COLON => matches!(kind, IDENT | NEW_KW | LT),
        AT => matches!(kind, IDENT | INTERFACE_KW),
        ELLIPSIS => kind == IDENT,
        L_PAREN => {
            starts_operand(kind)
                || is_modifier_keyword(kind)
                || matches!(kind, R_PAREN | AT | L_BRACE | SEMICOLON)
        }
        L_BRACKET => starts_operand(kind) || kind == R_BRACKET,
        COMMA => {
            starts_operand(kind)
                || is_modifier_keyword(kind)
                || matches!(
                    kind,
                    AT | L_BRACE | R_BRACE | QUESTION | DEFAULT_KW | SEMICOLON
                )
        }
        LT => starts_operand(kind) || matches!(kind, QUESTION | AT | GT | EXTENDS_KW),
        QUESTION => {
            starts_operand(kind)
                || matches!(kind, EXTENDS_KW | SUPER_KW | COMMA | GT | GT_GT | GT_GT_GT)
        }
        AMP => starts_operand(kind) || kind == AT,
        EQ => starts_operand(kind) || matches!(kind, L_BRACE | AT),
        PLUS_PLUS | MINUS_MINUS => starts_operand(kind) || follows_operand(kind),
        BANG | TILDE => starts_operand(kind),
        _ if is_binary_operator(previous) => starts_operand(kind),
        _ => false,
    }
}
