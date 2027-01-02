// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The expressions whose values a Kotlin function literal returns.

use vlie_hir_queries::{Expr, ExprId, HirNode, each_child, each_pat_expr};
use vlie_inference_context::context::InferenceContext;
use vlie_syntax_kind::SyntaxKind;

/// An expression whose value a function literal returns.
pub(crate) struct ReturnedExpr<'db> {
    pub(crate) expr: ExprId<'db>,
    /// Whether it is an `if`, a `when`, a `try` or an elvis operator, or what
    /// one of those gives: its type is that of the whole choice.
    pub(crate) is_choice: bool,
}

/// What becomes of the value of an expression in the literal's body.
#[derive(Copy, Clone, PartialEq, Eq)]
enum Use {
    /// The literal returns it without a `return`.
    Tail,
    /// It is what an `if` or a `when` in tail position gives.
    Branch,
    /// A `return` takes it out of the literal.
    Returned,
    /// Something else in the body uses it.
    Inner,
}

enum Step<'db> {
    Visit(HirNode<'db>, Use),
    /// The body of the innermost function literal has been visited.
    LeaveLiteral,
}

/// Collect the value expressions `lambda`, whose body is `root`, returns: the
/// one in tail position, or the branches of an `if` or a `when` there, and
/// those of each `return` that leaves the literal, wherever it is. A `fun`
/// with a block returns nothing by its end.
pub fn collect_lambda_returned_exprs<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
    root: ExprId<'db>,
    out: &mut Vec<ExprId<'db>>,
) {
    out.extend(
        returned_exprs(ctx, lambda, root)
            .into_iter()
            .map(|returned| returned.expr),
    );
}

/// [`collect_lambda_returned_exprs`], each expression before those in it, and
/// otherwise in source order.
pub(crate) fn returned_exprs<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
    root: ExprId<'db>,
) -> Vec<ReturnedExpr<'db>> {
    let body = &ctx.bwsm.body;
    let scope_of = |literal: ExprId<'db>| {
        (ctx.bwsm).kotlin_return_scope(literal, ctx.implicit_lambda_labels.get(&literal))
    };
    // `lambda` and the literals in it around the visited node.
    let mut scopes = vec![scope_of(lambda)];
    let mut out = Vec::new();
    // A `fun` with a block returns only what a `return` names.
    let is_block = (ctx.bwsm.source_map.expr_source(root))
        .and_then(Option::as_ref)
        .is_some_and(|source| source.kind() == SyntaxKind::KT_BLOCK);
    let root_use = if is_block && ctx.bwsm.is_function_expression(lambda) {
        Use::Inner
    } else {
        Use::Tail
    };
    let mut steps = vec![Step::Visit(HirNode::Expr(root), root_use)];
    while let Some(step) = steps.pop() {
        let Step::Visit(node, usage) = step else {
            scopes.pop();
            continue;
        };
        let children = steps.len();
        let mut visit = |node, usage| steps.push(Step::Visit(node, usage));
        let HirNode::Expr(expr) = node else {
            each_child(body, node, |child| visit(child, Use::Inner));
            steps[children..].reverse();
            continue;
        };
        let is_tail = matches!(usage, Use::Tail | Use::Branch);
        match &body.exprs[expr] {
            Expr::Block { stmts, tail, .. } => {
                for &stmt in stmts {
                    visit(HirNode::Stmt(stmt), Use::Inner);
                }
                if let Some(tail) = tail {
                    visit(HirNode::Expr(*tail), usage);
                }
            }
            Expr::Annotated { expr: inner, .. } => visit(HirNode::Expr(*inner), usage),
            Expr::If {
                condition,
                then_branch,
                else_branch,
            } if is_tail => {
                visit(HirNode::Expr(*condition), Use::Inner);
                visit(HirNode::Expr(*then_branch), Use::Branch);
                if let Some(else_branch) = else_branch {
                    visit(HirNode::Expr(*else_branch), Use::Branch);
                }
            }
            Expr::Match {
                scrutinee, arms, ..
            } if is_tail => {
                visit(HirNode::Expr(*scrutinee), Use::Inner);
                for arm in arms {
                    each_pat_expr(body, arm.pat, |expr| visit(HirNode::Expr(expr), Use::Inner));
                    if let Some(guard) = arm.guard {
                        visit(HirNode::Expr(guard), Use::Inner);
                    }
                    visit(HirNode::Expr(arm.body), Use::Branch);
                }
            }
            Expr::Return { value, .. } => {
                let usage = match ctx.bwsm.returned_scope(expr, scopes.iter()) {
                    Some(0) => Use::Returned,
                    _ => Use::Inner,
                };
                if let Some(value) = value {
                    visit(HirNode::Expr(*value), usage);
                }
            }
            other => {
                if usage != Use::Inner {
                    out.push(ReturnedExpr {
                        expr,
                        is_choice: usage == Use::Branch
                            || matches!(
                                other,
                                Expr::If { .. }
                                    | Expr::Match { .. }
                                    | Expr::Try { .. }
                                    | Expr::Elvis { .. }
                            ),
                    });
                }
                each_child(body, node, |child| visit(child, Use::Inner));
                if matches!(other, Expr::Lambda { .. }) {
                    scopes.push(scope_of(expr));
                    steps.push(Step::LeaveLiteral);
                }
            }
        }
        steps[children..].reverse();
    }
    out
}
