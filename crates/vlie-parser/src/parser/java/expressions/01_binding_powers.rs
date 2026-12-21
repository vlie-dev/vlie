// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Binding Powers ===

/// Returns (left_bp, right_bp) for infix operators, or None if not infix.
pub(crate) fn infix_binding_power(kind: SyntaxKind) -> Option<(u8, u8)> {
    let bp = match kind {
        // Assignment (right-assoc): left > right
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
        | SyntaxKind::GT_GT_GT_EQ => (2, 1),
        // Ternary handled specially, but `?` triggers it at this level
        SyntaxKind::QUESTION => (4, 3),
        // Logical OR
        SyntaxKind::PIPE_PIPE => (6, 7),
        // Logical AND
        SyntaxKind::AMP_AMP => (8, 9),
        // Bitwise OR
        SyntaxKind::PIPE => (10, 11),
        // Bitwise XOR
        SyntaxKind::CARET => (12, 13),
        // Bitwise AND
        SyntaxKind::AMP => (14, 15),
        // Equality
        SyntaxKind::EQ_EQ | SyntaxKind::BANG_EQ => (16, 17),
        // Relational (< > <= >= instanceof)
        SyntaxKind::LT | SyntaxKind::GT | SyntaxKind::LT_EQ | SyntaxKind::GT_EQ => (18, 19),
        SyntaxKind::INSTANCEOF_KW => (18, 19),
        // Shift
        SyntaxKind::LT_LT | SyntaxKind::GT_GT | SyntaxKind::GT_GT_GT => (20, 21),
        // Additive
        SyntaxKind::PLUS | SyntaxKind::MINUS => (22, 23),
        // Multiplicative
        SyntaxKind::STAR | SyntaxKind::SLASH | SyntaxKind::PERCENT => (24, 25),
        _ => return None,
    };
    Some(bp)
}

/// Prefix binding power (right).
pub(crate) const PREFIX_BP: u8 = 27;
