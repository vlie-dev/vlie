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
    parse_loop_condition(p);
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
    }
    if !p.at(SyntaxKind::KT_WHILE_KW) {
        p.missing_token_diagnostic(DiagnosticKind::KExpectedWhileKeyword);
        // Sync to the trailing 'while' keyword without emitting cascade errors
        while !p.at(SyntaxKind::KT_WHILE_KW) && !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
            p.bump();
        }
    }
    if p.eat(SyntaxKind::KT_WHILE_KW) {
        parse_loop_condition(p);
    }
    let cm = m.complete(p, SyntaxKind::KT_DO_WHILE_STMT);
    p.context_error_code = saved_ctx;
    cm
}

/// Parse the `(condition)` of a `while` or `do` loop. As in kotlinc, without
/// the `(` there is no condition to read.
fn parse_loop_condition(p: &mut Parser) {
    if p.kt_expect_in(SyntaxKind::L_PAREN, DiagnosticKind::KExpectedLParen) {
        expressions::parse_expr(p);
        p.kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
    }
}
