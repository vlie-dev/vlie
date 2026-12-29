// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Declaration Dispatch ===

/// Try to parse a declaration. Returns false if current token doesn't start one.
pub(crate) fn parse_declaration(p: &mut Parser) -> bool {
    crate::parser::kotlin::driver::run_parse_declaration(p)
}

/// Returns true if `context` at current position looks like the start of a context
/// receiver list (`context(...)`) rather than a regular function call.
///
/// Two conditions must both hold:
/// 1. After the balanced `(...)` comes `fun` or `{`.
/// 2. The `(...)` contains a `:` at depth 1 — context parameters always use `name: Type`
///    syntax, so a `:` is required.  Regular function calls almost never have a bare `:`
///    at the top argument level (they use `=` for named arguments), so this check rules
///    out `context(Foo()) { }`, `context("ok") { }`, etc.
pub(crate) fn looks_like_context_lambda(p: &Parser) -> bool {
    debug_assert!(p.at(SyntaxKind::IDENT) && p.current_text() == "context");
    debug_assert!(p.nth(1) == SyntaxKind::L_PAREN);
    let mut offset = 2usize;
    let mut depth = 1u32;
    let mut has_colon_at_depth_1 = false;
    loop {
        match p.nth(offset) {
            SyntaxKind::EOF => return false,
            SyntaxKind::L_PAREN => {
                depth += 1;
                offset += 1;
            }
            SyntaxKind::R_PAREN => {
                depth -= 1;
                if depth == 0 {
                    offset += 1;
                    break;
                }
                offset += 1;
            }
            SyntaxKind::COLON if depth == 1 => {
                has_colon_at_depth_1 = true;
                offset += 1;
            }
            _ => offset += 1,
        }
    }
    has_colon_at_depth_1 && matches!(p.nth(offset), SyntaxKind::KT_FUN_KW | SyntaxKind::L_BRACE)
}

/// Parse `context(name: Type, ...)` as a `KT_CONTEXT_RECEIVER_LIST` node.
/// Caller must be positioned at `context` (IDENT) with `(` as the next token.
pub(crate) fn parse_context_receiver_list(p: &mut Parser) {
    let ctx = p.start();
    p.bump(); // context
    p.with_disabled_newlines(|p| {
        p.bump(); // (
        if p.at(SyntaxKind::R_PAREN) {
            p.error_diagnostic(DiagnosticKind::KUnexpectedInParameterList);
        }
        while !p.at(SyntaxKind::R_PAREN) && !p.at_end() {
            let before = p.current_pos();
            let param = p.start();
            // Optional annotations and/or modifier keywords — wrap in KT_MODIFIER_LIST.
            if p.at(SyntaxKind::AT)
                || (p.at(SyntaxKind::IDENT)
                    && is_modifier_keyword(p.current_text())
                    && p.nth(1) == SyntaxKind::IDENT)
            {
                let mod_m = p.start();
                while p.at(SyntaxKind::AT) {
                    parse_annotation(p);
                }
                if p.at(SyntaxKind::IDENT)
                    && is_modifier_keyword(p.current_text())
                    && p.nth(1) == SyntaxKind::IDENT
                {
                    p.bump();
                }
                mod_m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
            }
            // context(val x: String) or context(var x: String)
            if p.at(SyntaxKind::KT_VAL_KW) || p.at(SyntaxKind::KT_VAR_KW) {
                p.bump();
            }
            let has_content = if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::COLON {
                p.bump(); // parameter name
                p.bump(); // :
                types::expect_type(p);
                true
            } else {
                // A legacy context receiver is any type: `context(Scope<T>, a.b.Logger)`.
                types::parse_type(p).is_some()
            };
            if p.eat(SyntaxKind::EQ) {
                expressions::parse_expr(p);
            }
            if has_content {
                param.complete(p, SyntaxKind::KT_PARAM);
            } else {
                param.abandon(p);
            }
            if !p.at(SyntaxKind::R_PAREN) && !p.eat(SyntaxKind::COMMA) && p.current_pos() == before
            {
                p.error_diagnostic(DiagnosticKind::KUnexpectedInParameterList);
                p.bump_any();
            }
        }
        p.kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
    });
    ctx.complete(p, SyntaxKind::KT_CONTEXT_RECEIVER_LIST);
}
