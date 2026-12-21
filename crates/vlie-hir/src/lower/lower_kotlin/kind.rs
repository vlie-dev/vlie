// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type reference helpers and operator lookup tables for Kotlin lowering.

use vlie_common::SyntaxKind;
use vlie_def::TypeRef;
use vlie_parser::SyntaxNode;

use crate::BinaryOp;

// ── Type reference helpers ────────────────────────────────────────────────────

pub(super) fn is_kt_type(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_USER_TYPE
            | SyntaxKind::KT_NULLABLE_TYPE
            | SyntaxKind::KT_FUNCTION_TYPE
            | SyntaxKind::KT_PAREN_TYPE
            | SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE
            | SyntaxKind::KT_RECEIVER_TYPE
    )
}

/// A Kotlin type written in a body, read as a declaration's type is, so a
/// local's `(Box) -> Int` or `List<String>` keeps its function type, its
/// qualifier and its arguments.
pub(super) fn kt_type_ref(node: &SyntaxNode) -> TypeRef {
    vlie_def::kotlin_type_ref(node)
}

pub(super) fn kt_type_after_colon(node: &SyntaxNode) -> Option<TypeRef> {
    let mut past_colon = false;
    for child in node.children_with_tokens() {
        match child {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::COLON => {
                past_colon = true;
            }
            rowan::NodeOrToken::Node(n) if past_colon && is_kt_type(n.kind()) => {
                return Some(kt_type_ref(&n));
            }
            _ => {}
        }
    }
    None
}

// ── Operator helpers ──────────────────────────────────────────────────────────

/// Detect `in` / `!in` operator tokens as direct children of a `KT_BINARY_EXPR`.
/// Returns `Some(BinaryOp::In)` for `x in y` and `Some(BinaryOp::NotIn)` for `x !in y`.
pub(super) fn detect_kt_in_op(node: &SyntaxNode) -> Option<BinaryOp> {
    let mut prev_was_bang = false;
    for child in node.children_with_tokens() {
        match child {
            rowan::NodeOrToken::Token(t) => match t.kind() {
                SyntaxKind::BANG => {
                    prev_was_bang = true;
                }
                SyntaxKind::KT_IN_KW => {
                    return Some(if prev_was_bang {
                        BinaryOp::NotIn
                    } else {
                        BinaryOp::In
                    });
                }
                k if !k.is_trivia() => {
                    prev_was_bang = false;
                }
                _ => {}
            },
            rowan::NodeOrToken::Node(_) => {
                prev_was_bang = false;
            }
        }
    }
    None
}

pub(super) fn is_kt_binary_op(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::PLUS
            | SyntaxKind::MINUS
            | SyntaxKind::STAR
            | SyntaxKind::SLASH
            | SyntaxKind::PERCENT
            | SyntaxKind::AMP_AMP
            | SyntaxKind::PIPE_PIPE
            | SyntaxKind::EQ_EQ
            | SyntaxKind::BANG_EQ
            | SyntaxKind::EQ_EQ_EQ
            | SyntaxKind::BANG_EQ_EQ
            | SyntaxKind::LT
            | SyntaxKind::GT
            | SyntaxKind::LT_EQ
            | SyntaxKind::GT_EQ
    )
}

pub(super) fn kt_binary_op(kind: SyntaxKind) -> Option<BinaryOp> {
    Some(match kind {
        SyntaxKind::PLUS => BinaryOp::Add,
        SyntaxKind::MINUS => BinaryOp::Sub,
        SyntaxKind::STAR => BinaryOp::Mul,
        SyntaxKind::SLASH => BinaryOp::Div,
        SyntaxKind::PERCENT => BinaryOp::Mod,
        SyntaxKind::AMP_AMP => BinaryOp::And,
        SyntaxKind::PIPE_PIPE => BinaryOp::Or,
        SyntaxKind::EQ_EQ | SyntaxKind::EQ_EQ_EQ => BinaryOp::Eq,
        SyntaxKind::BANG_EQ | SyntaxKind::BANG_EQ_EQ => BinaryOp::Ne,
        SyntaxKind::LT => BinaryOp::Lt,
        SyntaxKind::GT => BinaryOp::Gt,
        SyntaxKind::LT_EQ => BinaryOp::Le,
        SyntaxKind::GT_EQ => BinaryOp::Ge,
        _ => return None,
    })
}

pub(super) fn is_kt_assign_op(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::PLUS_EQ
            | SyntaxKind::MINUS_EQ
            | SyntaxKind::STAR_EQ
            | SyntaxKind::SLASH_EQ
            | SyntaxKind::PERCENT_EQ
    )
}

pub(super) fn kt_compound_assign_op(kind: SyntaxKind) -> Option<BinaryOp> {
    Some(match kind {
        SyntaxKind::PLUS_EQ => BinaryOp::Add,
        SyntaxKind::MINUS_EQ => BinaryOp::Sub,
        SyntaxKind::STAR_EQ => BinaryOp::Mul,
        SyntaxKind::SLASH_EQ => BinaryOp::Div,
        SyntaxKind::PERCENT_EQ => BinaryOp::Mod,
        _ => return None,
    })
}
