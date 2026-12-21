// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Public API ===

/// Parse a Kotlin expression (top-level entry).
pub(crate) fn parse_expr(p: &mut Parser) -> Option<CompletedMarker> {
    expr_bp(p, 0)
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
    if let Some(cm) = expr_bp(p, 0) {
        return Some(cm);
    }
    p.context_error_code = saved_ctx;
    let em = p.start();
    p.error_diagnostic_expecting(DiagnosticKind::KUnexpectedInExpression, EXPR_START_TOKENS);
    em.complete(p, SyntaxKind::ERROR);
    None
}
