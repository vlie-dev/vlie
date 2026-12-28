// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Statement lowering for Kotlin.

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_def::TypeRef;
use vlie_parser::ast::kotlin::{
    HasBlock, HasParam, KtCatchClause, KtDestructuringDecl, KtForStmt, KtTryExpr,
};
use vlie_parser::{AstNode, SyntaxNode};

use super::super::{LoweringCtx, child_node, node_ident_range, node_ident_text, ptr_of};
use super::expr::lower_expr;
use super::kind::{is_kt_type, kt_compound_assign_op, kt_type_ref};
use super::{
    Destructured, lower_kt_block, lower_kt_block_contents_then, lower_kt_destructuring_component,
    lower_param, lower_stmt_or_expr, significant_range,
};
use crate::{Binding, CatchClause, ConventionSiteKind, Expr, ExprId, Stmt, StmtId, UnaryOp};

/// Allocate an empty `Expr::Block` with no source pointer, used as the HIR body for
/// control structures whose body is syntactically absent (`if (c);`, `while (c);`, etc.).
pub(super) fn empty_block<'db>(ctx: &mut LoweringCtx<'db>) -> ExprId<'db> {
    ctx.alloc_expr(
        Expr::Block {
            stmts: Box::new([]),
            tail: None,
            label: None,
        },
        None,
    )
}

/// The loop's own exit test `if (!cond) break`, recorded in
/// `Body::loop_condition_tests`: what a `while`, a `do`-`while` and a `for`
/// leave their [`Expr::Loop`] through.
fn break_unless<'db>(ctx: &mut LoweringCtx<'db>, cond: ExprId<'db>) -> ExprId<'db> {
    let break_expr = ctx.alloc_expr(
        Expr::Break {
            label: None,
            value: None,
        },
        None,
    );
    let not_cond = ctx.alloc_expr(
        Expr::UnaryOp {
            expr: cond,
            op: UnaryOp::Not,
        },
        None,
    );
    let if_break = ctx.alloc_expr(
        Expr::If {
            condition: not_cond,
            then_branch: break_expr,
            else_branch: None,
        },
        None,
    );
    ctx.loop_condition_tests.push(if_break);
    if_break
}

