// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

/// Parse `for (variable in expr) body`
pub(crate) fn parse_for_stmt(p: &mut Parser) -> CompletedMarker {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInForHeader);
    }
    let m = p.start();
    p.kt_expect(SyntaxKind::KT_FOR_KW);
    // As in kotlinc, without the `(` there is no header to read.
    if p.kt_expect_in(SyntaxKind::L_PAREN, DiagnosticKind::KExpectedLParen) {
        parse_for_header(p);
    }

    // Body: block or single statement
    let saved = p.context_error_code;
    p.context_error_code = Some(DiagnosticKind::KUnexpectedInForBody);
    parse_control_body(p);
    p.context_error_code = saved;
    let cm = m.complete(p, SyntaxKind::KT_FOR_STMT);
    p.context_error_code = saved_ctx;
    cm
}

/// Parse the rest of a `for` header: `variable in expr)`.
fn parse_for_header(p: &mut Parser) {
    p.disable_newlines();

    // Loop variable wrapped in KT_PARAM: may carry annotations, (illegal)
    // modifiers or `val`/`var`, and either a destructuring pattern or a simple
    // variable with optional `: Type`.
    let param = p.start();
    let before = p.current_pos();
    if p.at(SyntaxKind::AT) || crate::parser::kotlin::declarations::at_param_modifier_keyword(p) {
        let mod_m = p.start();
        while p.at(SyntaxKind::AT)
            || crate::parser::kotlin::declarations::at_param_modifier_keyword(p)
        {
            if p.at(SyntaxKind::AT) {
                crate::parser::kotlin::declarations::parse_annotation(p);
            } else {
                p.error_and_bump_diagnostic(DiagnosticKind::KModifierNotAllowedInForParam);
            }
        }
        mod_m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
    }

    if p.at(SyntaxKind::KT_VAL_KW) || p.at(SyntaxKind::KT_VAR_KW) {
        p.error_and_bump_diagnostic(DiagnosticKind::KValVarNotAllowedInForParam);
    }
    if matches!(p.current(), SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET) {
        parse_destructuring_decl(p);
    } else {
        crate::parser::kotlin::declarations::kt_parse_name(p);
        crate::parser::kotlin::types::parse_type_clause(p);
    }
    param.complete_unless_empty(p, before, SyntaxKind::KT_PARAM);

    // `in` keyword
    if p.at(SyntaxKind::KT_IN_KW) {
        p.bump();
    } else if p.at(SyntaxKind::IDENT) && p.current_text() == "in" {
        p.bump(); // soft keyword
    } else {
        p.error_diagnostic(DiagnosticKind::KUnexpectedInForHeader);
        // If the bad token can't start an expression, bump it so parse_expr finds the iterable
        if matches!(
            p.current(),
            SyntaxKind::R_PAREN | SyntaxKind::R_BRACE | SyntaxKind::R_BRACKET
        ) {
            p.bump();
        }
    }

    expressions::parse_expr(p);

    p.enable_newlines();

    p.kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
}
