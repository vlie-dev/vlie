// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Non-recursive helpers for Kotlin `when` lowering.
//!
//! Recursive `when` lowering runs on the explicit heap stack in
//! `super::driver`.

use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use super::super::LoweringCtx;
use crate::{Expr, ExprId, Literal, LiteralKind};

/// The `true` a `when` with no subject value compares its conditions with.
pub(super) fn subject_true<'db>(ctx: &mut LoweringCtx<'db>) -> ExprId<'db> {
    ctx.alloc_expr(
        Expr::Literal(Literal {
            kind: LiteralKind::Bool(true),
        }),
        None,
    )
}

/// Whether the value of `node`, an expression with branches, is used.
pub(super) fn is_used_as_expression(node: &SyntaxNode) -> bool {
    let mut value = node.clone();
    while let Some(parent) = value.parent() {
        match parent.kind() {
            SyntaxKind::KT_BLOCK => {
                let is_last = parent.children().last().as_ref() == Some(&value);
                let holder = parent.parent();
                match holder.map(|h| h.kind()) {
                    _ if !is_last => return false,
                    Some(SyntaxKind::KT_LAMBDA_EXPR) => return true,
                    Some(
                        SyntaxKind::KT_IF_EXPR
                        | SyntaxKind::KT_WHEN_ENTRY
                        | SyntaxKind::KT_TRY_EXPR
                        | SyntaxKind::KT_CATCH_CLAUSE,
                    ) => {}
                    _ => return false,
                }
            }
            SyntaxKind::KT_IF_EXPR if parent.children().next().as_ref() == Some(&value) => {
                return true;
            }
            SyntaxKind::KT_FOR_STMT | SyntaxKind::KT_WHILE_STMT => {
                return parent.children().last().as_ref() != Some(&value);
            }
            SyntaxKind::KT_DO_WHILE_STMT => {
                return parent.children().last().as_ref() == Some(&value);
            }
            SyntaxKind::KT_WHEN_EXPR if value.kind() != SyntaxKind::KT_WHEN_ENTRY => {
                return true;
            }
            SyntaxKind::KT_WHEN_ENTRY => {
                let is_body = !matches!(
                    value.kind(),
                    SyntaxKind::KT_WHEN_CONDITION | SyntaxKind::KT_WHEN_GUARD
                ) && parent
                    .children_with_tokens()
                    .skip_while(|e| e.kind() != SyntaxKind::ARROW)
                    .any(|e| e.as_node() == Some(&value));
                if !is_body {
                    return true;
                }
            }
            SyntaxKind::KT_IF_EXPR
            | SyntaxKind::KT_WHEN_EXPR
            | SyntaxKind::KT_TRY_EXPR
            | SyntaxKind::KT_CATCH_CLAUSE
            | SyntaxKind::KT_LABELED_EXPR
            | SyntaxKind::KT_ANNOTATED_EXPR
            | SyntaxKind::KT_PAREN_EXPR => {}
            SyntaxKind::KT_SOURCE_FILE => return false,
            _ => return true,
        }
        value = parent;
    }
    false
}
