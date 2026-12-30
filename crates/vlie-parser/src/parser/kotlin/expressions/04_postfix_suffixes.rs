// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;
use crate::parser::kotlin::lists::ListEnd;

/// The end of an index expression's arguments.
const INDEX_END: ListEnd = ListEnd {
    token: SyntaxKind::R_BRACKET,
    missing: DiagnosticKind::KExpectedRBracket,
};

// === Postfix Suffixes ===

/// Speculatively check if current position starts a receiver type in an anonymous function.
/// Returns true if there's a DOT at the top level followed by `(` or `IDENT`.
pub(crate) fn speculate_anon_fun_has_receiver(p: &mut Parser) -> bool {
    let cp = p.checkpoint();
    let mut depth = 0u32;
    loop {
        if p.at_end() {
            p.rollback(cp);
            return false;
        }
        match p.current() {
            SyntaxKind::DOT => {
                if depth == 0
                    && (p.nth(1) == SyntaxKind::L_PAREN
                        || p.nth(1) == SyntaxKind::IDENT
                        || p.nth(1) == SyntaxKind::LT)
                {
                    p.rollback(cp);
                    return true;
                }
                p.bump_any();
            }
            // SAFE_DOT (`?.`) at depth 0 means nullable receiver separator: `Any?.()`
            SyntaxKind::SAFE_DOT => {
                if depth == 0 && p.nth(1) == SyntaxKind::L_PAREN {
                    p.rollback(cp);
                    return true;
                }
                p.rollback(cp);
                return false;
            }
            SyntaxKind::LT => {
                depth += 1;
                p.bump_any();
            }
            SyntaxKind::GT => {
                if depth == 0 {
                    p.rollback(cp);
                    return false;
                }
                depth -= 1;
                p.bump_any();
            }
            SyntaxKind::IDENT | SyntaxKind::QUESTION | SyntaxKind::COMMA | SyntaxKind::STAR => {
                p.bump_any();
            }
            SyntaxKind::L_PAREN => {
                if depth == 0 {
                    p.rollback(cp);
                    return false;
                }
                p.bump_any();
            }
            _ => {
                p.rollback(cp);
                return false;
            }
        }
    }
}

/// Parse receiver type for anonymous function, stopping at the final DOT.
/// Consumes the type segments and the DOT separator.
pub(crate) fn parse_receiver_type_for_anon_fun(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KExpectedIdentifier);
    }
    // Use the user type parser but stop before the last segment
    // Strategy: parse simple_user_type segments separated by DOT,
    // stopping when DOT is followed by L_PAREN or IDENT not followed by DOT/LT
    let m = p.start();
    // First segment — wrap in KT_USER_TYPE for consistency with named extension functions
    let ut = p.start();
    // Type name segment references a type → KT_NAME_REF (matches parse_user_type).
    crate::parser::kotlin::declarations::kt_parse_name_ref(p);
    if p.at(SyntaxKind::LT) && types::try_parse_type_arguments(p) {
        types::parse_type_arg_list(p);
    }
    ut.complete(p, SyntaxKind::KT_USER_TYPE);
    // Nullable
    while p.at(SyntaxKind::QUESTION) {
        p.bump();
    }
    // Additional segments: only consume if the NEXT segment is also followed by DOT
    while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
        // Peek ahead: if after this next segment there's still a DOT, consume it
        let cp = p.checkpoint();
        p.bump_any(); // .
        p.bump_any(); // IDENT
        // Skip optional type args
        if p.at(SyntaxKind::LT) {
            let mut d = 1u32;
            p.bump_any();
            while d > 0 && !p.at_end() {
                match p.current() {
                    SyntaxKind::LT => d += 1,
                    SyntaxKind::GT => d -= 1,
                    _ => {}
                }
                p.bump_any();
            }
        }
        // Skip nullable
        while p.at(SyntaxKind::QUESTION) {
            p.bump_any();
        }
        if p.at(SyntaxKind::DOT)
            && (p.nth(1) == SyntaxKind::L_PAREN
                || p.nth(1) == SyntaxKind::IDENT
                || p.nth(1) == SyntaxKind::LT)
        {
            // There's another DOT — the segment we just consumed is part of receiver
            p.rollback(cp);
            p.bump(); // .
            crate::parser::kotlin::declarations::kt_parse_name_ref(p);
            if p.at(SyntaxKind::LT) && types::try_parse_type_arguments(p) {
                types::parse_type_arg_list(p);
            }
            while p.at(SyntaxKind::QUESTION) {
                p.bump();
            }
        } else {
            // This is the final segment (name or params) — rollback, we're done with receiver
            p.rollback(cp);
            break;
        }
    }
    m.complete(p, SyntaxKind::KT_RECEIVER_TYPE);
    // Consume the DOT or SAFE_DOT separator (SAFE_DOT = `?.` for nullable receivers)
    if !p.eat(SyntaxKind::DOT) {
        p.kt_expect(SyntaxKind::SAFE_DOT);
    }
    p.context_error_code = saved_ctx;
}

