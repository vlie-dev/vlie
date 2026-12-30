// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Class / Interface ===

/// Whether a primary constructor starts at the current token: its parameter
/// list or the `constructor` keyword, past annotations and modifiers.
pub(crate) fn at_primary_constructor(p: &Parser) -> bool {
    let at = skip_modifiers(p, 0);
    p.nth(at) == SyntaxKind::L_PAREN || p.nth_is_ident(at, "constructor")
}

/// Parse primary constructor: `[modifiers] constructor(val x: Int, y: String)` or just `(params)`
pub(crate) fn parse_primary_constructor(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    let m = p.start();
    if is_modifier_start(p) {
        parse_modifiers(p);
    }
    let has_ctor = p.at_ident("constructor");
    if has_ctor {
        p.bump();
    }
    // Parameter list wrapped in KT_CLASS_PARAM_LIST (matches PSI VALUE_PARAMETER_LIST)
    let has_parens = p.at(SyntaxKind::L_PAREN);
    if has_parens {
        let list_m = p.start();
        p.with_disabled_newlines(|p| {
            if p.context_error_code.is_none() {
                p.context_error_code = Some(DiagnosticKind::KUnexpectedInClassParameterList);
            }
            p.bump(); // (
            parse_comma_list(
                p,
                SyntaxKind::R_PAREN,
                DiagnosticKind::KUnexpectedInClassParameterList,
                crate::parser::kotlin::statements::at_unclosed_parameter_list_end,
                parse_class_param,
            );
            p.kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
        });
        list_m.complete(p, SyntaxKind::KT_CLASS_PARAM_LIST);
    } else if has_ctor {
        p.missing_token_diagnostic(DiagnosticKind::KExpectedLParen);
    }
    m.complete(p, SyntaxKind::KT_PRIMARY_CONSTRUCTOR);
    p.context_error_code = saved_ctx;
}

/// Parse a class parameter: `val name: Type = default` or just `name: Type`
pub(crate) fn parse_class_param(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInClassParameterList);
    }
    let m = p.start();
    let before = p.current_pos();
    parse_param_modifiers(p);
    // Optional val/var
    if p.at(SyntaxKind::KT_VAL_KW) || p.at(SyntaxKind::KT_VAR_KW) {
        p.bump();
    }
    // Name
    let named = kt_parse_name(p);
    // Type
    if p.at(SyntaxKind::COLON) {
        types::parse_type_clause(p);
    } else if named {
        p.missing_token_diagnostic(DiagnosticKind::KExpectedType);
    }
    // Default value
    if p.eat(SyntaxKind::EQ) {
        expressions::parse_required_expr(p);
    }
    m.complete_unless_empty(p, before, SyntaxKind::KT_CLASS_PARAM);
    p.context_error_code = saved_ctx;
}

/// What the declaration around a class body says about its members.
#[derive(Clone, Copy, Default)]
pub(crate) struct ClassBody {
    /// Whether the body starts with enum entries.
    pub(crate) is_enum: bool,
    /// Whether a member function may omit its body, although a class nested
    /// in this one may not leave out its members' bodies.
    pub(crate) is_interface: bool,
    /// Whether no declaration at any depth of it has a body.
    pub(crate) is_bodiless: bool,
}

/// Whether a modifier keyword at `offset` is an enum entry's name, which it is
/// only before a `,`, a `;`, the `}`, arguments or a body:
/// `enum class E { inline, open(2), data { } }`.
pub(crate) fn is_entry_name_at(p: &Parser, offset: usize) -> bool {
    matches!(
        p.nth(offset + 1),
        SyntaxKind::COMMA
            | SyntaxKind::SEMICOLON
            | SyntaxKind::R_BRACE
            | SyntaxKind::L_PAREN
            | SyntaxKind::L_BRACE
    )
}

/// Whether an enum entry starts at the current token: a name past annotations
/// and modifiers. `in` isn't one of an entry's modifiers, and a later stage
/// rejects it.
pub(crate) fn at_enum_entry(p: &Parser) -> bool {
    let mut at = 0;
    loop {
        at = skip_annotations(p, at);
        match p.nth(at) {
            SyntaxKind::KT_IN_KW => at += 1,
            SyntaxKind::IDENT
                if is_modifier_keyword(p.nth_text(at)) && !is_entry_name_at(p, at) =>
            {
                at += 1;
            }
            SyntaxKind::IDENT => return !matches!(p.nth_text(at), "constructor" | "init"),
            _ => return false,
        }
    }
}
