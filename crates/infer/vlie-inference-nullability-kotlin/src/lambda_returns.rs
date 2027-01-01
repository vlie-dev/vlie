// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_context::context::InferenceContext;

/// Collect tail and labeled `return` value expressions of `lambda`'s body
/// without recursing into nested lambdas, ignoring non-local returns targeting
/// an outer callable. Children are pushed onto the work stack in reverse so
/// returned expressions stay in source order.
pub fn collect_lambda_returned_exprs<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
    root: ExprId<'db>,
    out: &mut Vec<ExprId<'db>>,
) {
    let bwsm = &ctx.bwsm;
    let body = &bwsm.body;
    let scope = bwsm.kotlin_return_scope(lambda, ctx.implicit_lambda_labels.get(&lambda));
    let mut stack = vec![(root, true)];
    while let Some((expr, is_tail)) = stack.pop() {
        match &body.exprs[expr] {
            Expr::Block { stmts, tail, .. } => {
                if let Some(t) = tail {
                    stack.push((*t, is_tail));
                }
                for &stmt_id in stmts.iter().rev() {
                    match &body.stmts[stmt_id] {
                        vlie_hir_queries::Stmt::Expr(e) => stack.push((*e, false)),
                        vlie_hir_queries::Stmt::Let {
                            initializer,
                            delegate,
                            ..
                        } => {
                            if let Some(d) = delegate {
                                stack.push((*d, false));
                            }
                            if let Some(init) = initializer {
                                stack.push((*init, false));
                            }
                        }
                    }
                }
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
            } => {
                if let Some(el) = else_branch {
                    stack.push((*el, is_tail));
                }
                stack.push((*then_branch, is_tail));
                stack.push((*condition, false));
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                for arm in arms.iter().rev() {
                    stack.push((arm.body, is_tail));
                    if let Some(guard) = arm.guard {
                        stack.push((guard, false));
                    }
                }
                stack.push((*scrutinee, false));
            }
            Expr::Try {
                body: try_body,
                catches,
                finally,
                ..
            } => {
                if is_tail {
                    out.push(expr);
                }
                if let Some(fin) = finally {
                    stack.push((*fin, false));
                }
                for catch in catches.iter().rev() {
                    stack.push((catch.body, false));
                }
                stack.push((*try_body, false));
            }
            Expr::Elvis {
                expr: lhs,
                fallback,
            } => {
                if is_tail {
                    out.push(expr);
                }
                stack.push((*fallback, false));
                stack.push((*lhs, false));
            }
            Expr::Loop {
                body: loop_body,
                step,
                ..
            } => {
                if let Some(s) = step {
                    stack.push((*s, false));
                }
                stack.push((*loop_body, false));
            }
            Expr::Annotated { expr: inner, .. } => {
                stack.push((*inner, is_tail));
            }
            Expr::Return { value: Some(v), .. } => {
                if bwsm.returned_scope(expr, std::iter::once(&scope)).is_some() {
                    out.push(*v);
                } else {
                    stack.push((*v, false));
                }
            }
            Expr::Lambda { .. } => {
                if is_tail {
                    out.push(expr);
                }
            }
            _ => {
                if is_tail {
                    out.push(expr);
                }
            }
        }
    }
}
