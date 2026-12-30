// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;
use crate::parser::kotlin::lists::ListEnd;

// === Function Type ===

/// Parse a function type from its first token: any `suspend` and
/// `context(...)` prefixes, an optional receiver, the parameters and the
/// return type.
///
/// `(A) -> B`, `suspend (A) -> B`, `A?.(B) -> C`, `context(A) suspend B.() -> C`
pub(crate) fn parse_function_type(p: &mut Parser) -> CompletedMarker {
    let m = p.start();
    eat_suspend_modifiers(p);
    if at_context_type_list(p) {
        parse_context_type_list(p);
        eat_suspend_modifiers(p);
    }
    let has_receiver = !(p.at(SyntaxKind::L_PAREN) && looks_like_function_type(p));
    if has_receiver && matches!(p.current(), SyntaxKind::IDENT | SyntaxKind::L_PAREN) {
        let receiver = if p.at(SyntaxKind::L_PAREN) {
            parse_paren_type(p)
        } else {
            parse_user_type(p)
        };
        split_safe_dot_nullable(p, receiver);
        if p.at(SyntaxKind::DOT) {
            p.bump();
        } else if p.at(SyntaxKind::L_PAREN) {
            p.missing_token_diagnostic(DiagnosticKind::KExpectedDotBeforeFunType);
        }
    }
    parse_function_type_signature(p);
    m.complete(p, SyntaxKind::KT_FUNCTION_TYPE)
}

/// Turn the parsed type `ty` into the receiver of a function type when `.(`
/// or `?.(` follows it: `A.(B) -> C`.
pub(crate) fn parse_receiver_function_type(p: &mut Parser, ty: CompletedMarker) -> CompletedMarker {
    if !matches!(p.current(), SyntaxKind::DOT | SyntaxKind::SAFE_DOT)
        || p.nth(1) != SyntaxKind::L_PAREN
    {
        return ty;
    }
    let receiver = split_safe_dot_nullable(p, ty);
    let m = receiver.precede(p);
    p.bump(); // .
    parse_function_type_signature(p);
    m.complete(p, SyntaxKind::KT_FUNCTION_TYPE)
}

/// Parse `(params) -> Ret`.
pub(crate) fn parse_function_type_signature(p: &mut Parser) {
    p.with_disabled_newlines(parse_function_type_param_list);
    p.kt_expect_in(SyntaxKind::ARROW, DiagnosticKind::KExpectedArrow);
    expect_type(p);
}

/// Consume the `suspend` modifiers of a function type and report each one past
/// the first. `suspend.Foo` names a type.
fn eat_suspend_modifiers(p: &mut Parser) {
    let mut first = true;
    while p.at(SyntaxKind::IDENT)
        && p.current_text() == "suspend"
        && !matches!(p.nth(1), SyntaxKind::DOT | SyntaxKind::SAFE_DOT)
    {
        if !first {
            p.error_diagnostic(DiagnosticKind::KDuplicateSuspendModifier);
        }
        first = false;
        p.bump();
    }
}

/// Whether the parser is at the `context(...)` prefix of a function type.
pub(crate) fn at_context_type_list(p: &Parser) -> bool {
    p.at(SyntaxKind::IDENT) && p.current_text() == "context" && p.nth(1) == SyntaxKind::L_PAREN
}

/// Parse the `context(A, b: B)` prefix of a function type. Each entry is any
/// type, or a `KT_PARAM` when it is named.
fn parse_context_type_list(p: &mut Parser) {
    let m = p.start();
    p.bump(); // context
    p.with_disabled_newlines(|p| {
        p.bump(); // (
        while !p.at(SyntaxKind::R_PAREN) && !p.at_end() {
            if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::COLON {
                let param = p.start();
                crate::parser::kotlin::declarations::kt_parse_name(p);
                p.bump(); // :
                expect_type(p);
                param.complete(p, SyntaxKind::KT_PARAM);
            } else {
                expect_type(p);
            }
            if !p.eat(SyntaxKind::COMMA) {
                break;
            }
        }
        p.kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
    });
    m.complete(p, SyntaxKind::KT_CONTEXT_RECEIVER_LIST);
}

/// Parse function type parameter list `(A, B)` and wrap in `KT_PARAM_LIST`.
pub(crate) fn parse_function_type_param_list(p: &mut Parser) {
    const END: ListEnd = ListEnd {
        token: SyntaxKind::R_PAREN,
        missing: DiagnosticKind::KExpectedRParen,
    };
    let list_m = p.start();
    let saved_ctx = p.context_error_code;
    p.context_error_code = Some(DiagnosticKind::KUnexpectedInFunctionType);
    p.kt_expect(SyntaxKind::L_PAREN);
    let mut faulty = false;
    if !p.at(SyntaxKind::R_PAREN) {
        parse_function_type_param(p);
        faulty |= END.recover(p, skip_to_fn_type_param_recovery);
        while p.eat(SyntaxKind::COMMA) {
            if p.at(SyntaxKind::R_PAREN) {
                break;
            }
            parse_function_type_param(p);
            faulty |= END.recover(p, skip_to_fn_type_param_recovery);
        }
    }
    END.close(p, faulty);
    p.context_error_code = saved_ctx;
    list_m.complete(p, SyntaxKind::KT_PARAM_LIST);
}

