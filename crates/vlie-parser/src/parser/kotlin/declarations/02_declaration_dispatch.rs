// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;
use crate::parser::marker::Marker;

// === Declaration Dispatch ===

/// Try to parse a declaration. Returns false if current token doesn't start one.
pub(crate) fn parse_declaration(p: &mut Parser) -> bool {
    match parse_common_declaration(p) {
        Ok(()) => true,
        Err(m) => {
            m.abandon(p);
            false
        }
    }
}

/// Try to parse a declaration of a file or a class body. No expression can
/// stand there, so a `{` where a declaration is due opens the body of a
/// function with no `fun` and no name, as in kotlinc: the `{` has the one
/// error, and the block is parsed up to its `}`.
pub(crate) fn parse_top_level_or_member_declaration(p: &mut Parser) -> bool {
    match parse_common_declaration(p) {
        Ok(()) => true,
        Err(m) if p.at(SyntaxKind::L_BRACE) => {
            p.error_context_diagnostic(DiagnosticKind::KUnexpectedInDeclaration);
            parse_fun_body(p);
            m.complete(p, SyntaxKind::KT_ANONYMOUS_FUN_EXPR);
            true
        }
        Err(m) => {
            m.abandon(p);
            false
        }
    }
}

/// Parse a declaration that a keyword starts, past its modifiers. Without
/// one, returns the node that holds the modifiers, still open.
fn parse_common_declaration(p: &mut Parser) -> Result<(), Marker> {
    // Skip modifiers first (they're optional before any declaration)
    let m = p.start();
    // Remember if modifiers include class-type keywords before consuming them
    let has_enum_mod = has_modifier_before_class(p, "enum");
    let has_expect_mod = has_modifier_before_class(p, "expect");
    let has_external_mod = has_modifier_before_class(p, "external");
    let mut modifiers = parse_modifiers_flags(p);

    // Handle `context(...)` clause (context parameters)
    if p.at(SyntaxKind::IDENT) && p.current_text() == "context" && p.nth(1) == SyntaxKind::L_PAREN {
        parse_context_receiver_list(p);
        // After context clause, there may be more modifiers
        modifiers = modifiers.union(parse_modifiers_flags(p));
    }

    match p.current() {
        SyntaxKind::KT_CLASS_KW | SyntaxKind::KT_INTERFACE_KW => {
            parse_class_or_interface(p, m, has_enum_mod, has_expect_mod, has_external_mod);
            return Ok(());
        }
        SyntaxKind::KT_FUN_KW => {
            parse_fun_decl(p, m, modifiers.is_inline);
            return Ok(());
        }
        SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW => {
            parse_property_decl(p, m, modifiers.is_const);
            return Ok(());
        }
        SyntaxKind::KT_OBJECT_KW => {
            parse_object_decl(p, m, has_expect_mod, has_external_mod);
            return Ok(());
        }
        SyntaxKind::KT_TYPEALIAS_KW => {
            parse_typealias_decl(p, m);
            return Ok(());
        }
        SyntaxKind::IDENT => {
            let text = p.current_text().to_owned();
            match text.as_str() {
                "enum" if p.nth(1) == SyntaxKind::KT_CLASS_KW => {
                    p.bump();
                    parse_class_or_interface(p, m, true, has_expect_mod, has_external_mod);
                    return Ok(());
                }
                "data" if p.nth(1) == SyntaxKind::KT_CLASS_KW => {
                    p.bump();
                    parse_class_or_interface(p, m, false, has_expect_mod, has_external_mod);
                    return Ok(());
                }
                "sealed"
                    if p.nth(1) == SyntaxKind::KT_CLASS_KW
                        || p.nth(1) == SyntaxKind::KT_INTERFACE_KW =>
                {
                    p.bump();
                    parse_class_or_interface(p, m, false, has_expect_mod, has_external_mod);
                    return Ok(());
                }
                "annotation" if p.nth(1) == SyntaxKind::KT_CLASS_KW => {
                    p.bump();
                    parse_class_or_interface(p, m, false, has_expect_mod, has_external_mod);
                    return Ok(());
                }
                "value" if p.nth(1) == SyntaxKind::KT_CLASS_KW => {
                    p.bump();
                    parse_class_or_interface(p, m, false, has_expect_mod, has_external_mod);
                    return Ok(());
                }
                "companion" if p.nth(1) == SyntaxKind::KT_OBJECT_KW => {
                    p.bump();
                    parse_object_decl(p, m, has_expect_mod, has_external_mod);
                    return Ok(());
                }
                "constructor" if p.in_class_body() => {
                    parse_secondary_constructor(p, m);
                    return Ok(());
                }
                "init" => {
                    parse_init_block(p, m);
                    return Ok(());
                }
                _ => {}
            }
        }
        _ => {}
    }

    Err(m)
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
