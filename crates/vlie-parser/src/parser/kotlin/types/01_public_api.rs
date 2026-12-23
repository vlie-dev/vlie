// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Public API ===

/// Parse a required type reference. Emits error if no type can be parsed.
pub(crate) fn expect_type(p: &mut Parser) -> CompletedMarker {
    parse_type(p).unwrap_or_else(|| {
        let m = p.start();
        p.error_diagnostic(
            p.context_error_code
                .unwrap_or(DiagnosticKind::KExpectedType),
        );
        m.complete(p, SyntaxKind::ERROR)
    })
}

/// Parse a Kotlin type reference (returns None on failure).
pub(crate) fn parse_type(p: &mut Parser) -> Option<CompletedMarker> {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KExpectedType);
    }
    // Optional annotations before type.
    //   - Annotations before `(T)` plain paren → KT_MODIFIER_LIST inside KT_PAREN_TYPE
    //   - Annotations before `(params) -> Ret` → KT_MODIFIER_LIST before KT_FUNCTION_TYPE
    //   - Annotations before other types        → bare KT_ANNOTATION siblings
    if p.at(SyntaxKind::AT) {
        let ann_m = p.start();
        while p.at(SyntaxKind::AT) {
            parse_type_annotation(p);
        }

        if p.at(SyntaxKind::L_PAREN)
            && !looks_like_function_type(p)
            && !paren_is_followed_by_nullable(p)
        {
            // Annotations before a plain paren type `(T)` (not function, not nullable):
            // annotation becomes the first child of KT_PAREN_TYPE.
            let mod_list = ann_m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
            let paren_m = mod_list.precede(p);
            p.kt_expect(SyntaxKind::L_PAREN);
            parse_paren_type_inner(p);
            p.kt_expect(SyntaxKind::R_PAREN);
            let mut ty = paren_m.complete(p, SyntaxKind::KT_PAREN_TYPE);
            // Postfix `?` (should be absent here, but handle for robustness)
            ty = parse_nullable_markers(p, ty);
            p.context_error_code = saved_ctx;
            return Some(ty);
        } else if p.at(SyntaxKind::IDENT) && p.current_text() == "suspend" {
            // Annotations before `suspend () -> R` function type: keep as KT_MODIFIER_LIST.
            ann_m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
        } else if p.at(SyntaxKind::L_PAREN) && looks_like_function_type(p) {
            // Annotations before a function type `(params) -> Ret`: keep as KT_MODIFIER_LIST.
            ann_m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
        } else {
            // Annotations before a plain type, a nullable paren type `(T)?`, or any other case:
            // bare KT_ANNOTATION siblings.
            ann_m.abandon(p);
        }
    }

    // Optional `suspend` modifier for function types.
    // Special case: `suspend (...)? ` — when `suspend` is followed by a paren type that is
    // itself nullable (e.g. `suspend (() -> Unit)?`), PSI treats `suspend` as a modifier on
    // the nullable paren type rather than as part of the function type. Emit it as a bare IDENT.
    let has_suspend = p.at(SyntaxKind::IDENT) && p.current_text() == "suspend";
    // `suspend` before a non-function-type paren:
    // Two sub-cases based on PSI structure of TYPE_REFERENCE:
    //
    //   (A) `suspend (() -> Unit)?`  — outer `(...)` is followed by `?`
    //       PSI: MODIFIER_LIST(suspend), NULLABLE_TYPE(LPAR, FUNCTION_TYPE, RPAR, QUEST)
    //       Normalized: IDENT("suspend"), KT_NULLABLE_TYPE(KT_PAREN_TYPE(KT_FUNCTION_TYPE))
    //       → emit `suspend` as bare IDENT, parse `(...)? ` normally as nullable paren type
    //
    //   (B) `suspend ( (() -> Unit)? )`  — outer `(...)` NOT followed by `?`
    //       PSI: MODIFIER_LIST(suspend), LPAR, NULLABLE_TYPE(LPAR, FUNCTION_TYPE, RPAR, QUEST), RPAR
    //       Normalized: KT_PAREN_TYPE(KT_MODIFIER_LIST(suspend), L_PAREN, KT_NULLABLE_TYPE(...), R_PAREN)
    //       → `suspend` as first child of KT_PAREN_TYPE, then paren contents
    if has_suspend && p.nth(1) == SyntaxKind::L_PAREN {
        let cp = p.checkpoint();
        p.bump(); // position at `(`
        let is_not_fn_type = !looks_like_function_type(p);
        let is_nullable = paren_is_followed_by_nullable(p);
        p.rollback(cp);
        if is_not_fn_type && is_nullable {
            // Case A: emit `suspend` as bare IDENT, then parse `(...)? ` as nullable paren
            p.bump(); // suspend → bare IDENT
        // fall through to parse_type_atom which will handle the `(`
        } else if is_not_fn_type && !is_nullable {
            // Case B: `suspend` is KT_MODIFIER_LIST first child of KT_PAREN_TYPE
            let mod_m = p.start();
            p.bump(); // suspend
            let mod_list = mod_m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
            let paren_m = mod_list.precede(p);
            p.kt_expect(SyntaxKind::L_PAREN);
            parse_paren_type_inner(p);
            p.kt_expect(SyntaxKind::R_PAREN);
            let mut ty = paren_m.complete(p, SyntaxKind::KT_PAREN_TYPE);
            ty = parse_nullable_markers(p, ty);
            p.context_error_code = saved_ctx;
            return Some(ty);
        }
        // is_fn_type: fall through with has_suspend for normal function type path
    }
    let has_suspend = p.at(SyntaxKind::IDENT) && p.current_text() == "suspend";

    // Parse the base type
    let Some(mut ty) = parse_type_atom(p, has_suspend) else {
        p.context_error_code = saved_ctx;
        return None;
    };

    // Postfix `?` — nullable type; `T??` is REDUNDANT_NULLABLE, a warning per extra `?`.
    ty = parse_nullable_markers(p, ty);

    // After nullable, check for function-type-with-receiver: `T?.(params) -> Ret`
    if (p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::L_PAREN)
        || (p.at(SyntaxKind::SAFE_DOT) && p.nth(1) == SyntaxKind::L_PAREN)
    {
        if p.at(SyntaxKind::SAFE_DOT) {
            // SAFE_DOT = ? + . — split so the ? wraps the receiver in another nullable,
            // and the . becomes the receiver accessor in the function type.
            let nullable_cm = split_safe_dot_nullable(p, ty);
            let m = nullable_cm.precede(p);
            p.bump(); // . (remainder from bump_split)
            p.with_disabled_newlines(|p| parse_function_type_param_list(p));
            p.kt_expect(SyntaxKind::ARROW);
            expect_type(p);
            ty = m.complete(p, SyntaxKind::KT_FUNCTION_TYPE);
        } else {
            let m = ty.precede(p);
            p.bump(); // .
            p.with_disabled_newlines(|p| parse_function_type_param_list(p));
            p.kt_expect(SyntaxKind::ARROW);
            expect_type(p);
            ty = m.complete(p, SyntaxKind::KT_FUNCTION_TYPE);
        }
    }

    // Definitely-non-null / intersection types: `T & Any`, `F & Any & String`
    while p.at(SyntaxKind::AMP) {
        let m = ty.precede(p);
        p.bump(); // &
        if matches!(p.context_error_code, Some(DiagnosticKind::KExpectedType)) {
            p.context_error_code = Some(DiagnosticKind::KUnexpectedInDefinitelyNonNullType);
        }
        expect_type(p);
        ty = m.complete(p, SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE);
    }

    p.context_error_code = saved_ctx;
    Some(ty)
}

