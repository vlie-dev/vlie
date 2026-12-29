// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;
use crate::parser::core::MemberBodies;

// === Function Declaration ===

/// Parse function declaration: `fun <T> Type.name(params): RetType { body }`
/// When there is no function name, emits `KT_ANONYMOUS_FUN_EXPR` instead of `KT_FUN_DECL`
/// to match the Kotlin compiler's PSI tree for nameless functions.
/// The body of an `inline` function is kept in diet mode, because it is needed for
/// inlining at call sites.
pub(crate) fn parse_fun_decl(
    p: &mut Parser,
    m: crate::parser::marker::Marker,
    modifiers: ConsumedModifiers,
) {
    let body_required = !modifiers.is_abstract
        && !modifiers.is_bodiless
        && (p.in_local_body || p.member_bodies == MemberBodies::Required);
    p.bump(); // fun
    let has_name = parse_fun_signature(p);

    // Optional body (block or `= expr`). An `inline` function's body stays in full, with
    // every declaration inside it, even in a diet parse.
    if p.at(SyntaxKind::L_BRACE) || p.at(SyntaxKind::EQ) {
        if modifiers.is_inline {
            p.with_full_bodies(parse_fun_body);
        } else {
            parse_fun_body(p);
        }
    } else if body_required && has_name {
        // Named concrete function without body: emit ERROR node + diagnostic.
        // Anonymous functions like `fun T.()` used as type values are valid without a body.
        // HIR lowering sees ERROR → Some(Expr::Missing).
        let em = p.start();
        p.error_diagnostic(DiagnosticKind::KConcreteFunctionWithoutBody);
        em.complete(p, SyntaxKind::ERROR);
    }

    let kind = if has_name {
        SyntaxKind::KT_FUN_DECL
    } else {
        SyntaxKind::KT_ANONYMOUS_FUN_EXPR
    };
    m.complete(p, kind);
}

/// Parse what stands between `fun` and the body of a function, with or without
/// a name: `<T> Type.name(params): RetType where T : A`. Returns whether it has
/// a name.
pub(crate) fn parse_fun_signature(p: &mut Parser) -> bool {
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

    types::parse_type_clause(p);

    // Optional contract clause and type constraint list, in either order
    let has_contract = parse_contract_clause(p);
    types::parse_optional_type_constraints(p, has_type_params);
    if !has_contract {
        parse_contract_clause(p);
    }
    has_name
}

/// Parse the `contract [effect, ...]` clause of a function or an accessor.
/// Returns `false`, consuming nothing, when there is none.
pub(super) fn parse_contract_clause(p: &mut Parser) -> bool {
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

/// Parse a function's block body or `= expr` body, skipping it in diet mode.
fn parse_fun_body(p: &mut Parser) {
    if p.at(SyntaxKind::L_BRACE) {
        if p.is_diet() {
            p.diet_skip_block();
        } else {
            crate::parser::kotlin::statements::parse_body_block(p);
        }
    } else if p.is_diet() {
        p.diet_skip_expression_body();
    } else {
        p.bump(); // =
        // After `=`, check if this is an annotated declaration (e.g. `= @Anno class Foo {}`)
        // which PSI includes as a local declaration in the function body. Kotlin requires
        // an expression here (EXPRESSION_EXPECTED) — a declaration isn't valid, so flag it.
        if is_expression_body_declaration(p) {
            p.error_diagnostic(DiagnosticKind::KExpressionBodyIsDeclaration);
            parse_declaration(p);
        } else {
            expressions::parse_required_expr(p);
        }
        // A `;` after an expression body ends the body. In a block, the next
        // statement still has to start on a line of its own.
        if p.in_local_body {
            p.eat(SyntaxKind::SEMICOLON);
        }
    }
}

/// Whether an annotated class or interface stands where the expression after `=`
/// should. An annotated object literal is an expression.
fn is_expression_body_declaration(p: &Parser) -> bool {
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
    if p.at(SyntaxKind::L_PAREN) {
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
        p.context_error_code = Some(DiagnosticKind::KExpectedRParen);
        p.kt_expect(SyntaxKind::R_PAREN);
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
