// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Declaration Dispatch ===

/// Try to parse a declaration of a file or a class body. No expression can
/// stand there, so a `{` where a declaration is due opens the body of a
/// function with no `fun` and no name, as in kotlinc: the `{` has the one
/// error, and the block is parsed up to its `}`.
/// A failed attempt is memoized for the modifier run that starts it.
pub(crate) fn parse_top_level_or_member_declaration(p: &mut Parser) -> bool {
    let Some((at, checkpoint)) = p.begin_try_declaration() else {
        return false;
    };
    let found = crate::parser::kotlin::driver::run_parse_top_level_or_member_declaration(p);
    if !found {
        p.fail_try_declaration(at, checkpoint, modifier_keyword_run);
    }
    found
}

/// Whether the current token opens a `context(...)` clause.
pub(crate) fn at_context_clause(p: &Parser) -> bool {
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
        types::expect_type_after(p);
    }
    if p.eat(SyntaxKind::EQ) {
        expressions::parse_required_expr(p);
    }
    param.complete_unless_empty(p, before, SyntaxKind::KT_PARAM);
}