/// Skip stuck tokens in a function type parameter list up to `,` or `)`.
fn skip_to_fn_type_param_recovery(p: &mut Parser) {
    p.skip_to_recovery_point(|p| {
        matches!(
            p.current(),
            SyntaxKind::R_PAREN
                | SyntaxKind::COMMA
                | SyntaxKind::L_BRACE
                | SyntaxKind::R_BRACE
                | SyntaxKind::SEMICOLON
        )
    });
}

/// Parse a function type parameter: optionally `[annotations] [modifier] name: Type [= default]`
/// or just `Type`.
pub(crate) fn parse_function_type_param(p: &mut Parser) {
    let m = p.start();
    let before = p.current_pos();
    // Annotations/modifiers before the type or parameter name.
    // Guard: a keyword that is the parameter name or the type is not a modifier.
    let mut has_modifiers = false;
    let mod_m = p.start();
    while p.at(SyntaxKind::AT)
        || (crate::parser::kotlin::declarations::at_type_param_modifier_keyword(p)
            // `suspend` is valid as a function-type modifier (e.g. `suspend () -> Unit`);
            // leave it for `expect_type` rather than banning it here.
            && p.current_text() != "suspend")
        || (p.at(SyntaxKind::KT_IN_KW) && p.nth(1) != SyntaxKind::COLON)
    {
        has_modifiers = true;
        if p.at(SyntaxKind::AT) {
            parse_type_annotation(p);
        } else {
            p.error_and_bump_diagnostic(DiagnosticKind::KModifierNotAllowedInFunType);
        }
    }
    if has_modifiers {
        // PSI puts annotations inside TYPE_REFERENCE(MODIFIER_LIST(...), actual_type).
        // TYPE_REFERENCE is transparent, so MODIFIER_LIST is promoted to VALUE_PARAMETER level.
        // MODIFIER_LIST normalizes to KT_MODIFIER_LIST — always emit it, even for anonymous
        // parameters that have only annotations and no name+colon.
        mod_m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
    } else {
        mod_m.abandon(p);
    }

    // `val` / `var` are not valid in function type parameters.
    if p.at(SyntaxKind::KT_VAL_KW) || p.at(SyntaxKind::KT_VAR_KW) {
        p.error_and_bump_diagnostic(DiagnosticKind::KValVarNotAllowedInFunType);
    }

    // Check if `IDENT :` (named parameter, after annotations/modifiers)
    if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::COLON {
        // Named function-type parameter binds a name → KT_NAME.
        crate::parser::kotlin::declarations::kt_parse_name(p);
        p.bump(); // :
    }
    expect_type(p);
    // Default values are not valid in function type parameters.
    if p.at(SyntaxKind::EQ) {
        let err = p.start();
        p.error_diagnostic(DiagnosticKind::KFunTypeParamNoDefault);
        p.bump(); // =
        crate::parser::kotlin::expressions::parse_expr(p);
        err.complete(p, SyntaxKind::ERROR);
    }
    m.complete_unless_empty(p, before, SyntaxKind::KT_PARAM);
}
/// Parse a parenthesized type: `(Type)`
pub(crate) fn parse_paren_type(p: &mut Parser) -> CompletedMarker {
    let m = p.start();
    let saved_ctx = p.context_error_code;
    p.context_error_code = Some(DiagnosticKind::KExpectedLParen);
    p.kt_expect(SyntaxKind::L_PAREN);
    parse_paren_type_inner(p);
    p.context_error_code = Some(DiagnosticKind::KExpectedRParen);
    p.kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
    p.context_error_code = saved_ctx;
    m.complete(p, SyntaxKind::KT_PAREN_TYPE)
}

/// Parse the content between `(` and `)` of a parenthesized type.
/// Handles optional leading annotations/`suspend` wrapped in KT_MODIFIER_LIST,
/// then the inner type. Used by both `parse_paren_type` and `parse_type` (for
/// the case where annotations precede a paren type).
pub(crate) fn parse_paren_type_inner(p: &mut Parser) {
    // Annotations and `suspend` inside parenthesized types are wrapped in KT_MODIFIER_LIST.
    // E.g. `(@A @B Int)` → KT_PAREN_TYPE { KT_MODIFIER_LIST { @A, @B }, KT_USER_TYPE }
    // E.g. `(suspend () -> T)` → KT_PAREN_TYPE { KT_MODIFIER_LIST { suspend }, KT_FUNCTION_TYPE }
    let has_annotations = p.at(SyntaxKind::AT);
    let has_suspend = p.at(SyntaxKind::IDENT) && p.current_text() == "suspend";
    if has_annotations || has_suspend {
        let mod_m = p.start();
        while p.at(SyntaxKind::AT) {
            parse_type_annotation(p);
        }
        if p.at(SyntaxKind::IDENT) && p.current_text() == "suspend" {
            p.bump(); // suspend
        }
        mod_m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
    }
    expect_type(p);
}
