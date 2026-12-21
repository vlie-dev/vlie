// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Infix Binding Power ===

#[derive(Debug, Clone, Copy)]
pub(crate) enum InfixKind {
    Regular,
    Elvis,
    Range,
    TypeOp,
    InCheck,
    InfixCall,
}

/// Return (left_bp, right_bp, kind) for the current infix operator, if any.
pub(crate) fn infix_binding_power(p: &mut Parser) -> Option<(u8, u8, InfixKind)> {
    let result = match p.current() {
        // Assignment: = += -= *= /= %=
        SyntaxKind::EQ => (2, 1, InfixKind::Regular),
        SyntaxKind::PLUS_EQ
        | SyntaxKind::MINUS_EQ
        | SyntaxKind::STAR_EQ
        | SyntaxKind::SLASH_EQ
        | SyntaxKind::PERCENT_EQ => (2, 1, InfixKind::Regular),
        // Disjunction: ||
        SyntaxKind::PIPE_PIPE => (6, 7, InfixKind::Regular),
        // Conjunction: &&
        SyntaxKind::AMP_AMP => (8, 9, InfixKind::Regular),
        // Equality: == != === !==
        SyntaxKind::EQ_EQ | SyntaxKind::BANG_EQ => (10, 11, InfixKind::Regular),
        SyntaxKind::EQ_EQ_EQ | SyntaxKind::BANG_EQ_EQ => (10, 11, InfixKind::Regular),
        // Comparison: < > <= >=
        SyntaxKind::LT | SyntaxKind::GT | SyntaxKind::LT_EQ | SyntaxKind::GT_EQ => {
            (12, 13, InfixKind::Regular)
        }
        // Named checks: is, !is
        SyntaxKind::KT_IS_KW => (14, 15, InfixKind::TypeOp),
        SyntaxKind::BANG if p.nth(1) == SyntaxKind::KT_IS_KW => (14, 15, InfixKind::TypeOp),
        // Named checks: in, !in
        SyntaxKind::KT_IN_KW => (14, 15, InfixKind::InCheck),
        SyntaxKind::BANG if p.nth(1) == SyntaxKind::KT_IN_KW => (14, 15, InfixKind::InCheck),
        // Elvis: ?:
        SyntaxKind::ELVIS => (16, 17, InfixKind::Elvis),
        // Range: .. ..<
        SyntaxKind::RANGE | SyntaxKind::RANGE_UNTIL => (20, 21, InfixKind::Range),
        // Additive: + -
        SyntaxKind::PLUS | SyntaxKind::MINUS => (22, 23, InfixKind::Regular),
        // Multiplicative: * / %
        SyntaxKind::STAR | SyntaxKind::SLASH | SyntaxKind::PERCENT => (24, 25, InfixKind::Regular),
        // Type cast: as, as?
        SyntaxKind::KT_AS_KW | SyntaxKind::KT_AS_SAFE_KW => (26, 27, InfixKind::TypeOp),
        // Infix function call: `a foo b` where foo is IDENT
        SyntaxKind::IDENT if is_infix_call(p) => (18, 19, InfixKind::InfixCall),
        _ => return None,
    };
    Some(result)
}

/// Check if current IDENT is an infix function call.
/// It must not be a keyword and nth(1) must be an expression start.
pub(crate) fn is_infix_call(p: &Parser) -> bool {
    // Must not be a soft keyword that means something else
    let text = p.current_text();
    if text == "in" || text == "is" || text == "as" || text == "out" {
        return false;
    }
    is_expr_start(p.nth(1))
}
