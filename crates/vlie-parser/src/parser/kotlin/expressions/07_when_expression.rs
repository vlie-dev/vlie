// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === When Expression Helpers ===

/// Look past leading annotations inside a `when` subject to see if `val` follows.
pub(crate) fn peek_after_when_subject_annotations(p: &Parser) -> SyntaxKind {
    let mut off = 0;
    loop {
        if p.nth(off) == SyntaxKind::AT {
            off += 1;
            while p.nth(off) == SyntaxKind::IDENT
                || p.nth(off) == SyntaxKind::DOT
                || p.nth(off) == SyntaxKind::COLON
            {
                off += 1;
            }
            if p.nth(off) == SyntaxKind::L_PAREN {
                let mut depth = 1;
                off += 1;
                while depth > 0 && p.nth(off) != SyntaxKind::EOF {
                    if p.nth(off) == SyntaxKind::L_PAREN {
                        depth += 1;
                    } else if p.nth(off) == SyntaxKind::R_PAREN {
                        depth -= 1;
                    }
                    off += 1;
                }
            }
        } else {
            break;
        }
    }
    p.nth(off)
}

/// Parse the variable part of a when subject after `val`.
/// Handles: `x = expr`, `x: T = expr`, `(x, y) = expr`, `T.x = expr`, `@Ann T.x: T2 = expr`
pub(crate) fn parse_when_subject_variable(p: &mut Parser) {
    while p.at(SyntaxKind::AT) {
        crate::parser::kotlin::declarations::parse_annotation(p);
    }

    if p.at(SyntaxKind::L_PAREN) {
        crate::parser::kotlin::statements::parse_destructuring_decl(p);
    } else {
        crate::parser::kotlin::declarations::parse_property_name_and_receiver(p);
    }

    if p.eat(SyntaxKind::COLON) {
        crate::parser::kotlin::types::expect_type(p);
    }

    if p.at(SyntaxKind::IDENT) && p.current_text() == "by" {
        crate::parser::kotlin::declarations::parse_property_delegate(p);
    } else if p.eat(SyntaxKind::EQ) {
        parse_required_expr(p);
    }
}
