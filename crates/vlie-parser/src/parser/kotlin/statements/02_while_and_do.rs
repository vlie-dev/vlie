// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

/// Parse `while (expr) body`
pub(crate) fn parse_while_stmt(p: &mut Parser) -> CompletedMarker {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInWhileBody);
    }
    let m = p.start();
    p.kt_expect(SyntaxKind::KT_WHILE_KW);
    p.kt_expect(SyntaxKind::L_PAREN);
    expressions::parse_expr(p);
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInWhileBody);
    }
    p.kt_expect(SyntaxKind::R_PAREN);
    let body_saved = p.context_error_code;
    p.context_error_code = Some(DiagnosticKind::KUnexpectedInWhileBody);
    parse_control_body(p);
    p.context_error_code = body_saved;
    let cm = m.complete(p, SyntaxKind::KT_WHILE_STMT);
    p.context_error_code = saved_ctx;
    cm
}

/// Parse `do body while (expr)`
pub(crate) fn parse_do_while_stmt(p: &mut Parser) -> CompletedMarker {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInDoBody);
    }
    let m = p.start();
    p.kt_expect(SyntaxKind::KT_DO_KW);
    // If `while` immediately follows `do`, the body is empty
    if !p.at(SyntaxKind::KT_WHILE_KW) {
        let saved = p.context_error_code;
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInDoBody);
        parse_control_body(p);
        p.context_error_code = saved;
        // Sync to the trailing 'while' keyword without emitting cascade errors
        while !p.at(SyntaxKind::KT_WHILE_KW) && !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
            p.bump();
        }
    }
    if !p.eat(SyntaxKind::KT_WHILE_KW) {
        p.error_diagnostic(DiagnosticKind::KExpectedWhileKeyword);
    }
    if !p.eat(SyntaxKind::L_PAREN) {
        p.error_context_diagnostic(DiagnosticKind::KExpectedLParen);
    }
    expressions::parse_expr(p);
    if !p.eat(SyntaxKind::R_PAREN) {
        p.error_context_diagnostic(DiagnosticKind::KExpectedRParen);
    }
    let cm = m.complete(p, SyntaxKind::KT_DO_WHILE_STMT);
    p.context_error_code = saved_ctx;
    cm
}
