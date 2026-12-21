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
        p.error_diagnostic(DiagnosticKind::KExpectedLBrace);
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
        p.error_diagnostic(DiagnosticKind::KExpectedCatchOrFinally);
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
        let pl = p.start();
        p.with_disabled_newlines(|p| {
            p.bump(); // (
            let param = p.start();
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
                while !p.at(SyntaxKind::COLON)
                    && !p.at(SyntaxKind::R_PAREN)
                    && !p.at(SyntaxKind::L_BRACE)
                    && !p.at_end()
                {
                    p.bump();
                }
            }
            if p.eat(SyntaxKind::COLON) {
                types::parse_type(p);
            } else {
                p.error_diagnostic(DiagnosticKind::KUnexpectedInCatchClause);
            }
            // Default values are not valid in catch parameters.
            if p.at(SyntaxKind::EQ) {
                let err = p.start();
                p.error_diagnostic(DiagnosticKind::KCatchParamNoDefault);
                p.bump(); // =
                parse_expr(p);
                err.complete(p, SyntaxKind::ERROR);
            }
            param.complete(p, SyntaxKind::KT_PARAM);
            // Allow trailing comma
            p.eat(SyntaxKind::COMMA);
            if !p.eat(SyntaxKind::R_PAREN) {
                p.error_diagnostic(DiagnosticKind::KUnexpectedInCatchClause);
            }
        });
        pl.complete(p, SyntaxKind::KT_PARAM_LIST);
    } else {
        p.error_diagnostic(DiagnosticKind::KExpectedLParen);
    }
    // Body
    if p.at(SyntaxKind::L_BRACE) {
        crate::parser::kotlin::statements::parse_block(p);
    } else {
        p.error_diagnostic(DiagnosticKind::KUnexpectedInCatchClause);
    }
    p.context_error_code = saved;
    m.complete(p, SyntaxKind::KT_CATCH_CLAUSE);
}

/// Parse a finally clause: `finally { }`
pub(crate) fn parse_finally_clause(p: &mut Parser) {
    let m = p.start();
    p.bump(); // finally (IDENT)
    if p.at(SyntaxKind::L_BRACE) {
        crate::parser::kotlin::statements::parse_block(p);
    } else {
        p.error_diagnostic(DiagnosticKind::KExpectedLBrace);
    }
    m.complete(p, SyntaxKind::KT_FINALLY_CLAUSE);
}
