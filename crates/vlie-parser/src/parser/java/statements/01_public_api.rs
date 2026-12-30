// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Public API ===

/// Parse or stub the Java method, constructor, or initializer body at `{`.
pub(crate) fn parse_body(p: &mut Parser) {
    crate::parser::java::driver::run_member_body(p);
}

/// Whether the current token starts a stray-operator statement (`= expr;` or `>> x;`).
pub(crate) fn is_stray_operator_statement(p: &Parser) -> bool {
    (expressions::is_infix_op(p.current()) || expressions::is_assignment_op(p.current()))
        && !expressions::is_expr_start(p.current())
}
