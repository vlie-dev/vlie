// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;

// === Expression Helpers ===

/// Parse the `(Type [& Type]*)` header of a cast expression, stopping right
/// before the cast operand expression.
pub(crate) fn parse_cast_header(p: &mut Parser) {
    p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
    // Syntax analysis handles void-in-cast (EJ2xxx). javac reads a cast
    // before it looks for the type, so `(@A)` lacks one.
    if types::parse_type(p).is_none() {
        p.error_diagnostic(DiagnosticKind::JExpectedType);
    }
    if p.at(SyntaxKind::AT) && p.nth(1) == SyntaxKind::IDENT {
        let em = p.start();
        p.error_diagnostic(DiagnosticKind::JUnexpectedInCastExpression);
        crate::parser::java::declarations::parse_annotation(p);
        em.complete(p, SyntaxKind::ERROR);
    }
    let mut not_a_type = None;
    while p.eat(SyntaxKind::AMP) {
        if p.at(SyntaxKind::AT) && !annotates_type(p) {
            let start = p.current_token_start();
            let em = p.start();
            crate::parser::java::declarations::parse_annotation(p);
            p.error_before_current(DiagnosticKind::JUnexpectedInIntersectionType, start);
            em.complete(p, SyntaxKind::ERROR);
        } else if types::parse_type(p).is_none()
            && !p.at(SyntaxKind::R_PAREN)
            && !p.at(SyntaxKind::AMP)
            && !p.at_end()
        {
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

pub(crate) fn parse_lambda_params(p: &mut Parser) {
    let m = p.start();
    p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
    if !p.at(SyntaxKind::R_PAREN) {
        parse_lambda_param(p);
        while p.eat(SyntaxKind::COMMA) {
            if at_lone_non_parameter(p) {
                let param = p.start();
                p.error_and_bump_after_previous(DiagnosticKind::JExpectedLambdaParam);
                param.complete(p, SyntaxKind::PARAM);
            } else {
                parse_lambda_param(p);
            }
        }
    }
    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
    m.complete(p, SyntaxKind::PARAM_LIST);
}

fn at_lone_non_parameter(p: &Parser) -> bool {
    let starts_param = p.at(SyntaxKind::IDENT)
        || p.at(SyntaxKind::AT)
        || p.at(SyntaxKind::FINAL_KW)
        || is_primitive_type_kw(p.current())
        || crate::parser::java::declarations::keyword_as_name(p.current()).is_some();
    !starts_param && matches!(p.nth(1), SyntaxKind::COMMA | SyntaxKind::R_PAREN)
}

fn parse_lambda_param(p: &mut Parser) {
    let m = p.start();
    let before = p.current_pos();
    // Optional modifiers: annotations and `final` (JLS 15.27.1), wrapped in
    // MODIFIER_LIST like `parse_param` so `Param::modifier_list` and modifier
    // checks see them.
    if p.at(SyntaxKind::AT) || p.at(SyntaxKind::FINAL_KW) {
        let mods = p.start();
        while p.at(SyntaxKind::AT) || p.at(SyntaxKind::FINAL_KW) {
            if p.at(SyntaxKind::AT) {
                crate::parser::java::declarations::parse_annotation(p);
            } else {
                p.bump(); // final
            }
        }
        mods.complete(p, SyntaxKind::MODIFIER_LIST);
    }
    if is_primitive_type_kw(p.current())
        || (p.at(SyntaxKind::IDENT)
            && matches!(
                p.nth(1),
                SyntaxKind::IDENT
                    | SyntaxKind::LT
                    | SyntaxKind::DOT
                    | SyntaxKind::L_BRACKET
                    | SyntaxKind::ELLIPSIS
            ))
    {
        types::parse_type(p);
        p.eat(SyntaxKind::ELLIPSIS);
    }
    crate::parser::java::declarations::parse_name(p, DiagnosticKind::JExpectedLambdaParam);
    crate::parser::java::declarations::parse_extra_dims_public(p);
    m.complete_unless_empty(p, before, SyntaxKind::PARAM);
}

/// Whether the annotations at the current `@` precede a type.
fn annotates_type(p: &mut Parser) -> bool {
    let checkpoint = p.checkpoint();
    let mut named = true;
    while named && p.at(SyntaxKind::AT) {
        named = skip_annotation_speculative(p);
    }
    let result = named && (p.at(SyntaxKind::IDENT) || is_primitive_type_kw(p.current()));
    p.rollback(checkpoint);
    result
}

/// Check if current `@` starts an annotation that's followed by `[` (array dimension annotation).
pub(crate) fn looks_like_array_annotation(p: &mut Parser) -> bool {
    let cp = p.checkpoint();
    while p.at(SyntaxKind::AT) {
        p.bump();
        if !p.at(SyntaxKind::IDENT) {
            p.rollback(cp);
            return false;
        }
        p.bump();
        while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
            p.bump();
            p.bump();
        }
        if p.at(SyntaxKind::L_PAREN) {
            let mut d = 1u32;
            p.bump();
            while d > 0 && !p.at_end() {
                match p.current() {
                    SyntaxKind::L_PAREN => {
                        d += 1;
                        p.bump_any();
                    }
                    SyntaxKind::R_PAREN => {
                        d -= 1;
                        if d > 0 {
                            p.bump_any();
                        } else {
                            p.bump();
                        }
                    }
                    _ => {
                        p.bump_any();
                    }
                }
            }
        }
    }
    let result = p.at(SyntaxKind::L_BRACKET);
    p.rollback(cp);
    result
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
