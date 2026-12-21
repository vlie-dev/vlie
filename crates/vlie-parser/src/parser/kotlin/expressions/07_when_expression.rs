// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === When Expression ===

/// Parse a `when` expression with full entry/condition support.
pub(crate) fn parse_when_expr(p: &mut Parser) -> CompletedMarker {
    let m = p.start();
    p.bump();
    let mut has_body = false;

    // Optional subject: `(expr)` or `(val x = expr)` or `(@Ann val x: T = expr)`
    if p.at(SyntaxKind::L_PAREN) {
        let subj = p.start();
        p.with_disabled_newlines(|p| {
            p.bump(); // (

            // Optional annotations before val/expr.
            // PSI: WHEN_SUBJECT(MODIFIER_LIST(@Ann), val_or_expr)
            //   - For expression subject: MODIFIER_LIST is a direct child of WHEN_SUBJECT
            //     → emit KT_MODIFIER_LIST as sibling of the expression
            //   - For `val` subject: MODIFIER_LIST is inside PROPERTY
            //     → PROPERTY(MODIFIER_LIST(@Ann), val, ...) → KT_PROPERTY_DECL has KT_MODIFIER_LIST
            let has_annotations = p.at(SyntaxKind::AT);

            if p.at(SyntaxKind::AT) {
                // Peek ahead: if annotations are followed by `val`, embed them inside KT_PROPERTY_DECL
                // Scan past annotation tokens to find if `val` follows
                let next_after_ann = {
                    let mut off = 0;
                    loop {
                        if p.nth(off) == SyntaxKind::AT {
                            off += 1;
                            // Skip annotation name(s) and optional args
                            while p.nth(off) == SyntaxKind::IDENT
                                || p.nth(off) == SyntaxKind::DOT
                                || p.nth(off) == SyntaxKind::COLON
                            {
                                off += 1;
                            }
                            if p.nth(off) == SyntaxKind::L_PAREN {
                                // Skip balanced parens
                                let mut depth = 1;
                                off += 1;
                                while depth > 0 && p.nth(off) != SyntaxKind::EOF {
                                    if p.nth(off) == SyntaxKind::L_PAREN {
                                        depth += 1;
                                    } else if p.nth(off) == SyntaxKind::R_PAREN {
                                        depth -= 1;
                                    }
                                    off += 1;
                                }
                            }
                        } else {
                            break;
                        }
                    }
                    p.nth(off)
                };
                let _ = has_annotations; // only used for clarity above
                if next_after_ann == SyntaxKind::KT_VAL_KW {
                    // `@Ann val x = expr` — annotation goes inside KT_PROPERTY_DECL
                    let prop_m = p.start();
                    let mod_m = p.start();
                    while p.at(SyntaxKind::AT) {
                        crate::parser::kotlin::declarations::parse_annotation(p);
                    }
                    mod_m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
                    p.bump(); // val
                    parse_when_subject_variable(p);
                    prop_m.complete(p, SyntaxKind::KT_PROPERTY_DECL);
                } else {
                    // `@Ann expr()` — annotation as KT_MODIFIER_LIST sibling in WHEN_SUBJECT
                    let mod_m = p.start();
                    while p.at(SyntaxKind::AT) {
                        crate::parser::kotlin::declarations::parse_annotation(p);
                    }
                    mod_m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
                    parse_expr(p);
                }
            } else if p.at(SyntaxKind::KT_VAL_KW) || p.at(SyntaxKind::KT_VAR_KW) {
                // when with variable binding (no annotations): `val/var name = expr`
                let prop_m = p.start();
                p.bump(); // val or var
                parse_when_subject_variable(p);
                prop_m.complete(p, SyntaxKind::KT_PROPERTY_DECL);
            } else {
                parse_expr(p);
            }
            p.kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
        });
        subj.complete(p, SyntaxKind::KT_WHEN_SUBJECT);
    }

    // Body: `{ entries }` — reset newlines so when entries are delimited by newlines correctly
    // even when the when-expression is inside a `with_disabled_newlines` context (e.g. call args).
    if p.at(SyntaxKind::L_BRACE) {
        has_body = true;
    }

    if has_body {
        p.bump(); // {
        let saved_code = p.context_error_code;
        p.context_error_code = None;
        let mut entry_default_code = DiagnosticKind::KUnexpectedInWhenBody;
        p.with_newlines_reset(|p| {
            while !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
                let before = p.current_pos();
                parse_when_entry(p, &mut entry_default_code);
                // Optional semicolons between entries (PSI: sibling at WHEN_EXPR level)
                p.eat(SyntaxKind::SEMICOLON);
                // If no progress was made (invalid token), skip one token to prevent
                // infinite looping. K01045/K01046 was already emitted by kt_expect inside
                // parse_when_entry, so no additional diagnostic here.
                if p.current_pos() == before && !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
                    let em = p.start();
                    p.bump_any();
                    em.complete(p, SyntaxKind::ERROR);
                }
            }
        });
        p.context_error_code = saved_code;
        p.kt_expect_in(SyntaxKind::R_BRACE, DiagnosticKind::KExpectedRBrace);
    } else {
        p.error_diagnostic(DiagnosticKind::KUnexpectedInPrimaryExpression);
    }

    m.complete(p, SyntaxKind::KT_WHEN_EXPR)
}

