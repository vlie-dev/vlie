// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

/// Parse the loop variable and `in` keyword inside a `for (...)` header,
/// stopping right before the iterable expression.
pub(crate) fn parse_for_header_before_iterable(p: &mut Parser) {
    let pre_annot = p.at(SyntaxKind::AT)
        || (p.at(SyntaxKind::KT_VAL_KW)
            && matches!(p.nth(1), SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET))
        || (p.at(SyntaxKind::KT_VAR_KW)
            && matches!(p.nth(1), SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET));
    if matches!(p.current(), SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET) || pre_annot {
        let param = p.start();

        let mod_m = p.start();
        let mut has_modifiers = false;
        while p.at(SyntaxKind::AT)
            || crate::parser::kotlin::declarations::at_param_modifier_keyword(p)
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
            crate::parser::kotlin::declarations::kt_parse_name(p);
            if p.at(SyntaxKind::COLON) {
                p.bump();
                crate::parser::kotlin::types::expect_type(p);
            }
        }
        param.complete(p, SyntaxKind::KT_PARAM);
    } else {
        let param = p.start();
        let before = p.current_pos();
        crate::parser::kotlin::declarations::parse_param_modifiers(p);
        if p.at(SyntaxKind::KT_VAL_KW) || p.at(SyntaxKind::KT_VAR_KW) {
            p.error_and_bump_diagnostic(DiagnosticKind::KValVarNotAllowedInForParam);
        }
        crate::parser::kotlin::declarations::kt_parse_name(p);
        if p.at(SyntaxKind::COLON) {
            p.bump();
            crate::parser::kotlin::types::expect_type(p);
        }
        param.complete_unless_empty(p, before, SyntaxKind::KT_PARAM);
    }

    if p.at(SyntaxKind::KT_IN_KW) {
        p.bump();
    } else if p.at(SyntaxKind::IDENT) && p.current_text() == "in" {
        p.bump();
    } else {
        p.error_diagnostic(DiagnosticKind::KUnexpectedInForHeader);
        if matches!(
            p.current(),
            SyntaxKind::R_PAREN | SyntaxKind::R_BRACE | SyntaxKind::R_BRACKET
        ) {
            p.bump();
        }
    }
}
