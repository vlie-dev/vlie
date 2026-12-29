// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;

// === Public API ===

/// Parse the expression a position requires, reporting a missing one. A
/// position that may stay empty tests for the token that ends it first.
pub(crate) fn parse_expr(p: &mut Parser) {
    if expr_bp(p, 0).is_none() && !p.at_end() {
        missing_expr(p, DiagnosticKind::JUnexpectedInExpression);
    }
}

/// Report a required expression that the current token doesn't start, as
/// javac's `term3` does, and leave an empty `ERROR` node in its place: J01008
/// at a token that ends an expression, `unexpected` at any other.
pub(crate) fn missing_expr(p: &mut Parser, unexpected: DiagnosticKind) {
    let em = p.start();
    p.error_diagnostic(if ends_expr(p.current()) || p.at_end() {
        DiagnosticKind::JExpectedExpr
    } else {
        unexpected
    });
    em.complete(p, SyntaxKind::ERROR);
}

/// Whether `kind` closes or separates the construct around an expression.
pub(crate) fn ends_expr(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::SEMICOLON
            | SyntaxKind::COMMA
            | SyntaxKind::R_PAREN
            | SyntaxKind::R_BRACE
            | SyntaxKind::R_BRACKET
            | SyntaxKind::COLON
            | SyntaxKind::ARROW
    )
}

/// At an infix or assignment operator where an expression should start, as
/// `>> 5` or `= 5`, report `kind` at the operator and read the operator with
/// its right operand as one erroneous expression, the way javac's parser
/// reads it. A missing operand is a second fault, at its own token. Returns
/// `false`, consuming nothing, at any other token.
pub(crate) fn parse_operand_of_stray_operator(p: &mut Parser, kind: DiagnosticKind) -> bool {
    if !(is_infix_op(p.current()) || is_assignment_op(p.current())) || is_expr_start(p.current()) {
        return false;
    }
    let m = p.start();
    p.error_diagnostic(kind);
    p.bump();
    parse_expr(p);
    m.complete(p, SyntaxKind::ERROR);
    true
}

/// Return whether the current token starts `@A Type::method`.
pub(crate) fn starts_annotated_method_ref(p: &mut Parser) -> bool {
    if !p.at(SyntaxKind::AT) {
        return false;
    }
    p.peek_annotated_method_ref(|p| types::parse_type(p).is_some() && p.at(SyntaxKind::COLON_COLON))
}

/// Parse an expression with minimum binding power.
pub(crate) fn expr_bp(p: &mut Parser, min_bp: u8) -> Option<CompletedMarker> {
    crate::parser::java::driver::run_expr_bp(p, min_bp)
}

/// Whether the `.` just read follows a name, `a` or `a.b.c`: the only
/// expression a `this` after it can be qualified by (JLS 15.8.4).
pub(crate) fn after_name(p: &Parser) -> bool {
    let mut back = 2;
    while p.nth_back(back) == SyntaxKind::IDENT {
        if p.nth_back(back + 1) != SyntaxKind::DOT {
            return true;
        }
        back += 2;
    }
    false
}

pub(crate) fn is_assignment_op(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::EQ
            | SyntaxKind::PLUS_EQ
            | SyntaxKind::MINUS_EQ
            | SyntaxKind::STAR_EQ
            | SyntaxKind::SLASH_EQ
            | SyntaxKind::PERCENT_EQ
            | SyntaxKind::AMP_EQ
            | SyntaxKind::PIPE_EQ
            | SyntaxKind::CARET_EQ
            | SyntaxKind::LT_LT_EQ
            | SyntaxKind::GT_GT_EQ
            | SyntaxKind::GT_GT_GT_EQ
    )
}

pub(crate) fn is_infix_op(kind: SyntaxKind) -> bool {
    infix_binding_power(kind).is_some()
}
