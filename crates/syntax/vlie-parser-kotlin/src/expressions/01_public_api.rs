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
    crate::driver::run_parse_expr(p)
}

/// Parse a Kotlin expression in a position where one is required (such as
/// after `=`, `by`, or an assignment operator).
///
/// When no expression starts at the current token, restores the caller's
/// `context_error_code`, emits
/// [`DiagnosticKind::KUnexpectedInExpression`](vlie_diagnostics::DiagnosticKind::KUnexpectedInExpression)
/// with expression-start hints, and completes an empty `SyntaxKind::ERROR`
/// node without consuming any delimiter or following declaration.
pub(crate) fn parse_required_expr(p: &mut Parser) -> Option<CompletedMarker> {
    crate::driver::run_parse_required_expr(p)
}
