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

/// Parse a `:` and the type it calls for, where the grammar allows the pair
/// to be absent. A type missing after the `:` is a missing type, whatever the
/// enclosing construct reports.
pub(crate) fn parse_type_clause(p: &mut Parser) {
    if p.eat(SyntaxKind::COLON) {
        expect_declared_type(p);
    }
}

/// Parse the type a consumed `:` calls for.
pub(crate) fn expect_declared_type(p: &mut Parser) {
    let saved = p.context_error_code.replace(DiagnosticKind::KExpectedType);
    expect_type(p);
    p.context_error_code = saved;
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
            p.kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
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
        let is_receiver = is_not_fn_type && paren_is_function_type_receiver(p);
        p.rollback(cp);
        if is_receiver {
            // `suspend (T).(A) -> B`: `parse_type_atom` parses the receiver.
        } else if is_not_fn_type && is_nullable {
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
            p.kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
            let mut ty = paren_m.complete(p, SyntaxKind::KT_PAREN_TYPE);
            ty = parse_nullable_markers(p, ty);
            p.context_error_code = saved_ctx;
            return Some(ty);
        }
        // is_fn_type: fall through with has_suspend for normal function type path
    }

    // Parse the base type
    let Some(mut ty) = parse_type_atom(p) else {
        p.context_error_code = saved_ctx;
        return None;
    };

    // Postfix `?` — nullable type; `T??` is REDUNDANT_NULLABLE, a warning per extra `?`.
    ty = parse_nullable_markers(p, ty);

    // `T?.(params) -> Ret`: the type parsed so far is a function type's receiver.
    ty = parse_receiver_function_type(p, ty);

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
fn parse_type_atom(p: &mut Parser) -> Option<CompletedMarker> {
    match p.current() {
        SyntaxKind::L_PAREN => Some(if looks_like_function_type(p) {
            parse_function_type(p)
        } else {
            parse_paren_type(p)
        }),
        SyntaxKind::IDENT if p.current_text() == "suspend" || at_context_type_list(p) => {
            Some(parse_function_type(p))
        }
        SyntaxKind::IDENT => {
            let user_type = parse_user_type(p);
            if p.at(SyntaxKind::L_PAREN) && looks_like_function_type(p) {
                // `IDENT (params) -> Ret`: a receiver with no `.` after it.
                let m = user_type.precede(p);
                p.missing_token_diagnostic(DiagnosticKind::KExpectedDotBeforeFunType);
                parse_function_type_signature(p);
                return Some(m.complete(p, SyntaxKind::KT_FUNCTION_TYPE));
            }
            Some(user_type)
        }
        _ => None,
    }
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
