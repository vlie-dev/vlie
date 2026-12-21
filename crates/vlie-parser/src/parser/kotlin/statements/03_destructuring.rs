// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

/// Parse a destructuring declaration: `(a, b)`, `[a, b]`, or `(@Ann private a, _)`.
/// Each component is wrapped in KT_DESTRUCTURING_COMPONENT per kotlin.ungram.
pub(crate) fn parse_destructuring_decl(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInDestructuringPattern);
    }
    let m = p.start();
    let (open, close, expected_close) = if p.at(SyntaxKind::L_BRACKET) {
        (
            SyntaxKind::L_BRACKET,
            SyntaxKind::R_BRACKET,
            DiagnosticKind::KExpectedRBracket,
        )
    } else {
        (
            SyntaxKind::L_PAREN,
            SyntaxKind::R_PAREN,
            DiagnosticKind::KExpectedRParen,
        )
    };
    p.with_disabled_newlines(|p| parse_destructuring_entries(p, open, close, expected_close, m));
    p.context_error_code = saved_ctx;
}

/// Parse `open entry,* close` and complete `m` as `KT_DESTRUCTURING_DECL`. Newlines inside
/// the delimiters never end an entry.
fn parse_destructuring_entries(
    p: &mut Parser,
    open: SyntaxKind,
    close: SyntaxKind,
    expected_close: DiagnosticKind,
    m: crate::parser::marker::Marker,
) {
    p.kt_expect(open);
    // Parse comma-separated entries (each is a KT_DESTRUCTURING_COMPONENT).
    // PSI: each component is VALUE_PARAMETER(MODIFIER_LIST(...), IDENTIFIER, COLON?, TYPE?)
    while !p.at(close) && !p.at_end() {
        let comp_m = p.start();
        // Optional modifier list: annotations, modifier keywords and `val`/`var` in any
        // order, e.g. `@Ann private val a`.
        if at_destructuring_modifier(p) {
            let mod_m = p.start();
            while at_destructuring_modifier(p) {
                if p.at(SyntaxKind::AT) {
                    declarations::parse_annotation(p);
                } else {
                    p.bump(); // modifier keyword, `val` or `var`
                }
            }
            mod_m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
        }
        // Component name (IDENT or `_`)
        if p.at(SyntaxKind::IDENT) {
            declarations::kt_parse_name(p);
        } else {
            p.error_diagnostic(DiagnosticKind::KUnexpectedInDestructuringPattern);
            // Skip to the closing delimiter without emitting additional errors. Complete the
            // component marker itself as ERROR so any modifier list already parsed stays wrapped
            // inside it — don't abandon the marker and orphan the KT_MODIFIER_LIST.
            while !p.at(close)
                && !p.at_end()
                && !matches!(
                    p.current(),
                    SyntaxKind::L_BRACE | SyntaxKind::R_BRACE | SyntaxKind::SEMICOLON
                )
            {
                p.bump_any();
            }
            comp_m.complete(p, SyntaxKind::ERROR);
            break;
        }
        // Optional type annotation
        if p.at(SyntaxKind::COLON) {
            p.bump();
            crate::parser::kotlin::types::parse_type(p);
        }
        // Name-based destructuring renames a selected property:
        // `local: Type = selectedProperty`.
        if p.eat(SyntaxKind::EQ) {
            p.context_error_code = Some(DiagnosticKind::KExpectedIdentifier);
            declarations::kt_parse_name_ref(p);
            p.context_error_code = Some(DiagnosticKind::KUnexpectedInDestructuringPattern);
        }
        comp_m.complete(p, SyntaxKind::KT_DESTRUCTURING_COMPONENT);
        if p.at(SyntaxKind::COMMA) {
            p.bump();
        } else {
            break;
        }
    }
    p.context_error_code = Some(expected_close);
    p.kt_expect(close);
    m.complete(p, SyntaxKind::KT_DESTRUCTURING_DECL);
}

/// True at an annotation, a `val`/`var` keyword, or a modifier keyword that is followed by
/// another modifier, `val`/`var` or the entry name (not by `,`, `)`, `]`, `:` or `=`, where
/// the keyword is itself the entry name).
fn at_destructuring_modifier(p: &Parser) -> bool {
    p.at(SyntaxKind::AT)
        || p.at(SyntaxKind::KT_VAL_KW)
        || p.at(SyntaxKind::KT_VAR_KW)
        || (p.at(SyntaxKind::IDENT)
            && declarations::is_modifier_keyword_pub(p.current_text())
            && matches!(
                p.nth(1),
                SyntaxKind::IDENT | SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW | SyntaxKind::AT
            ))
}