pub(super) fn lower_kt_for_stmt<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // for (x in collection) { body }
    // Desugar to: { let $iter = collection.iterator(); loop { if
    // (!$iter.hasNext()) break; let x = $iter.next(); body } }, the
    // `if (!cond) break` shape `lower_kt_while_stmt` uses, so the CFG has the
    // edge that leaves the loop when the iterator is exhausted and the code
    // after the loop is reachable. Both steps read the `$iter` binding, so
    // `collection` is evaluated once, before the loop. A destructured element
    // is bound the same way, for its components to read.
    // Claim an enclosing `label@` for this loop before its body is lowered.
    let loop_label = ctx.pending_label.take();
    let param_node = KtForStmt::cast(node.clone()).and_then(|f| f.param());
    let destr_node = param_node
        .as_ref()
        .and_then(|p| child_node(p.syntax(), SyntaxKind::KT_DESTRUCTURING_DECL))
        .and_then(KtDestructuringDecl::cast);

    // The iterable is the expression that is NOT the parameter and NOT the block.
    let iterable_node = node
        .children()
        .find(|c| !matches!(c.kind(), SyntaxKind::KT_PARAM | SyntaxKind::KT_BLOCK));
    let iterable = iterable_node
        .as_ref()
        .map(|c| lower_expr(ctx, c))
        .unwrap_or_else(|| ctx.absent_expr(node));

    let iter_call = ctx.alloc_expr(
        Expr::Call {
            receiver: Some(iterable),
            method_name: SmolStr::new_inline("iterator"),
            args: Box::new([]),
            arg_names: Box::new([]),
            type_args: Box::new([]),
            outer: None,
        },
        None,
    );
    let iterable_range = iterable_node.as_ref().and_then(significant_range);
    let call_site = |ctx: &mut LoweringCtx<'db>, call: ExprId<'db>| {
        if let Some(range) = iterable_range {
            ctx.record_convention_site(call, range, ConventionSiteKind::Unnamed);
        }
    };
    call_site(ctx, iter_call);
    // The iterator is bound once, before the loop, to a binding no name
    // lookup finds, so a source `` `$iter` `` still names its own local; each
    // step reads the binding and reports at the iterable, the source text it
    // stands for.
    let (iter_binding, let_iter) = ctx.alloc_synthetic_let("$iter", iter_call);
    let step_call = |ctx: &mut LoweringCtx<'db>, name: &'static str| {
        let iterator = ctx.alloc_expr(Expr::LocalRef(iter_binding), None);
        let call = Expr::Call {
            receiver: Some(iterator),
            method_name: SmolStr::new_inline(name),
            args: Box::new([]),
            arg_names: Box::new([]),
            type_args: Box::new([]),
            outer: None,
        };
        let call = match iterable_node.as_ref() {
            Some(site) => ctx.alloc_expr_reported_at(call, site),
            None => ctx.alloc_expr(call, None),
        };
        call_site(ctx, call);
        call
    };
    let has_next_call = step_call(ctx, "hasNext");
    let test = break_unless(ctx, has_next_call);
    let mut loop_stmts: Vec<StmtId<'db>> = vec![ctx.alloc_stmt(Stmt::Expr(test), None)];
    let next_call = step_call(ctx, "next");

    // The loop variable is declared before the body, which sees it.
    ctx.push_scope(crate::scopes::ScopeKind::For);
    if let Some(destr) = destr_node {
        // Destructuring for-parameter: for ([a, b] in xs) or for ((val a = x, val b = y) in xs).
        let (binding, let_value) = ctx.alloc_synthetic_let("$destructured", next_call);
        loop_stmts.push(let_value);
        let value = Destructured {
            binding,
            site: iterable_node.clone(),
        };
        for (i, comp) in destr.destructuring_components().enumerate() {
            lower_kt_destructuring_component(
                ctx,
                comp.syntax(),
                Some(&value),
                i,
                false,
                &mut loop_stmts,
            );
        }
    } else {
        let type_ref = param_node
            .as_ref()
            .and_then(|p| p.syntax().children().find(|c| is_kt_type(c.kind())))
            .map(|t| kt_type_ref(&t));
        let param = param_node
            .map(|p| lower_param(ctx, p.syntax()))
            .unwrap_or_else(|| ctx.absent_pat(node));
        loop_stmts.push(ctx.alloc_stmt(
            Stmt::Let {
                pat: param,
                type_ref,
                initializer: Some(next_call),
                delegate: None,
                is_mutable: false,
            },
            None,
        ));
    }

    ctx.loop_depth += 1;
    // A body without braces is the second child after the loop variable, the
    // first being the iterable.
    let body = node
        .children()
        .filter(|c| c.kind() != SyntaxKind::KT_PARAM)
        .nth(1)
        .map(|b| lower_stmt_or_block(ctx, &b))
        // `for (x in xs);` has no body node (see `empty_block`).
        .unwrap_or_else(|| empty_block(ctx));
    ctx.loop_depth -= 1;
    loop_stmts.push(ctx.alloc_stmt(Stmt::Expr(body), None));

    let loop_body = ctx.alloc_expr(
        Expr::Block {
            stmts: loop_stmts.into_boxed_slice(),
            tail: None,
            label: None,
        },
        None,
    );
    let loop_expr = ctx.alloc_expr(
        Expr::Loop {
            body: loop_body,
            step: None,
            label: loop_label,
        },
        None,
    );
    let loop_stmt = ctx.alloc_stmt(Stmt::Expr(loop_expr), None);

    let result = ctx.alloc_expr_with_ptr(
        Expr::Block {
            stmts: Box::new([let_iter, loop_stmt]),
            tail: None,
            label: None,
        },
        node,
    );
    ctx.pop_scope(); // For scope
    result
}

pub(super) fn lower_kt_while_stmt<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    // Claim an enclosing `label@` for this loop before its body is lowered.
    let loop_label = ctx.pending_label.take();
    let mut children = node.children();
    let cond = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));

    ctx.loop_depth += 1;
    // `while (cond);` has no body node — parse_control_body skips `;` without producing one.
    let body_inner = children
        .next()
        .map(|c| lower_stmt_or_block(ctx, &c))
        .unwrap_or_else(|| empty_block(ctx));
    ctx.loop_depth -= 1;

    let test = break_unless(ctx, cond);
    let if_stmt = ctx.alloc_stmt(Stmt::Expr(test), None);
    let body_stmt = ctx.alloc_stmt(Stmt::Expr(body_inner), None);
    let loop_block = ctx.alloc_expr(
        Expr::Block {
            stmts: Box::new([if_stmt, body_stmt]),
            tail: None,
            label: None,
        },
        None,
    );
    ctx.alloc_expr_with_ptr(
        Expr::Loop {
            body: loop_block,
            step: None,
            label: loop_label,
        },
        node,
    )
}

