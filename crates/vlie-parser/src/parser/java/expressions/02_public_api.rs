// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;

// === Public API ===

/// Parse the expression a position requires, reporting a missing one. A
/// position that may stay empty tests for the token that ends it first.
pub(crate) fn parse_expr(p: &mut Parser) {
    crate::parser::java::driver::run_operand(p, 0);
}

/// Parse a variable initializer after `=` in a field, local variable, `for`
/// header, or `try`-with-resources declarator.
pub(crate) fn parse_variable_initializer(p: &mut Parser) {
    crate::parser::java::driver::run_var_init(p);
}

/// Whether an infix or assignment operator that starts no expression stands
/// where one belongs, as in `= 5` or `>> x`.
pub(crate) fn at_stray_operator(p: &Parser) -> bool {
    (is_infix_op(p.current()) || is_assignment_op(p.current())) && !is_expr_start(p.current())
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

/// Parse an expression with minimum binding power.
pub(crate) fn expr_bp(p: &mut Parser, min_bp: u8) -> Option<CompletedMarker> {
    crate::parser::java::driver::run_expr_bp(p, min_bp)
}

/// Whether the `.` just read follows a name, `a` or `a.b.c`: the only
/// expression a `this` after it can be qualified by (JLS 15.8.4), and the only
/// one a `class` after it names the type of (JLS 15.8.2).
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

/// Whether the operand just read, `lhs`, may be called: a name, a member, or
/// the `this` or `super` of a constructor invocation, whose `this` takes no
/// qualifier (JLS 15.12, 8.8.7.1).
pub(crate) fn is_callee(p: &Parser, lhs: SyntaxKind) -> bool {
    match lhs {
        SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR | SyntaxKind::SUPER_EXPR => true,
        SyntaxKind::THIS_EXPR => p.nth_back(2) != SyntaxKind::DOT,
        _ => false,
    }
}

/// The kind of the node that holds the `super` just read: it is no value of
/// its own (JLS 15.11.2), so where nothing follows that it may stand before,
/// it is reported and an `ERROR`.
pub(crate) fn finish_super(p: &mut Parser) -> SyntaxKind {
    if matches!(
        p.current(),
        SyntaxKind::DOT | SyntaxKind::COLON_COLON | SyntaxKind::L_PAREN | SyntaxKind::EOF
    ) {
        return SyntaxKind::SUPER_EXPR;
    }
    p.missing_token_diagnostic(DiagnosticKind::JExpectedDot);
    SyntaxKind::ERROR
}

/// Binding power of the value of an annotation element: a conditional
/// expression, so an assignment is no part of it (JLS 9.7.1).
pub(crate) const ELEMENT_VALUE_BP: u8 = 3;

/// Parse the expression an annotation element requires.
pub(crate) fn parse_element_value(p: &mut Parser) {
    crate::parser::java::driver::run_operand(p, ELEMENT_VALUE_BP);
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
