// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;

// === Public API ===

/// Parse an expression (top-level entry point).
pub(crate) fn parse_expr(p: &mut Parser) {
    expr_bp(p, 0);
}

/// Parse a variable initializer after `=` in a field, local variable, `for`
/// header, or `try`-with-resources declarator.
pub(crate) fn parse_variable_initializer(p: &mut Parser) {
    crate::parser::java::driver::run_var_init(p);
}

/// At an infix or assignment operator where an expression should start, as
/// `>> 5` or `= 5`, report `kind` at the operator and read the operator with
/// its right operand as one erroneous expression, the way javac's parser
/// reads it: one fault, and the operand no fault of its own. Returns `false`,
/// consuming nothing, at any other token.
pub(crate) fn parse_operand_of_stray_operator(p: &mut Parser, kind: DiagnosticKind) -> bool {
    if !(is_infix_op(p.current()) || is_assignment_op(p.current())) || is_expr_start(p.current()) {
        return false;
    }
    let m = p.start();
    p.error_diagnostic(kind);
    p.bump();
    expr_bp(p, 0);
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