pub(super) fn lower_kt_do_while_stmt<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    // Claim an enclosing `label@` for this loop before its body is lowered.
    let loop_label = ctx.pending_label.take();
    // `do while (cond);` has no body node — parse_control_body skips `;`
    // without producing one, so the only child present is the condition.
    let mut children: Vec<SyntaxNode> = node.children().collect();
    let cond_node = children.pop();
    // The condition is lowered once the body is, outside the loop's own depth.
    let lower_cond = |ctx: &mut LoweringCtx<'db>| {
        ctx.loop_depth -= 1;
        cond_node
            .map(|c| lower_expr(ctx, &c))
            .unwrap_or_else(|| ctx.absent_expr(node))
    };
    ctx.loop_depth += 1;
    let (body_inner, cond) = match children.into_iter().next() {
        // The condition of a `do`-`while` sees the locals its body's block
        // declares, so it is lowered before the block's scopes close.
        Some(block) if block.kind() == SyntaxKind::KT_BLOCK => {
            let (stmts, tail, cond) = lower_kt_block_contents_then(ctx, &block, lower_cond);
            let body = ctx.alloc_expr_with_ptr(
                Expr::Block {
                    stmts: stmts.into_boxed_slice(),
                    tail,
                    label: None,
                },
                &block,
            );
            super::record_brace(ctx, body, &block);
            (body, cond)
        }
        Some(statement) => {
            let body = lower_stmt_or_expr(ctx, &statement);
            (body, lower_cond(ctx))
        }
        None => {
            let body = empty_block(ctx);
            (body, lower_cond(ctx))
        }
    };

    let test = break_unless(ctx, cond);
    ctx.alloc_expr_with_ptr(
        Expr::Loop {
            body: body_inner,
            step: Some(test),
            label: loop_label,
        },
        node,
    )
}

pub(super) fn lower_kt_assignment_stmt<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    let mut children = node.children();
    let target = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    let value = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    let compound = node
        .children_with_tokens()
        .filter_map(|it| it.into_token())
        .find_map(|t| kt_compound_assign_op(t.kind()));
    let expr = match compound {
        Some(op) => Expr::CompoundAssign { target, value, op },
        None => Expr::Assign { target, value },
    };
    ctx.alloc_expr_with_ptr(expr, node)
}

pub(super) fn lower_kt_if_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let mut children = node.children();
    let condition = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    // `if (cond);` has no then-body node — parse_control_body skips `;`.
    let then_branch = children
        .next()
        .map(|c| lower_stmt_or_block(ctx, &c))
        .unwrap_or_else(|| empty_block(ctx));
    let else_branch = children.next().map(|c| lower_stmt_or_block(ctx, &c));
    ctx.alloc_expr_with_ptr(
        Expr::If {
            condition,
            then_branch,
            else_branch,
        },
        node,
    )
}

pub(super) fn lower_kt_try_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let kt_try = KtTryExpr::cast(node.clone());
    let body = kt_try
        .as_ref()
        .and_then(|t| t.block())
        .map(|b| lower_kt_block(ctx, b.syntax()))
        .unwrap_or_else(|| ctx.absent_expr(node));

    let catches: Vec<CatchClause<'db>> = match kt_try.as_ref() {
        Some(t) => t
            .catch_clauses()
            .map(|cc| lower_kt_catch_clause(ctx, cc.syntax()))
            .collect(),
        None => Vec::new(),
    };

    let finally = kt_try
        .as_ref()
        .and_then(|t| t.finally_clause())
        .and_then(|f| f.block())
        .map(|b| lower_kt_block(ctx, b.syntax()));

    ctx.alloc_expr_with_ptr(
        Expr::Try {
            body,
            catches: catches.into_boxed_slice(),
            finally,
            resource: None,
        },
        node,
    )
}

fn lower_kt_catch_clause<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> CatchClause<'db> {
    ctx.push_scope(crate::scopes::ScopeKind::Catch);
    // The parameter is in a list of its own, `(e: Exception)`.
    let param = child_node(node, SyntaxKind::KT_PARAM_LIST)
        .and_then(|list| child_node(&list, SyntaxKind::KT_PARAM));
    let name = param
        .as_ref()
        .and_then(node_ident_text)
        .unwrap_or_else(|| SmolStr::new_inline("_"));
    let exception_types: Box<[TypeRef]> = param
        .iter()
        .flat_map(|param| param.children())
        .filter(|c| is_kt_type(c.kind()))
        .map(|t| kt_type_ref(&t))
        .collect::<Vec<_>>()
        .into_boxed_slice();

    let binding = ctx.alloc_binding(
        Binding {
            name,
            is_mutable: false,
            annotations: Box::new([]),
        },
        Some(ptr_of(param.as_ref().unwrap_or(node))),
        param.as_ref().and_then(node_ident_range),
    );
    let body = KtCatchClause::cast(node.clone())
        .and_then(|c| c.block())
        .map(|b| lower_kt_block(ctx, b.syntax()))
        .unwrap_or_else(|| {
            // Incomplete catch with no body block; recover as an empty block rather
            // than Missing so the CST ERROR (if present) does not float to @None.
            ctx.alloc_expr_with_ptr(
                Expr::Block {
                    stmts: Box::new([]),
                    tail: None,
                    label: None,
                },
                node,
            )
        });
    ctx.pop_scope();

    CatchClause {
        binding,
        exception_types,
        body,
    }
}

pub(super) fn lower_stmt_or_block<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    if node.kind() == SyntaxKind::KT_BLOCK {
        lower_kt_block(ctx, node)
    } else {
        lower_stmt_or_expr(ctx, node)
    }
}
