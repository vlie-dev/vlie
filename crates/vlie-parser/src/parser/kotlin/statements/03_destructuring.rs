// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

/// Parse a destructuring declaration: `(a, b)`, `[a, b]`, or `(@Ann private a, _)`.
/// Each component is wrapped in KT_DESTRUCTURING_COMPONENT per kotlin.ungram.
///
/// A declaration, a `for` header and a lambda parameter share this rule. An
/// open pattern also ends at the `->` it leaves to its lambda.
pub(crate) fn parse_destructuring_decl(p: &mut Parser) {
    let m = p.start();
    let (close, expected_close) = if p.at(SyntaxKind::L_BRACKET) {
        (SyntaxKind::R_BRACKET, DiagnosticKind::KExpectedRBracket)
    } else {
        (SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen)
    };
    // Newlines inside the delimiters never end an entry.
    p.with_disabled_newlines(|p| {
        p.bump(); // ( or [
        if p.at(close) {
            p.error_diagnostic(DiagnosticKind::KUnexpectedInDestructuringPattern);
        }
        declarations::parse_comma_list(
            p,
            close,
            DiagnosticKind::KUnexpectedInDestructuringPattern,
            |p| p.at(SyntaxKind::ARROW) || at_unclosed_parameter_list_end(p),
            parse_destructuring_entry,
        );
        p.kt_expect_in(close, expected_close);
    });
    m.complete(p, SyntaxKind::KT_DESTRUCTURING_DECL);
}

/// Parse one entry: `@Ann val local: Type = selectedProperty`.
fn parse_destructuring_entry(p: &mut Parser) {
    let m = p.start();
    let before = p.current_pos();
    // `@Ann private val a`, in any order.
    declarations::parse_modifiers_while(p, at_destructuring_modifier);
    if p.at(SyntaxKind::IDENT) {
        declarations::kt_parse_name(p);
        crate::parser::kotlin::types::parse_type_clause(p);
        // Name-based destructuring renames a selected property.
        if p.eat(SyntaxKind::EQ) {
            let saved = p
                .context_error_code
                .replace(DiagnosticKind::KExpectedIdentifier);
            declarations::kt_parse_name_ref(p);
            p.context_error_code = saved;
        }
    } else if p.current_pos() != before {
        p.error_diagnostic(DiagnosticKind::KUnexpectedInDestructuringPattern);
    }
    m.complete_unless_empty(p, before, SyntaxKind::KT_DESTRUCTURING_COMPONENT);
}

/// True at a `val`/`var` keyword, or a modifier keyword that is followed by
/// another modifier, `val`/`var` or the entry name (not by `,`, `)`, `]`, `:` or `=`, where
/// the keyword is itself the entry name).
fn at_destructuring_modifier(p: &Parser) -> bool {
    p.at(SyntaxKind::KT_VAL_KW)
        || p.at(SyntaxKind::KT_VAR_KW)
        || (p.at(SyntaxKind::IDENT)
            && declarations::is_modifier_keyword(p.current_text())
            && matches!(
                p.nth(1),
                SyntaxKind::IDENT | SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW | SyntaxKind::AT
            ))
}