/// Parse the variable part of a when subject after `val`.
/// Handles: `x = expr`, `x: T = expr`, `(x, y) = expr`, `T.x = expr`, `@Ann T.x: T2 = expr`
pub(crate) fn parse_when_subject_variable(p: &mut Parser) {
    // Optional annotations
    while p.at(SyntaxKind::AT) {
        crate::parser::kotlin::declarations::parse_annotation(p);
    }

    if p.at(SyntaxKind::L_PAREN) {
        // Destructuring: (x, y) = expr
        crate::parser::kotlin::statements::parse_destructuring_decl(p);
    } else {
        // Simple or receiver: name or T.name
        crate::parser::kotlin::declarations::parse_property_name_and_receiver(p);
    }

    // Optional type annotation
    if p.eat(SyntaxKind::COLON) {
        crate::parser::kotlin::types::parse_type(p);
    }

    // Delegate: `by expr` (soft keyword `by`) — wrap in KT_PROPERTY_DELEGATE to match PSI.
    if p.at(SyntaxKind::IDENT) && p.current_text() == "by" {
        crate::parser::kotlin::declarations::parse_property_delegate(p);
    } else if p.eat(SyntaxKind::EQ) {
        // Initializer
        parse_required_expr(p);
    }
}

/// Parse a single when entry: conditions + `->` + body.
/// `entry_default_code` starts as `KtUnexpectedInWhenBody` and is upgraded to
/// `KtUnexpectedInWhenEntry` after the first COMMA is consumed, so subsequent
/// missing-arrow errors use the right code.
fn parse_when_entry(p: &mut Parser, entry_default_code: &mut DiagnosticKind) {
    let m = p.start();

    if p.at(SyntaxKind::KT_ELSE_KW) {
        p.bump(); // else
        // Optional guard: `else if cond -> body` (Kotlin 2.1+, KEEP-371).
        parse_when_guard(p);
        p.kt_expect_in(SyntaxKind::ARROW, DiagnosticKind::KExpectedWhenArrow);
        parse_when_entry_body(p);
    } else {
        // Condition list
        parse_when_condition(p);
        while p.eat(SyntaxKind::COMMA) {
            // After a comma, any missing-arrow error is K01026 (unexpected in when entry).
            *entry_default_code = DiagnosticKind::KUnexpectedInWhenEntry;
            // Trailing comma before ->
            if p.at(SyntaxKind::ARROW) {
                break;
            }
            parse_when_condition(p);
        }
        // Optional guard: `is Type if cond -> ...` (Kotlin 2.1+, KEEP-371).
        parse_when_guard(p);
        if !p.eat(SyntaxKind::ARROW) {
            let diag = if p.context_error_code == Some(DiagnosticKind::KUnexpectedInWhenCondition) {
                DiagnosticKind::KUnexpectedInWhenCondition
            } else {
                *entry_default_code
            };
            p.error_diagnostic(diag);
        }
        parse_when_entry_body(p);
    }

    m.complete(p, SyntaxKind::KT_WHEN_ENTRY);
}

/// Parse an optional `when`-entry guard: `if <expr>` (Kotlin 2.1+, KEEP-371).
/// Wraps the `if` keyword and guard expression in a `KT_WHEN_GUARD` node so
/// version-gating (K27005,`vlie-parser/src/analysis/kotlin/version_gates.rs`)
/// can detect guard usage without ambiguity against an `if`-expression body.
/// No-op (no node emitted) when no `if` follows.
fn parse_when_guard(p: &mut Parser) {
    if !p.at(SyntaxKind::KT_IF_KW) {
        return;
    }
    let m = p.start();
    p.bump(); // if
    parse_expr(p); // guard condition
    m.complete(p, SyntaxKind::KT_WHEN_GUARD);
}

/// Parse a when condition: `is Type`, `!is Type`, `in expr`, `!in expr`, or plain `expr`.
pub(crate) fn parse_when_condition(p: &mut Parser) {
    let m = p.start();
    match p.current() {
        SyntaxKind::KT_IN_KW => {
            p.bump(); // in
            if parse_expr(p).is_none() {
                let em = p.start();
                p.error_diagnostic(DiagnosticKind::KUnexpectedInWhenCondition);
                em.complete(p, SyntaxKind::ERROR);
                p.context_error_code = Some(DiagnosticKind::KUnexpectedInWhenCondition);
            }
        }
        SyntaxKind::KT_IS_KW => {
            p.bump(); // is
            if types::parse_type(p).is_none() {
                let em = p.start();
                p.error_diagnostic(DiagnosticKind::KUnexpectedInWhenCondition);
                em.complete(p, SyntaxKind::ERROR);
                p.context_error_code = Some(DiagnosticKind::KUnexpectedInWhenCondition);
            }
        }
        SyntaxKind::BANG
            if p.nth(1) == SyntaxKind::KT_IN_KW || p.nth(1) == SyntaxKind::KT_IS_KW =>
        {
            p.bump(); // !
            if p.at(SyntaxKind::KT_IN_KW) {
                p.bump(); // in
                if parse_expr(p).is_none() {
                    let em = p.start();
                    p.error_diagnostic(DiagnosticKind::KUnexpectedInWhenCondition);
                    em.complete(p, SyntaxKind::ERROR);
                    p.context_error_code = Some(DiagnosticKind::KUnexpectedInWhenCondition);
                }
            } else {
                p.bump(); // is
                if types::parse_type(p).is_none() {
                    let em = p.start();
                    p.error_diagnostic(DiagnosticKind::KUnexpectedInWhenCondition);
                    em.complete(p, SyntaxKind::ERROR);
                    p.context_error_code = Some(DiagnosticKind::KUnexpectedInWhenCondition);
                }
            }
        }
        _ => {
            if parse_expr(p).is_none() {
                let em = p.start();
                p.error_diagnostic(DiagnosticKind::KUnexpectedInWhenCondition);
                em.complete(p, SyntaxKind::ERROR);
                p.context_error_code = Some(DiagnosticKind::KUnexpectedInWhenCondition);
            }
        }
    }
    m.complete(p, SyntaxKind::KT_WHEN_CONDITION);
}
