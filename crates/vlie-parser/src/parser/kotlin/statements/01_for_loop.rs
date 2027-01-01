// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

/// Parse the loop variable and the `in` of a `for (...)` header, up to the
/// iterable expression. Returns whether an `in` was found.
///
/// Without one, the header is reported once and skipped up to its `)`, or to
/// where the header of a loop with no `)` ends. The `ERROR` node of what is
/// skipped stands for the iterable.
pub(crate) fn parse_for_header_before_iterable(p: &mut Parser) -> bool {
    let param = p.start();
    let before = p.current_pos();
    if p.at(SyntaxKind::AT) || declarations::is_param_modifier_at(p, 0) {
        let modifiers = p.start();
        loop {
            if p.at(SyntaxKind::AT) {
                declarations::parse_annotation(p);
            } else if declarations::is_param_modifier_at(p, 0) {
                p.error_and_bump_diagnostic(DiagnosticKind::KModifierNotAllowedInForParam);
            } else {
                break;
            }
        }
        modifiers.complete(p, SyntaxKind::KT_MODIFIER_LIST);
    }
    if p.at(SyntaxKind::KT_VAL_KW) || p.at(SyntaxKind::KT_VAR_KW) {
        p.error_and_bump_diagnostic(DiagnosticKind::KValVarNotAllowedInForParam);
    }
    if matches!(p.current(), SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET) {
        let keyword = EntryKeyword::in_header(p);
        parse_destructuring_decl(p, keyword);
    } else if p.at(SyntaxKind::IDENT) {
        declarations::kt_parse_name(p);
        crate::parser::kotlin::types::parse_type_clause(p);
    } else {
        p.error_diagnostic(DiagnosticKind::KUnexpectedInForHeader);
    }
    param.complete_unless_empty(p, before, SyntaxKind::KT_PARAM);

    if p.eat(SyntaxKind::KT_IN_KW) {
        return true;
    }
    let rest = p.start();
    p.error_diagnostic(DiagnosticKind::KUnexpectedInForHeader);
    let mut depth = 0usize;
    p.skip_into_error(rest, |p| {
        match p.current() {
            SyntaxKind::L_PAREN => depth += 1,
            SyntaxKind::R_PAREN if depth == 0 => return true,
            SyntaxKind::R_PAREN => depth -= 1,
            SyntaxKind::L_BRACE | SyntaxKind::R_BRACE | SyntaxKind::SEMICOLON => return true,
            _ => {}
        }
        declaration_on_new_line(p).is_some()
    });
    false
}