/// Parse the "atom" of a type (before nullable `?` and `& Any`).
pub(crate) fn parse_type_atom(p: &mut Parser, has_suspend: bool) -> Option<CompletedMarker> {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KExpectedType);
    }
    // Function type: `(A, B) -> C` or `suspend (A) -> B`
    // Also handles: `RecvType.(A) -> B` — but receiver is parsed separately by caller
    if has_suspend {
        p.context_error_code = saved_ctx;
        // `suspend` keyword detected — must be function type
        return Some(parse_function_type(p, true));
    }

    // Context function type: `context(T, U) () -> R` or `context(T) suspend () -> R`
    if p.at(SyntaxKind::IDENT) && p.current_text() == "context" && p.nth(1) == SyntaxKind::L_PAREN {
        let m = p.start();
        let ctx_m = p.start();
        p.bump(); // context
        // Parse context parameter types: (T, U, ...)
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
            p.kt_expect(SyntaxKind::R_PAREN);
        });
        ctx_m.complete(p, SyntaxKind::KT_CONTEXT_RECEIVER_LIST);
        // Now parse the underlying function type content inline (no nested KT_FUNCTION_TYPE)
        let has_suspend_inner = p.at(SyntaxKind::IDENT) && p.current_text() == "suspend";
        if has_suspend_inner {
            p.bump(); // suspend
        }
        if p.at(SyntaxKind::L_PAREN) {
            parse_function_type_param_list(p);
            p.kt_expect(SyntaxKind::ARROW);
            expect_type(p);
        } else if p.at(SyntaxKind::IDENT) {
            // Could be receiver type: `context(T) Recv.(A) -> B`
            if parse_function_type_receiver(p) {
                p.with_disabled_newlines(|p| parse_function_type_param_list(p));
                p.kt_expect(SyntaxKind::ARROW);
                expect_type(p);
            }
        }
        p.context_error_code = saved_ctx;
        return Some(m.complete(p, SyntaxKind::KT_FUNCTION_TYPE));
    }

    let result = match p.current() {
        SyntaxKind::L_PAREN => {
            // Could be: function type `(A, B) -> C` or parenthesized type `(Type)`
            // Disambiguate: if we find `)` followed by `->`, it's a function type
            if looks_like_function_type(p) {
                Some(parse_function_type(p, false))
            } else {
                Some(parse_paren_type(p))
            }
        }
        SyntaxKind::IDENT => {
            // User type, possibly qualified
            // Could be start of function type with receiver: `Int.(String) -> Boolean`
            let user_type = parse_user_type(p);
            // After user type, check for `.(` or `?.(` which indicates function-type-with-receiver
            if (p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::L_PAREN)
                || (p.at(SyntaxKind::SAFE_DOT) && p.nth(1) == SyntaxKind::L_PAREN)
            {
                // Reinterpret: ReceiverType.( Params ) -> ReturnType
                // For SAFE_DOT (`?.`), the receiver is nullable: `T?.(params) -> Ret`.
                // PSI represents this as NULLABLE_TYPE(USER_TYPE(T), QUEST) + DOT.
                // Our lexer fuses `?.` into SAFE_DOT; split into QUESTION + DOT to match PSI.
                let receiver = if p.at(SyntaxKind::SAFE_DOT) {
                    split_safe_dot_nullable(p, user_type)
                } else {
                    user_type
                };
                let m = receiver.precede(p);
                p.bump(); // . (from split) or plain .
                p.with_disabled_newlines(|p| parse_function_type_param_list(p));
                p.kt_expect(SyntaxKind::ARROW);
                expect_type(p);
                Some(m.complete(p, SyntaxKind::KT_FUNCTION_TYPE))
            } else if p.at(SyntaxKind::L_PAREN) && looks_like_function_type(p) {
                // `IDENT (params) -> Ret` — function type with receiver missing '.' before params
                let m = user_type.precede(p);
                p.error_diagnostic(DiagnosticKind::KExpectedDotBeforeFunType);
                parse_function_type_param_list(p);
                p.context_error_code = Some(DiagnosticKind::KExpectedArrow);
                p.kt_expect(SyntaxKind::ARROW);
                p.context_error_code = saved_ctx;
                expect_type(p);
                Some(m.complete(p, SyntaxKind::KT_FUNCTION_TYPE))
            } else {
                Some(user_type)
            }
        }
        _ => None,
    };
    p.context_error_code = saved_ctx;
    result
}

