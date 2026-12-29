// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;

// === Public API ===

/// Parse a block: `{ stmt* }`.
pub(crate) fn parse_block(p: &mut Parser) -> CompletedMarker {
    crate::parser::java::driver::run_block(p, false)
}

/// Parse or stub a Java method, constructor, or initializer body.
pub(crate) fn parse_body(p: &mut Parser) -> CompletedMarker {
    if !p.at(SyntaxKind::L_BRACE) {
        return parse_block(p);
    }
    let end = recovery::member_body_end(p);
    let body = if p.is_diet() {
        let marker = p.start();
        while p.current_pos() < end.position {
            p.bump();
        }
        marker.complete(p, SyntaxKind::BLOCK_STUB)
    } else if end.access_modifier.is_some() {
        p.with_token_limit(end.position, |p| {
            crate::parser::java::driver::run_block(p, true)
        })
    } else {
        parse_block(p)
    };
    if let Some((start, end)) = end.access_modifier {
        p.error_over(DiagnosticKind::JExpectedRBrace, start, end);
    }
    body
}

/// Whether the current token starts a stray-operator statement (`= expr;` or `>> x;`).
pub(crate) fn is_stray_operator_statement(p: &Parser) -> bool {
    (expressions::is_infix_op(p.current()) || expressions::is_assignment_op(p.current()))
        && !expressions::is_expr_start(p.current())
}
