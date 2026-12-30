// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::java::lookahead::{self, is_name_like, is_primitive_or_void};
use vlie_common::DiagnosticKind;

// === Expression Helpers ===

/// Parse the `(Type [& Type]*)` header of a cast expression, stopping right
/// before the cast operand expression. javac decides on a cast before it looks
/// for the type, so `(@A) x` and `(A & ) x` lack one.
pub(crate) fn parse_cast_header(p: &mut Parser) {
    p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
    types::require_type(p);
    if p.at(SyntaxKind::AT) && p.nth(1) == SyntaxKind::IDENT {
        let em = p.start();
        p.error_diagnostic(DiagnosticKind::JUnexpectedInCastExpression);
        crate::parser::java::declarations::parse_annotation(p);
        em.complete(p, SyntaxKind::ERROR);
    }
    let mut not_a_type = None;
    while p.eat(SyntaxKind::AMP) {
        if p.at(SyntaxKind::AT) && !lookahead::annotated_type_ahead(p) {
            let start = p.current_token_start();
            let em = p.start();
            crate::parser::java::declarations::parse_annotation(p);
            p.error_before_current(DiagnosticKind::JUnexpectedInIntersectionType, start);
            em.complete(p, SyntaxKind::ERROR);
        } else if p.at_end() || matches!(p.current(), SyntaxKind::R_PAREN | SyntaxKind::AMP) {
            types::require_type(p);
        } else if types::parse_type(p).is_none() {
            let range = (p.current_token_start(), p.current_token_end());
            not_a_type.get_or_insert(range);
            let em = p.start();
            p.bump_any();
            em.complete(p, SyntaxKind::ERROR);
        }
    }
    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
    if let Some((start, end)) = not_a_type {
        let at = p.previous_token_text_end();
        p.error_over_found_at(
            DiagnosticKind::JUnexpectedInIntersectionType,
            start,
            end,
            at,
        );
    }
}

/// Parse a lambda's parenthesized parameters. Returns `false` at a token that
/// starts no parameter, which ends them there.
pub(crate) fn parse_lambda_params(p: &mut Parser) -> bool {
    let m = p.start();
    p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
    if !p.at(SyntaxKind::R_PAREN) {
        parse_lambda_param(p);
        while p.eat(SyntaxKind::COMMA) {
            if at_lone_non_parameter(p) {
                let param = p.start();
                p.error_after_previous(DiagnosticKind::JExpectedLambdaParam);
                param.complete(p, SyntaxKind::PARAM);
                m.complete(p, SyntaxKind::PARAM_LIST);
                return false;
            } else {
                parse_lambda_param(p);
            }
        }
    }
    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
    m.complete(p, SyntaxKind::PARAM_LIST);
    true
}

fn at_lone_non_parameter(p: &Parser) -> bool {
    let starts_param = p.at(SyntaxKind::IDENT)
        || p.at(SyntaxKind::AT)
        || p.at(SyntaxKind::FINAL_KW)
        || is_primitive_or_void(p.current())
        || crate::parser::java::declarations::keyword_as_name(p.current()).is_some();
    !starts_param && matches!(p.nth(1), SyntaxKind::COMMA | SyntaxKind::R_PAREN)
}

fn parse_lambda_param(p: &mut Parser) {
    let m = p.start();
    let before = p.current_pos();
    let modifiers = p.start();
    let modifier_start = p.current_pos();
    while p.at(SyntaxKind::AT) || p.at(SyntaxKind::FINAL_KW) {
        if p.at(SyntaxKind::AT) {
            crate::parser::java::declarations::parse_annotation(p);
        } else {
            p.bump();
        }
    }
    modifiers.complete_unless_empty(p, modifier_start, SyntaxKind::MODIFIER_LIST);
    if is_primitive_or_void(p.current())
        || (p.at(SyntaxKind::IDENT)
            && (is_name_like(p.nth(1))
                || matches!(
                    p.nth(1),
                    SyntaxKind::LT
                        | SyntaxKind::DOT
                        | SyntaxKind::AT
                        | SyntaxKind::L_BRACKET
                        | SyntaxKind::ELLIPSIS
                )))
    {
        types::parse_type(p);
        // Annotations of the implicit array of `String @A ... x`.
        while p.at(SyntaxKind::AT) {
            crate::parser::java::declarations::parse_annotation(p);
        }
        p.eat(SyntaxKind::ELLIPSIS);
    }
    crate::parser::java::declarations::parse_name(p, DiagnosticKind::JExpectedLambdaParam);
    types::parse_dimensions(p);
    m.complete_unless_empty(p, before, SyntaxKind::PARAM);
}

/// Check if token can start an expression.
pub(crate) fn is_expr_start(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::INT_LITERAL
            | SyntaxKind::LONG_LITERAL
            | SyntaxKind::FLOAT_LITERAL
            | SyntaxKind::DOUBLE_LITERAL
            | SyntaxKind::CHAR_LITERAL
            | SyntaxKind::STRING_LITERAL
            | SyntaxKind::TEXT_BLOCK
            | SyntaxKind::BOOL_LITERAL
            | SyntaxKind::NULL_LITERAL
            | SyntaxKind::IDENT
            | SyntaxKind::PLUS
            | SyntaxKind::MINUS
            | SyntaxKind::TILDE
            | SyntaxKind::BANG
            | SyntaxKind::PLUS_PLUS
            | SyntaxKind::MINUS_MINUS
            | SyntaxKind::L_PAREN
            | SyntaxKind::NEW_KW
            | SyntaxKind::THIS_KW
            | SyntaxKind::SUPER_KW
            | SyntaxKind::SWITCH_KW
    )
}
