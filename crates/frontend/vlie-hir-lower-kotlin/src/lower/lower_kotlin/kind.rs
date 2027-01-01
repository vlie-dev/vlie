// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type reference helpers and operator lookup tables for Kotlin lowering.

use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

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
    vlie_item_tree::kotlin_type_ref(node)
}

/// The type written after `node`'s own colon. A missing type is an error
/// type, so nothing infers a type in its place; no colon gives `None`.
pub(super) fn kt_type_after_colon(node: &SyntaxNode) -> Option<TypeRef> {
    let mut past_colon = false;
    for child in node.children_with_tokens() {
        match child {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::COLON => {
                past_colon = true;
            }
            rowan::NodeOrToken::Node(n)
                if past_colon && (is_kt_type(n.kind()) || n.kind() == SyntaxKind::ERROR) =>
            {
                return Some(kt_type_ref(&n));
            }
            _ => {}
        }
    }
    past_colon.then_some(TypeRef::Error)
}

/// The type arguments written in `node`'s own `KT_TYPE_ARG_LIST`.
pub(super) fn kt_type_args(node: &SyntaxNode) -> Vec<TypeRef> {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_TYPE_ARG_LIST)
        .flat_map(|list| vlie_item_tree::kotlin_type_arg_list(&list))
        .collect()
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

pub(super) fn kt_binary_op(kind: SyntaxKind) -> Option<BinaryOp> {
    Some(match kind {
        SyntaxKind::PLUS => BinaryOp::Add,
        SyntaxKind::MINUS => BinaryOp::Sub,
        SyntaxKind::STAR => BinaryOp::Mul,
        SyntaxKind::SLASH => BinaryOp::Div,
        SyntaxKind::PERCENT => BinaryOp::Mod,
        SyntaxKind::AMP_AMP => BinaryOp::And,
        SyntaxKind::PIPE_PIPE => BinaryOp::Or,
        SyntaxKind::EQ_EQ => BinaryOp::Eq,
        SyntaxKind::EQ_EQ_EQ => BinaryOp::RefEq,
        SyntaxKind::BANG_EQ => BinaryOp::Ne,
        SyntaxKind::BANG_EQ_EQ => BinaryOp::RefNe,
        SyntaxKind::LT => BinaryOp::Lt,
        SyntaxKind::GT => BinaryOp::Gt,
        SyntaxKind::LT_EQ => BinaryOp::Le,
        SyntaxKind::GT_EQ => BinaryOp::Ge,
        _ => return None,
    })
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
