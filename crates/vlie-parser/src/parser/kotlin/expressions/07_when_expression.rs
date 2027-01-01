// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;
use crate::parser::kotlin::statements::{EntryKeyword, parse_destructuring_decl};

// === When Expression Helpers ===

/// Whether the subject of a `when` declares a variable: `val`, or a `var` for a
/// later stage to reject, past annotations.
pub(crate) fn at_when_subject_variable(p: &Parser) -> bool {
    let at = crate::parser::kotlin::declarations::skip_annotations(p, 0);
    matches!(p.nth(at), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW)
}

/// Parse the variable part of a when subject after `val`.
/// Handles: `x = expr`, `x: T = expr`, `(x, y) = expr`, `T.x = expr`, `@Ann T.x: T2 = expr`
pub(crate) fn parse_when_subject_variable(p: &mut Parser) {
    while p.at(SyntaxKind::AT) {
        crate::parser::kotlin::declarations::parse_annotation(p);
    }

    if p.at(SyntaxKind::L_PAREN) {
        parse_destructuring_decl(p, EntryKeyword::None);
    } else {
        crate::parser::kotlin::declarations::parse_property_name_and_receiver(p);
    }

    crate::parser::kotlin::types::parse_type_clause(p);

    if p.at(SyntaxKind::IDENT) && p.current_text() == "by" {
        crate::parser::kotlin::declarations::parse_property_delegate(p);
    } else if p.eat(SyntaxKind::EQ) {
        parse_required_expr(p);
    }
}
