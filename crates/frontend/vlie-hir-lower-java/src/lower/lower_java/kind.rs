// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::BinaryOp;

/// The type a local or resource declaration writes. `var` stays the type
/// name `var` (`TypeRef::is_var`), because whether it asks for inference
/// depends on the release, which inference reads and lowering doesn't.
pub(super) fn extract_java_type_ref(node: &SyntaxNode) -> Option<TypeRef> {
    let type_node = node.children().find(|c| is_java_type(c.kind()))?;
    Some(java_type_ref(&type_node))
}

pub(super) fn is_java_type(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_TYPE
            | SyntaxKind::PRIMITIVE_TYPE
            | SyntaxKind::ARRAY_TYPE
            | SyntaxKind::WILDCARD_TYPE
            | SyntaxKind::VAR_TYPE
    )
}

/// Extract a `TypeRef` from a body-position Java type node (a local var decl,
/// try-with-resources resource, cast, `instanceof` pattern, or explicit `new`/
/// call type argument) — delegates entirely to `vlie_def`'s collector
/// implementation, which is also used for declaration-position type refs
/// (fields, params, return types).
///
/// This used to be a separate, hand-rolled reimplementation that only
/// classified JSR-308 nullability annotations and otherwise hardcoded
/// `qualifier: []`/`type_args: []` — silently dropping every explicit generic
/// type argument (`List<String>`, `ArrayList<String>`, ...) from *any*
/// body-position type reference. A `List<String> xs = new ArrayList<>();`
/// local declaration lost its own `<String>`, so comparing it against the
/// initializer's real (correctly parsed, since `new ArrayList<String>()`'s
/// constructor type args go through the same buggy path only for *this* type
/// ref, not the receiver arg count check) type produced a bogus arity
/// mismatch in `SubtypeChecker::check_type_args_compatible` and a false
/// `J08001 IncompatibleTypes`. Delegating to the one correct implementation
/// fixes every body-position callsite at once.
pub(super) fn java_type_ref(node: &SyntaxNode) -> TypeRef {
    vlie_item_tree::java_type_ref(node)
}

pub(super) fn is_binary_op(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::PLUS
            | SyntaxKind::MINUS
            | SyntaxKind::STAR
            | SyntaxKind::SLASH
            | SyntaxKind::PERCENT
            | SyntaxKind::AMP
            | SyntaxKind::PIPE
            | SyntaxKind::CARET
            | SyntaxKind::LT_LT
            | SyntaxKind::GT_GT
            | SyntaxKind::GT_GT_GT
            | SyntaxKind::AMP_AMP
            | SyntaxKind::PIPE_PIPE
            | SyntaxKind::EQ_EQ
            | SyntaxKind::BANG_EQ
            | SyntaxKind::LT
            | SyntaxKind::GT
            | SyntaxKind::LT_EQ
            | SyntaxKind::GT_EQ
    )
}

pub(super) fn binary_op_from_kind(kind: SyntaxKind) -> Option<BinaryOp> {
    Some(match kind {
        SyntaxKind::PLUS => BinaryOp::Add,
        SyntaxKind::MINUS => BinaryOp::Sub,
        SyntaxKind::STAR => BinaryOp::Mul,
        SyntaxKind::SLASH => BinaryOp::Div,
        SyntaxKind::PERCENT => BinaryOp::Mod,
        SyntaxKind::AMP => BinaryOp::BitAnd,
        SyntaxKind::PIPE => BinaryOp::BitOr,
        SyntaxKind::CARET => BinaryOp::Xor,
        SyntaxKind::LT_LT => BinaryOp::Shl,
        SyntaxKind::GT_GT => BinaryOp::Shr,
        SyntaxKind::GT_GT_GT => BinaryOp::UShr,
        SyntaxKind::AMP_AMP => BinaryOp::And,
        SyntaxKind::PIPE_PIPE => BinaryOp::Or,
        SyntaxKind::EQ_EQ => BinaryOp::Eq,
        SyntaxKind::BANG_EQ => BinaryOp::Ne,
        SyntaxKind::LT => BinaryOp::Lt,
        SyntaxKind::GT => BinaryOp::Gt,
        SyntaxKind::LT_EQ => BinaryOp::Le,
        SyntaxKind::GT_EQ => BinaryOp::Ge,
        _ => return None,
    })
}

pub(super) fn is_compound_assign_op(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::PLUS_EQ
            | SyntaxKind::MINUS_EQ
            | SyntaxKind::STAR_EQ
            | SyntaxKind::SLASH_EQ
            | SyntaxKind::PERCENT_EQ
            | SyntaxKind::AMP_EQ
            | SyntaxKind::PIPE_EQ
            | SyntaxKind::CARET_EQ
            | SyntaxKind::LT_LT_EQ
            | SyntaxKind::GT_GT_EQ
            | SyntaxKind::GT_GT_GT_EQ
    )
}

pub(super) fn compound_assign_op(kind: SyntaxKind) -> Option<BinaryOp> {
    Some(match kind {
        SyntaxKind::PLUS_EQ => BinaryOp::Add,
        SyntaxKind::MINUS_EQ => BinaryOp::Sub,
        SyntaxKind::STAR_EQ => BinaryOp::Mul,
        SyntaxKind::SLASH_EQ => BinaryOp::Div,
        SyntaxKind::PERCENT_EQ => BinaryOp::Mod,
        SyntaxKind::AMP_EQ => BinaryOp::BitAnd,
        SyntaxKind::PIPE_EQ => BinaryOp::BitOr,
        SyntaxKind::CARET_EQ => BinaryOp::Xor,
        SyntaxKind::LT_LT_EQ => BinaryOp::Shl,
        SyntaxKind::GT_GT_EQ => BinaryOp::Shr,
        SyntaxKind::GT_GT_GT_EQ => BinaryOp::UShr,
        _ => return None,
    })
}
