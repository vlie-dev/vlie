// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Function Declaration ===

/// What the part of a function before its return type holds.
#[derive(Clone, Copy)]
pub(crate) struct FunHeader {
    /// Whether the function has a name.
    pub(crate) has_name: bool,
    /// Whether the function has type parameters.
    pub(crate) has_type_params: bool,
}

/// Parse what stands between `fun` and the return type of a function, with or
/// without a name: `<T> Type.name(params)`.
pub(crate) fn parse_fun_header(p: &mut Parser) -> FunHeader {
    let mut has_type_params = types::parse_optional_type_params(p);

    // Function name, possibly with receiver type (spec D12)
    let has_name = parse_fun_name_and_receiver(p);

    // Optional type parameters in deprecated postfix position: `fun foo<T>()`.
    // The canonical Kotlin syntax places type params before the name (`fun <T> foo()`),
    // but the compiler also accepts and parses (with a warning) the postfix form.
    has_type_params |= types::parse_optional_type_params(p);

    if p.at(SyntaxKind::L_PAREN) {
        parse_fun_param_list(p);
    } else {
        p.missing_token_diagnostic(DiagnosticKind::KExpectedLParen);
    }
    FunHeader {
        has_name,
        has_type_params,
    }
}

/// Parse the contract clause and the type constraints that can follow a
/// function's return type, in either order.
pub(crate) fn parse_fun_clauses(p: &mut Parser, has_type_params: bool) {
    let has_contract = parse_contract_clause(p);
    types::parse_optional_type_constraints(p, has_type_params);
    if !has_contract {
        parse_contract_clause(p);
    }
}

/// Parse the `contract [effect, ...]` clause of a function or an accessor.
/// Returns `false`, consuming nothing, when there is none.
pub(crate) fn parse_contract_clause(p: &mut Parser) -> bool {
    if !p.at(SyntaxKind::IDENT)
        || p.current_text() != "contract"
        || p.nth(1) != SyntaxKind::L_BRACKET
    {
        return false;
    }
    p.bump(); // contract
    p.with_disabled_newlines(|p| {
        p.bump(); // [
        while !p.at(SyntaxKind::R_BRACKET) && !p.at_end() {
            expressions::parse_required_expr(p);
            if !p.eat(SyntaxKind::COMMA) {
                break;
            }
        }
        if p.kt_expect_in(SyntaxKind::R_BRACKET, DiagnosticKind::KExpectedRBracket) {
            return;
        }
        // Skip what isn't an effect, up to the clause's end or the body, so
        // the function keeps its body.
        let at_clause_end = |p: &Parser| {
            matches!(
                p.current(),
                SyntaxKind::R_BRACKET
                    | SyntaxKind::L_BRACE
                    | SyntaxKind::R_BRACE
                    | SyntaxKind::EQ
                    | SyntaxKind::SEMICOLON
            )
        };
        p.skip_fault(at_clause_end);
        p.eat(SyntaxKind::R_BRACKET);
    });
    true
}

/// Whether an annotated class or interface stands where the expression after `=`
/// should. An annotated object literal is an expression.
pub(crate) fn is_expression_body_declaration(p: &Parser) -> bool {
    p.at(SyntaxKind::AT)
        && matches!(
            p.nth(skip_modifiers(p, 0)),
            SyntaxKind::KT_CLASS_KW | SyntaxKind::KT_INTERFACE_KW
        )
}

/// Parse a function's receiver, if it has one, and its name: `Type.name`, `name`,
/// or `Type.` alone in an anonymous function. Returns whether it has a name.
fn parse_fun_name_and_receiver(p: &mut Parser) -> bool {
    parse_optional_receiver(p);
    p.at(SyntaxKind::IDENT) && kt_parse_name(p)
}

