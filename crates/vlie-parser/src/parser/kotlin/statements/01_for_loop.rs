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
    p.kt_expect(SyntaxKind::L_PAREN);

    p.disable_newlines();

    // Check for destructuring: `(a, b) in ...`, `[a, b] in ...`, or annotated forms.
    // Parse annotations/modifiers that may precede a destructuring pattern
    let pre_annot = p.at(SyntaxKind::AT)
        || (p.at(SyntaxKind::KT_VAL_KW)
            && matches!(p.nth(1), SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET))
        || (p.at(SyntaxKind::KT_VAR_KW)
            && matches!(p.nth(1), SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET));
    if matches!(p.current(), SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET) || pre_annot {
        let param = p.start();

        // Parse optional annotation/modifier prefix (e.g. `@Ann private`).
        let mod_m = p.start();
        let mut has_modifiers = false;
        while p.at(SyntaxKind::AT)
            || (p.at(SyntaxKind::IDENT)
                && crate::parser::kotlin::declarations::is_modifier_keyword_pub(p.current_text())
                && p.nth(1) == SyntaxKind::IDENT)
        {
            has_modifiers = true;
            if p.at(SyntaxKind::AT) {
                crate::parser::kotlin::declarations::parse_annotation(p);
            } else {
                p.error_and_bump_diagnostic(DiagnosticKind::KModifierNotAllowedInForParam);
            }
        }
        if has_modifiers {
            mod_m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
        } else {
            mod_m.abandon(p);
        }

        if p.at(SyntaxKind::KT_VAL_KW) || p.at(SyntaxKind::KT_VAR_KW) {
            p.error_and_bump_diagnostic(DiagnosticKind::KValVarNotAllowedInForParam);
        }
        if matches!(p.current(), SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET) {
            parse_destructuring_decl(p);
        } else {
            // Fell through — simple variable with optional modifiers/annotations.
            crate::parser::kotlin::declarations::kt_parse_name(p);
            if p.at(SyntaxKind::COLON) {
                p.bump();
                crate::parser::kotlin::types::parse_type(p);
            }
        }
        param.complete(p, SyntaxKind::KT_PARAM);
    } else {
        // Simple variable wrapped in KT_PARAM (may have modifier keywords, annotations,
        // or even val/var — PSI accepts all of these in for-loop variable position).
        let param = p.start();
        // Only parse modifiers if the current IDENT is not a for-loop variable name
        // (e.g. `value` followed by `in`). Same issue as parse_class_param D106.
        let is_for_var = p.at(SyntaxKind::IDENT)
            && (p.nth(1) == SyntaxKind::KT_IN_KW
                || (p.nth(1) == SyntaxKind::IDENT && p.nth_text(1) == "in")
                || p.nth(1) == SyntaxKind::COLON);
        if !is_for_var {
            crate::parser::kotlin::declarations::parse_modifiers_pub(p);
        }
        // PSI also accepts explicit `val`/`var` before the loop variable name
        if p.at(SyntaxKind::KT_VAL_KW) || p.at(SyntaxKind::KT_VAR_KW) {
            p.error_and_bump_diagnostic(DiagnosticKind::KValVarNotAllowedInForParam);
        }
        crate::parser::kotlin::declarations::kt_parse_name(p);
        // Optional type annotation
        if p.at(SyntaxKind::COLON) {
            p.bump();
            crate::parser::kotlin::types::parse_type(p);
        }
        param.complete(p, SyntaxKind::KT_PARAM);
    }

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

    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInForHeader);
    }
    p.kt_expect(SyntaxKind::R_PAREN);

    // Body: block or single statement
    let saved = p.context_error_code;
    p.context_error_code = Some(DiagnosticKind::KUnexpectedInForBody);
    parse_control_body(p);
    p.context_error_code = saved;
    let cm = m.complete(p, SyntaxKind::KT_FOR_STMT);
    p.context_error_code = saved_ctx;
    cm
}
