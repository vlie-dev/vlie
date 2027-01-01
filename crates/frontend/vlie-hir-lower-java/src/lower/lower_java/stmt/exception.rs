// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Non-recursive helpers for Java exception and jump statement lowering.

use smol_str::SmolStr;
use vlie_parse_queries::SyntaxNode;

use super::super::LoweringCtx;
use super::super::node_ident_text;
use crate::{BinaryOp, Expr, ExprId, Literal, LiteralKind, Stmt};

/// The name of the synthetic variable an expression resource's value is held
/// in, which no Java identifier can spell, so no source name resolves to it.
pub(crate) const EXPRESSION_RESOURCE: &str = "<resource>";

/// `if (resource != null) resource.close()`, which reports at `site`, the
/// resource as written. `value` is the expression an expression resource
/// names.
pub(crate) fn close_unless_null<'db>(
    ctx: &mut LoweringCtx<'db>,
    resource: crate::BindingId<'db>,
    value: Option<ExprId<'db>>,
    site: &SyntaxNode,
) -> ExprId<'db> {
    let held = ctx.alloc_expr(Expr::LocalRef(resource), None);
    let null = ctx.alloc_expr(
        Expr::Literal(Literal {
            kind: LiteralKind::Null,
        }),
        None,
    );
    let open = ctx.alloc_expr(
        Expr::BinaryOp {
            lhs: held,
            rhs: null,
            op: BinaryOp::Ne,
        },
        None,
    );
    let receiver = ctx.alloc_expr(Expr::LocalRef(resource), None);
    let close = ctx.alloc_expr_reported_at(
        Expr::Call {
            receiver: Some(receiver),
            method_name: SmolStr::new_inline("close"),
            args: Box::new([]),
            arg_names: Box::new([]),
            type_args: Box::new([]),
            outer: None,
        },
        site,
    );
    let closes = match value {
        None => crate::ResourceClose::Declared(resource),
        Some(value) => crate::ResourceClose::Expression(value),
    };
    ctx.source_map.resource_closes.insert(close, closes);
    let close = ctx.alloc_stmt(Stmt::Expr(close), None);
    let then_branch = ctx.alloc_expr(
        Expr::Block {
            stmts: Box::new([close]),
            tail: None,
            label: None,
        },
        None,
    );
    ctx.alloc_expr(
        Expr::If {
            condition: open,
            then_branch,
            else_branch: None,
        },
        None,
    )
}

pub(crate) fn lower_break_stmt<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let label = node_ident_text(node).and_then(|n| ctx.resolve_label(&n));
    ctx.alloc_expr_with_ptr(Expr::Break { label, value: None }, node)
}

pub(crate) fn lower_continue_stmt<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    let label = node_ident_text(node).and_then(|n| ctx.resolve_label(&n));
    ctx.alloc_expr_with_ptr(Expr::Continue { label }, node)
}