/// Parse postfix suffixes: `.`, `?.`, `::`, `()`, `[]`, trailing lambda, `++`, `--`, `!!`
pub(crate) fn parse_postfix_suffixes(p: &mut Parser, mut lhs: CompletedMarker) -> CompletedMarker {
    loop {
        if p.at_end() {
            break;
        }

        // Newline check for postfix suffixes
        if p.at_newline_boundary() {
            // Only DOT and SAFE_DOT continue across newlines
            match p.current() {
                SyntaxKind::DOT | SyntaxKind::SAFE_DOT => {}
                _ => break,
            }
        }

        match p.current() {
            // Navigation: .member or .(expr)
            SyntaxKind::DOT => {
                let m = lhs.precede(p);
                p.bump(); // .
                if p.at(SyntaxKind::IDENT) {
                    crate::parser::kotlin::declarations::kt_parse_name_ref(p);
                } else if p.current().is_keyword() {
                    // Keywords are valid as member names in Kotlin member access (e.g. System.in).
                    // The Kotlin grammar allows any keyword after a navigation operator.
                    let nm = p.start();
                    p.bump_remap(SyntaxKind::IDENT);
                    nm.complete(p, SyntaxKind::KT_NAME_REF);
                } else if p.at(SyntaxKind::L_BRACE) {
                    // `Int.{}` — lambda as the dot-member (PSI: DOT_QUALIFIED)
                    parse_lambda(p);
                } else if p.at(SyntaxKind::L_PAREN) || p.at(SyntaxKind::STRING_TEMPLATE_START) {
                    // Non-identifier RHS: parenthesized expr, string literal, etc.
                    parse_primary(p);
                } else {
                    p.missing_token_diagnostic(DiagnosticKind::KExpectedIdentAfterDot);
                }
                lhs = m.complete(p, SyntaxKind::KT_DOT_EXPR);
                // Type arguments after navigation: `foo.Bar<T>` or `foo.Bar<T>(args)`.
                //
                // The inner call holds KT_DOT_EXPR and its type arguments.
                // The outer call holds the inner call and any value arguments.
                // If a trailing lambda follows without value arguments, let
                // the L_BRACE handler build the outer call with the lambda.
                if p.at(SyntaxKind::LT) && types::try_parse_type_arguments(p) {
                    // Inner: binds the dot-expr with its type args
                    let m_inner = lhs.precede(p);
                    types::parse_type_arg_list(p);
                    lhs = m_inner.complete(p, SyntaxKind::KT_CALL_EXPR);
                    // Outer: only create here when value args present or no trailing lambda
                    let trailing_follows = !p.no_trailing_lambda
                        && !p.at_newline_boundary()
                        && (p.at(SyntaxKind::L_BRACE)
                            || (p.at(SyntaxKind::AT) && is_annotated_trailing_lambda(p)));
                    if p.at(SyntaxKind::L_PAREN) || !trailing_follows {
                        let m_outer = lhs.precede(p);
                        if p.at(SyntaxKind::L_PAREN) {
                            parse_value_arg_list(p);
                        }
                        lhs = m_outer.complete(p, SyntaxKind::KT_CALL_EXPR);
                    }
                }
            }
            // Safe navigation: ?.member
            SyntaxKind::SAFE_DOT => {
                let m = lhs.precede(p);
                p.bump(); // ?.
                if p.at(SyntaxKind::IDENT) {
                    crate::parser::kotlin::declarations::kt_parse_name_ref(p);
                } else if p.current().is_keyword() {
                    // Same as DOT: keywords valid as member names (e.g. nullable?.in).
                    let nm = p.start();
                    p.bump_remap(SyntaxKind::IDENT);
                    nm.complete(p, SyntaxKind::KT_NAME_REF);
                } else if p.at(SyntaxKind::L_PAREN) {
                    // `x?.(f)()` calls the function value `f` with receiver `x`.
                    parse_primary(p);
                } else {
                    p.missing_token_diagnostic(DiagnosticKind::KExpectedIdentAfterSafeDot);
                }
                lhs = m.complete(p, SyntaxKind::KT_SAFE_ACCESS_EXPR);
                // Same 2-level KT_CALL_EXPR structure as DOT for safe navigation with type args.
                // Only create outer when value args present or no trailing lambda follows.
                if p.at(SyntaxKind::LT) && types::try_parse_type_arguments(p) {
                    let m_inner = lhs.precede(p);
                    types::parse_type_arg_list(p);
                    lhs = m_inner.complete(p, SyntaxKind::KT_CALL_EXPR);
                    let trailing_follows = !p.no_trailing_lambda
                        && !p.at_newline_boundary()
                        && (p.at(SyntaxKind::L_BRACE)
                            || (p.at(SyntaxKind::AT) && is_annotated_trailing_lambda(p)));
                    if p.at(SyntaxKind::L_PAREN) || !trailing_follows {
                        let m_outer = lhs.precede(p);
                        if p.at(SyntaxKind::L_PAREN) {
                            parse_value_arg_list(p);
                        }
                        lhs = m_outer.complete(p, SyntaxKind::KT_CALL_EXPR);
                    }
                }
            }
            // Callable reference suffix: Type::member or Type?::member
            SyntaxKind::COLON_COLON => {
                let m = lhs.precede(p);
                p.bump(); // ::
                if p.at(SyntaxKind::IDENT) {
                    crate::parser::kotlin::declarations::kt_parse_name_ref(p);
                } else if p.at(SyntaxKind::KT_CLASS_KW) {
                    p.bump(); // ::class
                } else {
                    p.error_diagnostic(DiagnosticKind::KUnexpectedAfterCallableRef);
                }
                lhs = m.complete(p, SyntaxKind::KT_CALLABLE_REF);
            }
            // Nullable before callable reference: X?::member or X??::member
            SyntaxKind::QUESTION => {
                // Check if there's a COLON_COLON after the question mark(s)
                let mut lookahead = 1;
                while p.nth(lookahead) == SyntaxKind::QUESTION {
                    lookahead += 1;
                }
                if p.nth(lookahead) == SyntaxKind::COLON_COLON {
                    // Consume all `?` then let loop continue to handle ::
                    let m = lhs.precede(p);
                    while p.at(SyntaxKind::QUESTION) {
                        p.bump();
                    }
                    // Now at COLON_COLON
                    p.bump(); // ::
                    if p.at(SyntaxKind::IDENT) {
                        p.bump();
                    } else if p.at(SyntaxKind::KT_CLASS_KW) {
                        p.bump(); // ::class
                    } else {
                        p.error_diagnostic(DiagnosticKind::KUnexpectedAfterCallableRef);
                    }
                    lhs = m.complete(p, SyntaxKind::KT_CALLABLE_REF);
                } else {
                    break;
                }
            }
            // Call: foo(args)
            SyntaxKind::L_PAREN => {
                let m = lhs.precede(p);
                parse_value_arg_list(p);
                lhs = m.complete(p, SyntaxKind::KT_CALL_EXPR);
                // Trailing lambda(s) after call — allowed even across a newline.
                // Kotlin grammar: callSuffix includes optional annotated/labeled lambdas with no
                // newline restriction, so `foo(args)\n{}` and `foo(args)\nlabel@ {}` are both
                // parsed as trailing lambda call suffixes.
                // Multiple same-line plain lambdas (`foo() {} {}`) must all be flat siblings
                // inside ONE outer KT_CALL_EXPR, matching PSI's KT_CALL_EXPR(inner, λ1, λ2, ...).
                if !p.no_trailing_lambda
                    && (p.at(SyntaxKind::L_BRACE)
                        || is_trailing_labeled_lambda_start(p)
                        || (p.at(SyntaxKind::AT) && is_annotated_trailing_lambda(p)))
                {
                    let m2 = lhs.precede(p);
                    if p.at(SyntaxKind::AT) {
                        parse_annotated_trailing_lambda(p);
                    } else if is_trailing_labeled_lambda_start(p) {
                        parse_trailing_labeled_lambda(p);
                    } else {
                        parse_lambda(p);
                    }
                    while p.at(SyntaxKind::L_BRACE)
                        && !p.at_newline_boundary()
                        && !p.no_trailing_lambda
                    {
                        parse_lambda(p);
                    }
                    lhs = m2.complete(p, SyntaxKind::KT_CALL_EXPR);
                }
            }
            // Index: foo[i]
            SyntaxKind::L_BRACKET => {
                let m = lhs.precede(p);
                let saved_ctx = p.context_error_code;
                p.with_disabled_newlines(|p| {
                    p.bump(); // [
                    if p.context_error_code.is_none() {
                        p.context_error_code = Some(DiagnosticKind::KUnexpectedInIndexArguments);
                    }
                    let mut faulty = false;
                    if p.at(SyntaxKind::R_BRACKET) {
                        // arr[] — completely empty subscript; insert a localized ERROR so HIR
                        // maps the missing first index to @Some(ERROR) rather than @None.
                        let em = p.start();
                        p.error_context_diagnostic(DiagnosticKind::KUnexpectedInIndexArguments);
                        em.complete(p, SyntaxKind::ERROR);
                    } else {
                        if parse_enclosed_expr(p).is_none() {
                            p.error_context_diagnostic(DiagnosticKind::KUnexpectedInIndexArguments);
                            let em = p.start();
                            em.complete(p, SyntaxKind::ERROR);
                        }
                        faulty |= INDEX_END.recover(p, skip_to_index_recovery);
                        while p.eat(SyntaxKind::COMMA) {
                            // A comma may follow the last index.
                            if p.at(SyntaxKind::R_BRACKET) {
                                break;
                            }
                            if parse_enclosed_expr(p).is_none() {
                                p.error_context_diagnostic(
                                    DiagnosticKind::KUnexpectedInIndexArguments,
                                );
                                let em = p.start();
                                em.complete(p, SyntaxKind::ERROR);
                            }
                            faulty |= INDEX_END.recover(p, skip_to_index_recovery);
                        }
                    }
                    INDEX_END.close(p, faulty);
                });
                p.context_error_code = saved_ctx;
                lhs = m.complete(p, SyntaxKind::KT_INDEX_EXPR);
            }
            // Trailing lambda (without preceding call parens): foo { } or foo { } { }
            // Multiple consecutive lambdas all belong to the same KT_CALL_EXPR.
            SyntaxKind::L_BRACE if !p.no_trailing_lambda => {
                let m = lhs.precede(p);
                parse_lambda(p);
                // Consume any additional consecutive trailing lambdas on the same call.
                while p.at(SyntaxKind::L_BRACE) && !p.at_newline_boundary() && !p.no_trailing_lambda
                {
                    parse_lambda(p);
                }
                lhs = m.complete(p, SyntaxKind::KT_CALL_EXPR);
            }
            // Trailing labeled lambda: foo label@{ }
            SyntaxKind::IDENT
                if is_trailing_labeled_lambda_start(p) && !p.at_newline_boundary() =>
            {
                let m = lhs.precede(p);
                parse_trailing_labeled_lambda(p);
                lhs = m.complete(p, SyntaxKind::KT_CALL_EXPR);
            }
            // Postfix ++ --
            SyntaxKind::PLUS_PLUS | SyntaxKind::MINUS_MINUS => {
                let m = lhs.precede(p);
                p.bump();
                lhs = m.complete(p, SyntaxKind::KT_POSTFIX_EXPR);
            }
            // Trailing annotated lambda: foo @Ann { } or foo @Ann(args) { }
            // PSI: CALL_EXPRESSION(lhs, LAMBDA_ARGUMENT(ANNOTATED_EXPRESSION(@Ann, LAMBDA)))
            SyntaxKind::AT
                if !p.no_trailing_lambda
                    && !p.at_newline_boundary()
                    && is_annotated_trailing_lambda(p) =>
            {
                let m = lhs.precede(p);
                parse_annotated_trailing_lambda(p);
                lhs = m.complete(p, SyntaxKind::KT_CALL_EXPR);
            }
            // Type arguments: foo<Int>(args) or foo<Int> { } or foo<Int>
            // We do NOT consume value args here — the L_PAREN handler in the next iteration
            // will wrap the resulting KT_CALL_EXPR(name+type_args) with the value args,
            // producing the double-nested KT_CALL_EXPR(inner, value_args) that matches PSI.
            SyntaxKind::LT => {
                if types::try_parse_type_arguments(p) {
                    let m = lhs.precede(p);
                    types::parse_type_arg_list(p);
                    lhs = m.complete(p, SyntaxKind::KT_CALL_EXPR);
                } else {
                    break;
                }
            }
            // Non-null assertion: !!
            SyntaxKind::BANG_BANG => {
                let m = lhs.precede(p);
                p.bump();
                lhs = m.complete(p, SyntaxKind::KT_POSTFIX_EXPR);
            }
            _ => break,
        }
    }
    lhs
}

/// Skip stuck tokens in an index expression up to `]` or `,`, or to where an
/// expression with no `]` ends: a brace, a `;` or a declaration on a line of
/// its own.
fn skip_to_index_recovery(p: &mut Parser) {
    p.skip_to_recovery_point(|p| {
        matches!(
            p.current(),
            SyntaxKind::R_BRACKET
                | SyntaxKind::COMMA
                | SyntaxKind::L_BRACE
                | SyntaxKind::R_BRACE
                | SyntaxKind::SEMICOLON
        ) || crate::parser::kotlin::statements::declaration_on_new_line(p).is_some()
    });
}
