// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Jump and label lowering for Kotlin.

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_parser::SyntaxNode;
use vlie_parser::ast::kotlin::labels::{ReturnTarget, return_target};

use super::super::{LoweringCtx, child_node, node_ident_text};
use super::expr::lower_expr;
use super::kind::is_kt_type;
use super::lower_stmt_or_expr;
use crate::{Expr, ExprId};

pub(super) fn lower_kt_jump_expr<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    // return, break, continue, throw
    let kw = node.children_with_tokens().find_map(|it| match it {
        rowan::NodeOrToken::Token(t)
            if matches!(
                t.kind(),
                SyntaxKind::KT_RETURN_KW
                    | SyntaxKind::KT_BREAK_KW
                    | SyntaxKind::KT_CONTINUE_KW
                    | SyntaxKind::KT_THROW_KW
            ) =>
        {
            Some(t.kind())
        }
        _ => None,
    });

    // Optional label after @ for return@label, break@label, continue@label.
    let label_name = child_node(node, SyntaxKind::KT_LABEL).and_then(|l| node_ident_text(&l));
    let label = label_name.as_deref().and_then(|n| ctx.resolve_label(n));

    // A label with no `label@` in scope names a function: `return@f` in `f`
    // is a plain `return`, and `return@forEach` leaves the lambda given to
    // `forEach`, which inference finds by the name kept here. No label is
    // allocated for a name that nothing in the source declares.
    // A `break` or a `continue` leaves no function, whatever its label names.
    let unresolved_label_name = label_name.filter(|name| {
        label.is_none()
            && !(kw == Some(SyntaxKind::KT_RETURN_KW)
                && matches!(
                    return_target(node, name),
                    ReturnTarget::Function(function)
                        if function.kind() != SyntaxKind::KT_LAMBDA_EXPR
                ))
    });

    match kw {
        Some(SyntaxKind::KT_RETURN_KW) => {
            // Skip KT_LABEL — it carries the `@label` target, not the return value.
            let value = node
                .children()
                .find(|c| c.kind() != SyntaxKind::KT_LABEL)
                .map(|c| lower_expr(ctx, &c));
            let id = ctx.alloc_expr_with_ptr(
                Expr::Return {
                    value,
                    target: label,
                },
                node,
            );
            if let Some(name) = unresolved_label_name {
                ctx.source_map.unresolved_jump_labels.insert(id, name);
            }
            id
        }
        Some(SyntaxKind::KT_BREAK_KW) => {
            // break-outside-loop is caught by the syntax analysis (K19001); not duplicated here.
            let id = ctx.alloc_expr_with_ptr(Expr::Break { label, value: None }, node);
            if let Some(name) = unresolved_label_name {
                ctx.source_map.unresolved_jump_labels.insert(id, name);
            }
            id
        }
        Some(SyntaxKind::KT_CONTINUE_KW) => {
            // continue-outside-loop is caught by the syntax analysis (K19002); not duplicated here.
            let id = ctx.alloc_expr_with_ptr(Expr::Continue { label }, node);
            if let Some(name) = unresolved_label_name {
                ctx.source_map.unresolved_jump_labels.insert(id, name);
            }
            id
        }
        Some(SyntaxKind::KT_THROW_KW) => {
            let expr = node
                .children()
                .next()
                .map(|c| lower_expr(ctx, &c))
                .unwrap_or_else(|| ctx.absent_expr(node));
            ctx.alloc_expr_with_ptr(Expr::Throw(expr), node)
        }
        _ => ctx.alloc_expr_with_ptr(Expr::Missing, node),
    }
}

pub(super) fn lower_kt_labeled_expr<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    // label@ expr — the label name is a KT_NAME child (older shapes used KT_LABEL).
    let label_name = child_node(node, SyntaxKind::KT_NAME)
        .or_else(|| child_node(node, SyntaxKind::KT_LABEL))
        .and_then(|l| node_ident_text(&l))
        .or_else(|| node_ident_text(node))
        .unwrap_or_else(|| SmolStr::new_inline("__label__"));
    let label_id = ctx.alloc_label(label_name.clone());
    ctx.named_labels.push((label_name, label_id));

    let inner_node = node
        .children()
        .find(|c| !matches!(c.kind(), SyntaxKind::KT_LABEL | SyntaxKind::KT_NAME));
    // The label belongs to the loop, the target of `break@label` and
    // `continue@label`, or to the function literal, the target of
    // `return@label`, so it goes to that expression's lowering, which takes
    // it. Offered only when that is what is labeled, as `lower_labeled_stmt`
    // does for Java.
    let takes_label = inner_node.as_ref().is_some_and(|labeled| {
        let annotated = std::iter::successors(Some(labeled.clone()), |n| {
            (n.kind() == SyntaxKind::KT_ANNOTATED_EXPR)
                .then(|| n.children().last())
                .flatten()
        });
        annotated.last().is_some_and(|n| {
            matches!(
                n.kind(),
                SyntaxKind::KT_FOR_STMT
                    | SyntaxKind::KT_WHILE_STMT
                    | SyntaxKind::KT_DO_WHILE_STMT
                    | SyntaxKind::KT_LAMBDA_EXPR
                    | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
                    | SyntaxKind::KT_FUN_DECL
            )
        })
    });
    let prev_pending = std::mem::replace(&mut ctx.pending_label, takes_label.then_some(label_id));
    let inner = inner_node
        .map(|c| {
            // Label on a property declaration (e.g. `L@ val fn = {}`) is syntactically
            // accepted but semantically invalid. Extract the initializer as the expression.
            if c.kind() == SyntaxKind::KT_PROPERTY_DECL {
                lower_kt_property_initializer_expr(ctx, &c).unwrap_or_else(|| ctx.absent_expr(node))
            } else {
                lower_stmt_or_expr(ctx, &c)
            }
        })
        .unwrap_or_else(|| ctx.absent_expr(node));
    ctx.pending_label = prev_pending;
    ctx.named_labels.pop();
    inner
}

/// Extract and lower the initializer from a property declaration as an expression.
/// Returns `None` when the property has no initializer.
fn lower_kt_property_initializer_expr<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> Option<ExprId<'db>> {
    node.children()
        .find(|c| {
            !matches!(
                c.kind(),
                SyntaxKind::KT_MODIFIER_LIST
                    | SyntaxKind::KT_NAME
                    | SyntaxKind::KT_GETTER
                    | SyntaxKind::KT_SETTER
                    | SyntaxKind::KT_PROPERTY_DELEGATE
                    | SyntaxKind::KT_ANNOTATION
                    | SyntaxKind::KT_DESTRUCTURING_DECL
                    | SyntaxKind::KT_TYPE_PARAM_LIST
            ) && !is_kt_type(c.kind())
        })
        .map(|c| lower_expr(ctx, &c))
}
