// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Declaration Dispatch ===

/// Try to parse a declaration. Returns false if current token doesn't start one,
/// past the modifiers it consumed.
pub(crate) fn parse_declaration(p: &mut Parser) -> bool {
    let Ok(_native) = p.enter_native(DiagnosticKind::KInternalLimit) else {
        return true;
    };
    let m = p.start();
    let mut modifiers = parse_modifiers(p);
    // Context parameters can stand before the modifiers or after some of them.
    if at_context_clause(p) {
        parse_context_receiver_list(p);
        modifiers = modifiers.union(parse_modifiers(p));
    }

    match p.current() {
        SyntaxKind::KT_CLASS_KW | SyntaxKind::KT_INTERFACE_KW => {
            parse_class_or_interface(p, m, modifiers);
        }
        SyntaxKind::KT_FUN_KW => parse_fun_decl(p, m, modifiers),
        SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW => {
            parse_property_decl(p, m, modifiers.is_const);
        }
        SyntaxKind::KT_OBJECT_KW => parse_object_decl(p, m, modifiers),
        SyntaxKind::KT_TYPEALIAS_KW => parse_typealias_decl(p, m),
        SyntaxKind::IDENT if p.current_text() == "constructor" && p.in_class_body() => {
            parse_secondary_constructor(p, m);
        }
        SyntaxKind::IDENT if p.current_text() == "init" => parse_init_block(p, m),
        _ => {
            m.abandon(p);
            return false;
        }
    }
    true
}

/// Parse a declaration, or nothing when none starts at the current token. A
/// line of its own can hold a name that is also a modifier, so the answer is
/// kept for each keyword of the run that leads to no declaration.
pub(crate) fn try_parse_declaration(p: &mut Parser) -> bool {
    p.try_declaration(parse_declaration, modifier_keyword_run)
}

/// Whether the current token opens a `context(...)` clause.
fn at_context_clause(p: &Parser) -> bool {
    p.at_ident("context") && p.nth(1) == SyntaxKind::L_PAREN
}

/// Whether the `context(...)` at the current token is the clause of an
/// anonymous function or a lambda, and not a call.
///
/// `fun` or `{` follows the clause, and a parameter of it has a type. A call
/// has a `:` in no argument of its own, so `context(Foo()) { }` is a call with
/// a trailing lambda.
pub(crate) fn looks_like_context_lambda(p: &Parser) -> bool {
    let Some(end) = p.group_end(1) else {
        return false;
    };
    matches!(p.nth(end), SyntaxKind::KT_FUN_KW | SyntaxKind::L_BRACE)
        && types::has_named_parameter(p, 1, end)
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
        parse_comma_list(
            p,
            SyntaxKind::R_PAREN,
            DiagnosticKind::KUnexpectedInParameterList,
            crate::parser::kotlin::statements::at_unclosed_parameter_list_end,
            parse_context_parameter,
        );
        p.kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
    });
    ctx.complete(p, SyntaxKind::KT_CONTEXT_RECEIVER_LIST);
}

/// Parse a context parameter, `name: Type`, or a legacy context receiver,
/// which is a type alone: `context(Scope<T>, a.b.Logger)`.
fn parse_context_parameter(p: &mut Parser) {
    let param = p.start();
    let before = p.current_pos();
    parse_modifiers_while(p, |p| is_typed_param_modifier_at(p, 0));
    if p.at(SyntaxKind::KT_VAL_KW) || p.at(SyntaxKind::KT_VAR_KW) {
        p.bump();
    }
    if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::COLON {
        p.bump(); // parameter name
        p.bump(); // :
        types::expect_type_after(p);
    } else {
        types::parse_type(p);
    }
    if p.eat(SyntaxKind::EQ) {
        expressions::parse_required_expr(p);
    }
    param.complete_unless_empty(p, before, SyntaxKind::KT_PARAM);
}
