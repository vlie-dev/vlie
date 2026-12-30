// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::java::lookahead;
use vlie_common::DiagnosticKind;

// === Statement Helpers ===

/// Parse the variable header and `:` of an enhanced `for` statement, stopping
/// right before the iterable expression.
pub(crate) fn parse_foreach_header_before_iterable(p: &mut Parser) {
    let has_invalid_modifier = matches!(
        p.current(),
        SyntaxKind::PUBLIC_KW
            | SyntaxKind::PRIVATE_KW
            | SyntaxKind::PROTECTED_KW
            | SyntaxKind::STATIC_KW
            | SyntaxKind::ABSTRACT_KW
            | SyntaxKind::NATIVE_KW
            | SyntaxKind::SYNCHRONIZED_KW
            | SyntaxKind::TRANSIENT_KW
            | SyntaxKind::VOLATILE_KW
            | SyntaxKind::STRICTFP_KW
            | SyntaxKind::DEFAULT_KW
    );
    if has_invalid_modifier {
        p.bump();
    }
    if p.at(SyntaxKind::AT) || p.at(SyntaxKind::FINAL_KW) {
        crate::parser::java::declarations::parse_modifiers(p);
    }
    if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::COLON {
        p.error_diagnostic(DiagnosticKind::BadForEachVariable);
    } else {
        types::parse_type(p);
    }
    crate::parser::java::declarations::parse_name(p, DiagnosticKind::JExpectedIdent);
    if p.at(SyntaxKind::AT) {
        crate::parser::java::declarations::parse_extra_dims_public(p);
    }
    while p.at(SyntaxKind::L_BRACKET) {
        p.bump();
        p.expect_diagnostic(SyntaxKind::R_BRACKET, DiagnosticKind::JExpectedRBracket);
    }
    p.expect_diagnostic(SyntaxKind::COLON, DiagnosticKind::JExpectedIn);
}

/// Whether the current token starts a statement: a statement keyword, a
/// block, or a token that starts an expression or a declaration.
pub(crate) fn starts_statement(p: &Parser) -> bool {
    matches!(
        p.current(),
        SyntaxKind::L_BRACE
            | SyntaxKind::SEMICOLON
            | SyntaxKind::IF_KW
            | SyntaxKind::FOR_KW
            | SyntaxKind::WHILE_KW
            | SyntaxKind::DO_KW
            | SyntaxKind::SWITCH_KW
            | SyntaxKind::TRY_KW
            | SyntaxKind::RETURN_KW
            | SyntaxKind::THROW_KW
            | SyntaxKind::BREAK_KW
            | SyntaxKind::CONTINUE_KW
            | SyntaxKind::ASSERT_KW
            | SyntaxKind::SYNCHRONIZED_KW
            | SyntaxKind::FINAL_KW
            | SyntaxKind::CLASS_KW
    ) || types::is_primitive_type(p.current())
        || expressions::is_expr_start(p.current())
}

pub(crate) fn is_disallowed_switch_rule_statement_start(p: &mut Parser) -> bool {
    matches!(
        p.current(),
        SyntaxKind::SEMICOLON
            | SyntaxKind::IF_KW
            | SyntaxKind::WHILE_KW
            | SyntaxKind::DO_KW
            | SyntaxKind::FOR_KW
            | SyntaxKind::SWITCH_KW
            | SyntaxKind::TRY_KW
            | SyntaxKind::RETURN_KW
            | SyntaxKind::BREAK_KW
            | SyntaxKind::CONTINUE_KW
    ) || lookahead::looks_like_local_var(p)
}

pub(crate) fn parse_break_stmt(p: &mut Parser) {
    let m = p.start();
    p.bump(); // break
    if p.at(SyntaxKind::IDENT) {
        crate::parser::java::declarations::parse_name_ref(p, DiagnosticKind::JExpectedIdent);
    }
    p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
    m.complete(p, SyntaxKind::BREAK_STMT);
}

pub(crate) fn parse_continue_stmt(p: &mut Parser) {
    let m = p.start();
    p.bump(); // continue
    if p.at(SyntaxKind::IDENT) {
        crate::parser::java::declarations::parse_name_ref(p, DiagnosticKind::JExpectedIdent);
    }
    p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
    m.complete(p, SyntaxKind::CONTINUE_STMT);
}

/// Whether an expression of `kind` that starts with a token of kind `first`
/// may stand as a statement (JLS 14.8).
pub(crate) fn is_statement_expression(kind: SyntaxKind, first: SyntaxKind) -> bool {
    match kind {
        SyntaxKind::UNARY_EXPR => matches!(first, SyntaxKind::PLUS_PLUS | SyntaxKind::MINUS_MINUS),
        SyntaxKind::ASSIGN_EXPR
        | SyntaxKind::CALL_EXPR
        | SyntaxKind::NEW_EXPR
        | SyntaxKind::POSTFIX_EXPR => true,
        _ => false,
    }
}