/// Parse the annotations and the receiver type before an extension's name, with
/// the dot after it.
pub(super) fn parse_optional_receiver(p: &mut Parser) {
    while p.at(SyntaxKind::AT) {
        parse_annotation(p); // `@receiver:Ann`
    }
    if p.at(SyntaxKind::DOT) {
        types::expect_type(p);
        p.bump();
    } else if p.at(SyntaxKind::L_PAREN) {
        // `(FnType).name`: a parenthesized receiver ends at its own `)`.
        if looks_like_paren_receiver(p) {
            parse_extension_receiver(p, p.current_pos());
        }
    } else if let Some(dot) = receiver_dot(p) {
        parse_extension_receiver(p, p.current_pos() + dot);
    }
}

/// The offset of the dot between the receiver type at the current token and
/// the name after it: the last one of `A.B<C>?.name`, or `None` for a name with
/// no receiver.
fn receiver_dot(p: &Parser) -> Option<usize> {
    let mut last = None;
    let mut at = 0;
    while p.nth(at) == SyntaxKind::IDENT {
        at = skip_balanced_angles(p, at + 1);
        while p.nth(at) == SyntaxKind::QUESTION {
            at += 1;
        }
        if !matches!(p.nth(at), SyntaxKind::DOT | SyntaxKind::SAFE_DOT) {
            break;
        }
        last = Some(at);
        at += 1;
    }
    last
}

/// Parse an extension receiver, up to its dot at the token `end`, and the dot.
///
/// Each `?` wraps the receiver in its own `KT_NULLABLE_TYPE`; every `?` past
/// the first reports `K12012`. Both `T? .name` and `T?.name` put the question
/// mark inside the receiver, so a fused `?.` is split and only the dot belongs
/// to the enclosing declaration.
fn parse_extension_receiver(p: &mut Parser, end: usize) {
    let receiver = p.start();
    let ty = if p.at(SyntaxKind::L_PAREN) {
        types::parse_paren_type(p)
    } else {
        // All segments go into a single KT_USER_TYPE.
        let ty = p.start();
        loop {
            p.bump(); // name
            if p.at(SyntaxKind::LT) {
                types::parse_type_arg_list(p);
            }
            if !(p.at(SyntaxKind::DOT) && p.current_pos() < end && p.nth(1) == SyntaxKind::IDENT) {
                break;
            }
            p.bump(); // .
        }
        ty.complete(p, SyntaxKind::KT_USER_TYPE)
    };
    types::split_safe_dot_nullable(p, ty);
    receiver.complete(p, SyntaxKind::KT_RECEIVER_TYPE);
    p.kt_expect_in(SyntaxKind::DOT, DiagnosticKind::KExpectedDot);
}

/// Parse function parameter list: `(name: Type, name: Type = default)`
pub(crate) fn parse_fun_param_list(p: &mut Parser) {
    let m = p.start();
    let saved_ctx = p.context_error_code;
    p.with_disabled_newlines(|p| {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInParameterList);
        p.bump(); // (
        parse_comma_list(
            p,
            SyntaxKind::R_PAREN,
            DiagnosticKind::KUnexpectedInParameterList,
            crate::parser::kotlin::statements::at_unclosed_parameter_list_end,
            parse_fun_param,
        );
        p.kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
    });
    p.context_error_code = saved_ctx;
    m.complete(p, SyntaxKind::KT_PARAM_LIST);
}

/// Parse a single function parameter: `vararg name: Type = default`
fn parse_fun_param(p: &mut Parser) {
    let m = p.start();
    let before = p.current_pos();
    parse_param_modifiers(p);
    // Optional val/var (valid in primary constructors, error elsewhere but still parse)
    if p.at(SyntaxKind::KT_VAL_KW) || p.at(SyntaxKind::KT_VAR_KW) {
        p.bump();
    }
    kt_parse_name(p);
    types::parse_type_clause(p);
    if p.eat(SyntaxKind::EQ) {
        expressions::parse_required_expr(p);
    }
    m.complete_unless_empty(p, before, SyntaxKind::KT_PARAM);
}
