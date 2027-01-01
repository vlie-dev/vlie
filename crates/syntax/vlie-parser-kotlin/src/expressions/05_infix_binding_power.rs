// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Infix Binding Power ===

/// Kind of Kotlin infix operator.
#[derive(Debug, Clone, Copy)]
pub enum InfixKind {
    /// Regular binary operator.
    Regular,
    /// Elvis operator (`?:`).
    Elvis,
    /// Range operator (`..`, `..<`).
    Range,
    /// Type operator (`is`, `!is`, `as`, `as?`).
    TypeOp,
    /// Containment operator (`in`, `!in`).
    InCheck,
    /// Named infix function call.
    InfixCall,
}

/// Return (left_bp, right_bp, kind) for the current infix operator, if any.
pub(crate) fn infix_binding_power(p: &Parser) -> Option<(u8, u8, InfixKind)> {
    let operator = match p.current() {
        SyntaxKind::IDENT if !is_infix_call(p) => return None,
        SyntaxKind::BANG if matches!(p.nth(1), SyntaxKind::KT_IS_KW | SyntaxKind::KT_IN_KW) => {
            p.nth(1)
        }
        kind => kind,
    };
    operator_binding_power(operator)
}

/// Binding powers for an infix token after contextual lookahead has classified it.
pub fn operator_binding_power(operator: SyntaxKind) -> Option<(u8, u8, InfixKind)> {
    let result = match operator {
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
        // Named checks: in, !in
        SyntaxKind::KT_IN_KW => (14, 15, InfixKind::InCheck),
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
        SyntaxKind::IDENT => (18, 19, InfixKind::InfixCall),
        _ => return None,
    };
    Some(result)
}

/// Whether the current identifier calls an infix function: an operand has to
/// follow it. A modifier that opens a declaration on a line of its own is none,
/// although newlines don't end an expression inside parentheses.
///
/// Every soft keyword can name an infix function: `1 out 2`.
fn is_infix_call(p: &Parser) -> bool {
    is_expr_start(p.nth(1))
        && crate::statements::declaration_on_new_line(p).is_none()
}
