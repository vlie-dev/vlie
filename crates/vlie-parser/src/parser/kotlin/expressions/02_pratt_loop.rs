// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Pratt Loop ===

/// Pratt expression parser with minimum binding power.
pub(crate) fn expr_bp(p: &mut Parser, min_bp: u8) -> Option<CompletedMarker> {
    // One level of the thread's recursion budget per nested expression
    // (REQ-9889); Kotlin blocks, lambdas and `when` are expressions, so this
    // bounds statement nesting too.
    let Some(_depth) = vlie_common::depth::enter() else {
        p.depth_exceeded(DiagnosticKind::KInternalLimit);
        return None;
    };
    let Some(mut lhs) = parse_prefix(p) else {
        // Primary expression failed — set context code for source-file-level recovery.
        if p.context_error_code.is_none() {
            p.context_error_code = Some(DiagnosticKind::KUnexpectedInPrimaryExpression);
        }
        return None;
    };

    // Postfix suffixes: navigation, call, index, trailing lambda, ++, --, !!
    lhs = parse_postfix_suffixes(p, lhs);

    loop {
        if p.at_end() {
            break;
        }

        // Check newline boundary BEFORE operator — the core Kotlin rule
        if p.at_newline_boundary() {
            // Only continue if next token is in ALLOW_NEWLINE_OPS
            if !is_allow_newline_op(p.current()) {
                break;
            }
        }

        // Try infix operator
        if let Some((left_bp, right_bp, kind)) = infix_binding_power(p) {
            if left_bp < min_bp {
                break;
            }

            let m = lhs.precede(p);

            match kind {
                InfixKind::TypeOp => {
                    // `as`, `as?`, `is`, `!is` — right operand is type
                    let is_as = p.at(SyntaxKind::KT_AS_KW) || p.at(SyntaxKind::KT_AS_SAFE_KW);
                    let type_error_code = if is_as {
                        DiagnosticKind::KUnexpectedInAsExpression
                    } else {
                        DiagnosticKind::KUnexpectedInCheckExpression
                    };
                    if p.at(SyntaxKind::BANG) {
                        p.bump(); // !
                        p.bump(); // is
                    } else {
                        p.bump(); // as / as? / is
                    }
                    if types::parse_type(p).is_none() {
                        let em = p.start();
                        p.error_diagnostic(type_error_code);
                        em.complete(p, SyntaxKind::ERROR);
                        p.context_error_code = Some(type_error_code);
                    }
                    let node_kind = if is_as {
                        SyntaxKind::KT_AS_EXPR
                    } else {
                        SyntaxKind::KT_IS_EXPR
                    };
                    lhs = m.complete(p, node_kind);
                }
                InfixKind::InCheck => {
                    // `in`, `!in` — right operand is expression
                    if p.at(SyntaxKind::BANG) {
                        p.bump(); // !
                        p.bump(); // in
                    } else {
                        p.bump(); // in
                    }
                    if expr_bp(p, right_bp).is_none() {
                        let em = p.start();
                        p.error_diagnostic(DiagnosticKind::KUnexpectedInCheckExpression);
                        em.complete(p, SyntaxKind::ERROR);
                        p.context_error_code = Some(DiagnosticKind::KUnexpectedInCheckExpression);
                    }
                    lhs = m.complete(p, SyntaxKind::KT_IN_EXPR);
                }
                InfixKind::Elvis => {
                    p.bump(); // ?:
                    if expr_bp(p, right_bp).is_none() {
                        let em = p.start();
                        p.error_diagnostic(DiagnosticKind::KUnexpectedInElvisExpression);
                        em.complete(p, SyntaxKind::ERROR);
                        p.context_error_code = Some(DiagnosticKind::KUnexpectedInElvisExpression);
                    }
                    lhs = m.complete(p, SyntaxKind::KT_ELVIS_EXPR);
                }
                InfixKind::InfixCall => {
                    p.bump(); // identifier (infix function name)
                    if expr_bp(p, right_bp).is_none() {
                        let em = p.start();
                        p.error_diagnostic(DiagnosticKind::KUnexpectedInExpression);
                        em.complete(p, SyntaxKind::ERROR);
                        p.context_error_code = Some(DiagnosticKind::KUnexpectedInExpression);
                    }
                    lhs = m.complete(p, SyntaxKind::KT_INFIX_EXPR);
                }
                InfixKind::Range => {
                    p.bump(); // .. or ..<
                    if expr_bp(p, right_bp).is_none() {
                        let em = p.start();
                        p.error_diagnostic(DiagnosticKind::KUnexpectedInRangeExpression);
                        em.complete(p, SyntaxKind::ERROR);
                        p.context_error_code = Some(DiagnosticKind::KUnexpectedInRangeExpression);
                    }
                    lhs = m.complete(p, SyntaxKind::KT_RANGE_EXPR);
                }
                InfixKind::Regular => {
                    p.bump(); // operator token
                    if expr_bp(p, right_bp).is_none() {
                        // Missing right-hand side (e.g. `x +` at end of expression).
                        // Emit a diagnostic and produce an empty ERROR node so that
                        // the HIR lowerer's Expr::Missing is recognized as error recovery.
                        let em = p.start();
                        p.error_diagnostic(DiagnosticKind::KUnexpectedInExpression);
                        em.complete(p, SyntaxKind::ERROR);
                    }
                    lhs = m.complete(p, SyntaxKind::KT_BINARY_EXPR);
                }
            }

            // After infix, re-parse postfix suffixes
            lhs = parse_postfix_suffixes(p, lhs);
        } else {
            break;
        }
    }

    Some(lhs)
}
