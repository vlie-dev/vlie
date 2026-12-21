// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

/// Parse control body: either a block `{ ... }` or a single statement.
pub(crate) fn parse_control_body(p: &mut Parser) {
    if p.at(SyntaxKind::L_BRACE) {
        if brace_control_body_is_lambda(p) {
            crate::parser::kotlin::expressions::parse_lambda(p);
        } else {
            parse_block(p);
        }
    } else if p.at(SyntaxKind::IDENT)
        && p.nth(1) == SyntaxKind::AT
        && p.nth(2) == SyntaxKind::L_BRACE
    {
        // `label@ { ... }` as control structure body: PSI wraps BLOCK directly.
        // Standalone `label@ { ... }` at statement level goes through parse_expr → parse_lambda → KT_LAMBDA_EXPR.
        let m = p.start();
        crate::parser::kotlin::declarations::kt_parse_name(p); // label name
        p.bump(); // @
        parse_block(p);
        m.complete(p, SyntaxKind::KT_LABELED_EXPR);
    } else if p.at(SyntaxKind::AT)
        && crate::parser::kotlin::expressions::annotated_brace_is_block(p)
    {
        // `@Ann { ... }` as control structure body: PSI has ANNOTATED_EXPRESSION(ANNOTATION, BLOCK).
        // Without this check, `parse_statement` → AT handler treats `{ }` as KT_LAMBDA_EXPR.
        let m = p.start();
        while p.at(SyntaxKind::AT) {
            crate::parser::kotlin::declarations::parse_annotation(p);
        }
        parse_block(p);
        m.complete(p, vlie_common::SyntaxKind::KT_ANNOTATED_EXPR);
    } else {
        // `;` is a block-level separator, NOT the body — leave it for parse_statements.
        if !p.at(SyntaxKind::SEMICOLON) {
            parse_statement(p);
        }
    }
}

pub(crate) fn brace_control_body_is_lambda(p: &Parser) -> bool {
    let mut offset = 1usize;
    let mut depth = 1i32;
    loop {
        match p.nth(offset) {
            SyntaxKind::EOF => return false,
            SyntaxKind::L_BRACE | SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET => depth += 1,
            SyntaxKind::R_BRACE => {
                depth -= 1;
                if depth == 0 {
                    return false;
                }
            }
            SyntaxKind::R_PAREN | SyntaxKind::R_BRACKET => depth -= 1,
            // `a as () -> Unit` inside `{ ... }` is a block statement, not lambda params.
            // The `->` belongs to a function type in a cast expression.
            SyntaxKind::KT_AS_KW | SyntaxKind::KT_AS_SAFE_KW if depth == 1 => return false,
            // Declaration/control starters at depth 1 cannot be lambda params.
            SyntaxKind::KT_VAL_KW
            | SyntaxKind::KT_VAR_KW
            | SyntaxKind::KT_FUN_KW
            | SyntaxKind::KT_CLASS_KW
            | SyntaxKind::KT_INTERFACE_KW
            | SyntaxKind::KT_OBJECT_KW
            | SyntaxKind::KT_TYPEALIAS_KW
            | SyntaxKind::KT_FOR_KW
            | SyntaxKind::KT_WHILE_KW
            | SyntaxKind::KT_DO_KW
            | SyntaxKind::KT_IF_KW
            | SyntaxKind::KT_WHEN_KW
            | SyntaxKind::KT_RETURN_KW
            | SyntaxKind::KT_THROW_KW
            | SyntaxKind::KT_TRY_KW
                if depth == 1 =>
            {
                return false;
            }
            SyntaxKind::ARROW if depth == 1 => return true,
            _ => {}
        }
        offset += 1;
    }
}

// === Tests ===
