// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Function Type ===

/// Parse a function type: `(A, B) -> C` or `suspend (A, B) -> C` or `suspend Recv.(A) -> C`
pub(crate) fn parse_function_type(p: &mut Parser, has_suspend: bool) -> CompletedMarker {
    let m = p.start();
    let saved_ctx = p.context_error_code;
    if has_suspend {
        p.bump(); // first `suspend` (IDENT)
        // Emit error for any additional `suspend` modifiers (Kotlin allows at most one).
        while p.at(SyntaxKind::IDENT)
            && p.current_text() == "suspend"
            && p.nth(1) != SyntaxKind::DOT
            && p.nth(1) != SyntaxKind::SAFE_DOT
        {
            p.error_diagnostic(DiagnosticKind::KDuplicateSuspendModifier);
            p.bump();
        }
    }
    // Context receivers: `context(T, U) () -> R` or `suspend context(T) () -> R`
    if p.at(SyntaxKind::IDENT) && p.current_text() == "context" && p.nth(1) == SyntaxKind::L_PAREN {
        let ctx_m = p.start();
        p.bump(); // context
        p.with_disabled_newlines(|p| {
            p.bump(); // (
            if !p.at(SyntaxKind::R_PAREN) {
                expect_type(p);
                while p.eat(SyntaxKind::COMMA) {
                    if p.at(SyntaxKind::R_PAREN) {
                        break; // trailing comma
                    }
                    expect_type(p);
                }
            }
            let inner_saved = p.context_error_code;
            p.context_error_code = Some(DiagnosticKind::KExpectedRParen);
            p.kt_expect(SyntaxKind::R_PAREN);
            p.context_error_code = inner_saved;
        });
        ctx_m.complete(p, SyntaxKind::KT_CONTEXT_RECEIVER_LIST);
        // After context receivers, there may be an additional `suspend` modifier
        while p.at(SyntaxKind::IDENT)
            && p.current_text() == "suspend"
            && p.nth(1) != SyntaxKind::DOT
            && p.nth(1) != SyntaxKind::SAFE_DOT
        {
            p.bump();
        }
    }
    // Optional receiver type: `RecvType.(params) -> Ret`
    if p.at(SyntaxKind::IDENT) {
        // Parse user type as receiver, then expect DOT + (
        let _user_type = parse_user_type(p);
        // After user type, check for `.(`  or `?.(` which indicates receiver
        if (p.at(SyntaxKind::DOT) || p.at(SyntaxKind::SAFE_DOT)) && p.nth(1) == SyntaxKind::L_PAREN
        {
            // It's a receiver type — DOT/SAFE_DOT is consumed, then params follow
            p.bump(); // . or ?.
        } else if p.at(SyntaxKind::L_PAREN) {
            p.error_diagnostic(DiagnosticKind::KExpectedDotBeforeFunType);
        }
    }
    // Parameter list wrapped in KT_PARAM_LIST (matches PSI VALUE_PARAMETER_LIST)
    parse_function_type_param_list(p);
    // Arrow and return type
    p.context_error_code = Some(DiagnosticKind::KExpectedArrow);
    p.kt_expect(SyntaxKind::ARROW);
    p.context_error_code = saved_ctx;
    expect_type(p);
    m.complete(p, SyntaxKind::KT_FUNCTION_TYPE)
}

/// Parse function type parameter list `(A, B)` and wrap in `KT_PARAM_LIST`.
pub(crate) fn parse_function_type_param_list(p: &mut Parser) {
    let list_m = p.start();
    let saved_ctx = p.context_error_code;
    p.context_error_code = Some(DiagnosticKind::KUnexpectedInFunctionType);
    p.kt_expect(SyntaxKind::L_PAREN);
    if !p.at(SyntaxKind::R_PAREN) {
        parse_function_type_param(p);
        skip_to_fn_type_param_recovery(p);
        while p.eat(SyntaxKind::COMMA) {
            if p.at(SyntaxKind::R_PAREN) {
                break;
            }
            parse_function_type_param(p);
            skip_to_fn_type_param_recovery(p);
        }
    }
    p.kt_expect(SyntaxKind::R_PAREN);
    p.context_error_code = saved_ctx;
    list_m.complete(p, SyntaxKind::KT_PARAM_LIST);
}

/// Skip stuck tokens in a function type parameter list up to `,` or `)`.
fn skip_to_fn_type_param_recovery(p: &mut Parser) {
    if p.at(SyntaxKind::R_PAREN) || p.at(SyntaxKind::COMMA) || p.at_end() {
        return;
    }
    let rec = p.start();
    while !p.at(SyntaxKind::R_PAREN)
        && !p.at(SyntaxKind::COMMA)
        && !p.at_end()
        && !matches!(
            p.current(),
            SyntaxKind::L_BRACE | SyntaxKind::R_BRACE | SyntaxKind::SEMICOLON
        )
    {
        p.bump_any();
    }
    rec.complete(p, SyntaxKind::ERROR);
}

/// Parse a function type parameter: optionally `[annotations] [modifier] name: Type [= default]`
/// or just `Type`.
pub(crate) fn parse_function_type_param(p: &mut Parser) {
    let m = p.start();
    // Annotations/modifiers before the type or parameter name.
    // Guard: IDENT followed by `:` is the parameter name, not a modifier.
    let mut has_modifiers = false;
    let mod_m = p.start();
    while p.at(SyntaxKind::AT)
        || (p.at(SyntaxKind::IDENT)
            && crate::parser::kotlin::declarations::is_modifier_keyword_pub(p.current_text())
            // `suspend` is valid as a function-type modifier (e.g. `suspend () -> Unit`);
            // leave it for `expect_type` rather than banning it here.
            && p.current_text() != "suspend"
            && p.nth(1) != SyntaxKind::COLON)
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
    m.complete(p, SyntaxKind::KT_PARAM);
}
/// Parse a parenthesized type: `(Type)`
pub(crate) fn parse_paren_type(p: &mut Parser) -> CompletedMarker {
    let m = p.start();
    let saved_ctx = p.context_error_code;
    p.context_error_code = Some(DiagnosticKind::KExpectedLParen);
    p.kt_expect(SyntaxKind::L_PAREN);
    parse_paren_type_inner(p);
    p.context_error_code = Some(DiagnosticKind::KExpectedRParen);
    p.kt_expect(SyntaxKind::R_PAREN);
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