/// Wrap `ty` in one `KT_NULLABLE_TYPE` per consecutive `?`. A `?` on a type
/// that is already nullable is `REDUNDANT_NULLABLE` in kotlinc, so it parses
/// and reports the warning `K12012` over that `?`.
pub(crate) fn parse_nullable_markers(p: &mut Parser, mut ty: CompletedMarker) -> CompletedMarker {
    while p.at(SyntaxKind::QUESTION) {
        if ty.kind() == SyntaxKind::KT_NULLABLE_TYPE {
            p.error_diagnostic(DiagnosticKind::KNullableTypeMultiple);
        }
        let nm = ty.precede(p);
        p.bump();
        ty = nm.complete(p, SyntaxKind::KT_NULLABLE_TYPE);
    }
    ty
}

/// Like [`parse_nullable_markers`], then splits a fused `?.` so its `?`
/// wraps `ty` and the `.` stays for the caller. Returns the wrapped type.
/// The warning covers the `?` alone, not the separator dot.
pub(crate) fn split_safe_dot_nullable(p: &mut Parser, ty: CompletedMarker) -> CompletedMarker {
    let ty = parse_nullable_markers(p, ty);
    if !p.at(SyntaxKind::SAFE_DOT) {
        return ty;
    }
    if ty.kind() == SyntaxKind::KT_NULLABLE_TYPE {
        let start = p.current_token_start();
        p.error_over(DiagnosticKind::KNullableTypeMultiple, start, start + 1);
    }
    let nm = ty.precede(p);
    p.bump_split(SyntaxKind::QUESTION, SyntaxKind::DOT);
    nm.complete(p, SyntaxKind::KT_NULLABLE_TYPE)
}

/// Parse the receiver of a function type written without a leading
/// parenthesis (`Recv.(A) -> R`, `Recv?.(A) -> R`, `Recv??.(A) -> R`): a user
/// type, its nullable markers, and the `.` or `?.` before the parameter list.
/// Returns `false`, leaving the separator unconsumed, when no `(` follows.
pub(crate) fn parse_function_type_receiver(p: &mut Parser) -> bool {
    let user_type = parse_user_type(p);
    let receiver = parse_nullable_markers(p, user_type);
    let before_params = matches!(p.current(), SyntaxKind::DOT | SyntaxKind::SAFE_DOT)
        && p.nth(1) == SyntaxKind::L_PAREN;
    if !before_params {
        return false;
    }
    if receiver.kind() == SyntaxKind::KT_NULLABLE_TYPE && p.at(SyntaxKind::SAFE_DOT) {
        split_safe_dot_nullable(p, receiver);
    }
    p.bump(); // `.`, or the `.` left by the split
    true
}
