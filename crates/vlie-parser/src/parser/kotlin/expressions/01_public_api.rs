// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Public API ===

/// Parse a Kotlin expression (top-level entry), or an assignment.
///
/// An assignment is a statement, but kotlinc's parser accepts one wherever an
/// expression may stand and rejects it later, so it gets one node,
/// `KT_ASSIGNMENT_STMT`, in every position. It binds loosest and associates to
/// the right, and a line break before the operator ends the target.
pub(crate) fn parse_expr(p: &mut Parser) -> Option<CompletedMarker> {
    let target = expr_bp(p, 0)?;
    if !is_assignment_op(p.current()) || p.interrupted_with_newline() {
        return Some(target);
    }
    let m = target.precede(p);
    p.bump(); // assignment operator
    parse_required_expr(p);
    Some(m.complete(p, SyntaxKind::KT_ASSIGNMENT_STMT))
}

/// Check if token is an assignment operator.
fn is_assignment_op(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::EQ
            | SyntaxKind::PLUS_EQ
            | SyntaxKind::MINUS_EQ
            | SyntaxKind::STAR_EQ
            | SyntaxKind::SLASH_EQ
            | SyntaxKind::PERCENT_EQ
    )
}

/// Parse a Kotlin expression in a position where one is required (such as
/// after `=`, `by`, or an assignment operator).
///
/// When no expression starts at the current token, restores the caller's
/// `context_error_code`, emits [`DiagnosticKind::KUnexpectedInExpression`]
/// with expression-start hints, and completes an empty `SyntaxKind::ERROR`
/// node without consuming any delimiter or following declaration.
pub(crate) fn parse_required_expr(p: &mut Parser) -> Option<CompletedMarker> {
    let saved_ctx = p.context_error_code;
    if let Some(cm) = parse_expr(p) {
        return Some(cm);
    }
    p.context_error_code = saved_ctx;
    let em = p.start();
    p.error_diagnostic_expecting(DiagnosticKind::KUnexpectedInExpression, EXPR_START_TOKENS);
    em.complete(p, SyntaxKind::ERROR);
    None
}
