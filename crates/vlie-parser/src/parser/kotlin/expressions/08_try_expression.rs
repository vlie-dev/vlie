// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Try Expression ===

/// Parse a `try` expression: `try { } catch (e: Exception) { } finally { }`
pub(crate) fn parse_try_expr(p: &mut Parser) -> CompletedMarker {
    let m = p.start();
    p.bump();
    let mut has_clause = false;

    // Try body is required by Kotlin grammar.
    if p.at(SyntaxKind::L_BRACE) {
        let saved_try = p.context_error_code;
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInTryBlock);
        crate::parser::kotlin::statements::parse_block(p);
        p.context_error_code = saved_try;
    } else {
        p.missing_token_diagnostic(DiagnosticKind::KExpectedLBrace);
    }

    // Catch clauses (soft keyword)
    while p.at(SyntaxKind::IDENT) && p.current_text() == "catch" {
        has_clause = true;
        parse_catch_clause(p);
    }

    // Optional finally (soft keyword)
    if p.at(SyntaxKind::IDENT) && p.current_text() == "finally" {
        has_clause = true;
        parse_finally_clause(p);
    }

    if !has_clause {
        p.missing_token_diagnostic(DiagnosticKind::KExpectedCatchOrFinally);
    }

    m.complete(p, SyntaxKind::KT_TRY_EXPR)
}

/// Parse a catch clause: `catch (e: Exception) { }`
/// Also handles: `catch (val e: T)`, `catch (@Ann e: T)`, `catch (e: T = default)`.
pub(crate) fn parse_catch_clause(p: &mut Parser) {
    let m = p.start();
    let saved = p.context_error_code;
    p.context_error_code = Some(DiagnosticKind::KUnexpectedInCatchClause);
    p.bump(); // catch (IDENT)
    // Parameter: ( [annotations] name : Type )
    if p.at(SyntaxKind::L_PAREN) {
        parse_catch_param_list(p);
    } else {
        p.missing_token_diagnostic(DiagnosticKind::KExpectedLParen);
        // Unless the clause ends here, its parameter does follow, so the
        // tokens after a misplaced one are the parameter's, not statements.
        if !at_catch_header_end(p) {
            skip_in_catch_header(p, &[]);
            parse_catch_param_list(p);
        }
    }
    // Body
    if p.at(SyntaxKind::L_BRACE) {
        crate::parser::kotlin::statements::parse_block(p);
    } else {
        p.missing_token_diagnostic(DiagnosticKind::KExpectedLBrace);
    }
    p.context_error_code = saved;
    m.complete(p, SyntaxKind::KT_CATCH_CLAUSE);
}

/// Parse the parameter of a catch clause with its parentheses. As in kotlinc,
/// a token found in the place of a missing one is skipped with it, unless the
/// clause can go on from that token.
fn parse_catch_param_list(p: &mut Parser) {
    let pl = p.start();
    p.with_disabled_newlines(|p| {
        p.eat(SyntaxKind::L_PAREN);
        let param = p.start();
        let before = p.current_pos();
        // Annotations on the catch parameter (before name) — wrap in KT_MODIFIER_LIST.
        // PSI: VALUE_PARAMETER(MODIFIER_LIST(@Ann…), IDENTIFIER, COLON, TYPE_REFERENCE).
        let ann_m = p.start();
        let mut has_annotations = false;
        while p.at(SyntaxKind::AT) {
            has_annotations = true;
            crate::parser::kotlin::declarations::parse_annotation(p);
        }
        if has_annotations {
            ann_m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
        } else {
            ann_m.abandon(p);
        }
        // val/var are not valid in catch parameters.
        if p.at(SyntaxKind::KT_VAL_KW) || p.at(SyntaxKind::KT_VAR_KW) {
            p.error_and_bump_diagnostic(DiagnosticKind::KValVarNotAllowedInCatchParam);
        }
        // Parameter name
        if p.at(SyntaxKind::IDENT) {
            crate::parser::kotlin::declarations::kt_parse_name(p);
        } else {
            p.error_diagnostic(DiagnosticKind::KUnexpectedInCatchClause);
            // Sync: eat bad tokens until we can find ':' or ')'
            let start = p.current_pos();
            while !p.at(SyntaxKind::COLON)
                && !p.at(SyntaxKind::R_PAREN)
                && !at_catch_header_end(p)
                && (p.current_pos() == start || !p.has_newline_before_nth(0))
            {
                p.bump();
            }
        }
        if p.eat(SyntaxKind::COLON) {
            types::expect_declared_type(p);
        } else {
            p.missing_token_diagnostic(DiagnosticKind::KUnexpectedInCatchClause);
            skip_in_catch_header(p, &[SyntaxKind::EQ, SyntaxKind::COMMA, SyntaxKind::R_PAREN]);
        }
        // Default values are not valid in catch parameters.
        if p.at(SyntaxKind::EQ) {
            let err = p.start();
            p.error_diagnostic(DiagnosticKind::KCatchParamNoDefault);
            p.bump(); // =
            parse_expr(p);
            err.complete(p, SyntaxKind::ERROR);
        }
        param.complete_unless_empty(p, before, SyntaxKind::KT_PARAM);
        // Allow trailing comma
        p.eat(SyntaxKind::COMMA);
        if !p.kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen) {
            skip_in_catch_header(p, &[]);
        }
    });
    pl.complete(p, SyntaxKind::KT_PARAM_LIST);
}

/// Whether a catch clause's header can't go on at the current token: a brace,
/// the next clause, a declaration on a line of its own or the end of the file.
fn at_catch_header_end(p: &Parser) -> bool {
    p.at_end()
        || crate::parser::kotlin::statements::declaration_on_new_line(p).is_some()
        || matches!(p.current(), SyntaxKind::L_BRACE | SyntaxKind::R_BRACE)
        || p.at_ident("catch")
        || p.at_ident("finally")
}

/// Skip the token found where the header of a catch clause misses one,
/// unless the header ends or goes on there.
fn skip_in_catch_header(p: &mut Parser, goes_on_at: &[SyntaxKind]) {
    if at_catch_header_end(p) || goes_on_at.contains(&p.current()) {
        return;
    }
    let skipped = p.start();
    p.bump_any();
    skipped.complete(p, SyntaxKind::ERROR);
}

/// Parse a finally clause: `finally { }`
pub(crate) fn parse_finally_clause(p: &mut Parser) {
    let m = p.start();
    p.bump(); // finally (IDENT)
    if p.at(SyntaxKind::L_BRACE) {
        crate::parser::kotlin::statements::parse_block(p);
    } else {
        p.missing_token_diagnostic(DiagnosticKind::KExpectedLBrace);
    }
    m.complete(p, SyntaxKind::KT_FINALLY_CLAUSE);
}
