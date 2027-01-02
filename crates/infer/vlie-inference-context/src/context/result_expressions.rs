// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The expressions of a body that are results: of a lambda, of a branching
//! expression, or an operand that shares its enclosing expression's target.

use rustc_hash::FxHashSet;
use vlie_hir_queries::{BodyWithSourceMap, ExprId};

/// Conditional operands and switch results share their enclosing invocation
/// or lambda result context (JLS 15.25.3, 15.28.1). Keep nested calls open
/// until the target is available, even across a mixture of the two forms.
pub(super) fn add_poly_operands<'db>(
    body: &vlie_hir_queries::Body<'db>,
    kotlin: bool,
    exprs: &mut FxHashSet<ExprId<'db>>,
) {
    let mut stack: Vec<_> = exprs.iter().copied().collect();
    while let Some(e) = stack.pop() {
        let mut add = |arm| {
            if exprs.insert(arm) {
                stack.push(arm);
            }
        };
        match &body.exprs[e] {
            vlie_hir_queries::Expr::If {
                then_branch,
                else_branch: Some(other),
                ..
            } => {
                add(*then_branch);
                add(*other);
            }
            vlie_hir_queries::Expr::Match { arms, .. } if kotlin => {
                for arm in arms {
                    add(arm.body);
                }
            }
            vlie_hir_queries::Expr::Match {
                arms,
                is_expression: true,
                ..
            } => {
                for result in switch_results(body, arms) {
                    add(result);
                }
            }
            vlie_hir_queries::Expr::Try { body, catches, .. } if kotlin => {
                add(*body);
                for catch in catches {
                    add(catch.body);
                }
            }
            vlie_hir_queries::Expr::Elvis { expr, fallback } if kotlin => {
                add(*expr);
                add(*fallback);
            }
            vlie_hir_queries::Expr::Block { tail: Some(t), .. } if kotlin => {
                add(*t);
            }
            vlie_hir_queries::Expr::Annotated { expr, .. } if kotlin => {
                add(*expr);
            }
            _ => {}
        }
    }
}

/// The result expressions of a switch expression's `arms` (JLS 15.28.1):
/// each arm's expression, and the value of each `yield` its block holds, out
/// of a nested switch expression, lambda or class body. An arm that throws
/// gives none.
pub fn switch_results<'db>(
    body: &vlie_hir_queries::Body<'db>,
    arms: &[vlie_hir_queries::MatchArm<'db>],
) -> Vec<ExprId<'db>> {
    use vlie_hir_queries::{Expr, HirNode, each_child};
    let mut results = Vec::new();
    for arm in arms {
        match &body.exprs[arm.body] {
            Expr::Throw(_) => {}
            Expr::Yield { value } => results.push(*value),
            Expr::Block { .. } => {
                let mut work = vec![HirNode::Expr(arm.body)];
                while let Some(node) = work.pop() {
                    if let HirNode::Expr(e) = node {
                        match &body.exprs[e] {
                            Expr::Yield { value } => {
                                results.push(*value);
                                continue;
                            }
                            Expr::Lambda { .. }
                            | Expr::NewAnonymous { .. }
                            | Expr::Match {
                                is_expression: true,
                                ..
                            } => continue,
                            _ => {}
                        }
                    }
                    each_child(body, node, |c| work.push(c));
                }
            }
            _ => results.push(arm.body),
        }
    }
    results
}

/// A written Kotlin block, distinguished from synthetic blocks that lower
/// value expressions such as `when (val x = e) { ... }`.
fn is_written_kotlin_block<'db>(bwsm: &BodyWithSourceMap<'db>, body: ExprId<'db>) -> bool {
    bwsm.source_map
        .expr_source(body)
        .and_then(|p| p.as_ref())
        .is_some_and(|ptr| ptr.kind() == vlie_syntax_kind::SyntaxKind::KT_BLOCK)
}

/// The result expressions of every lambda in the body, excluding returns
/// belonging to nested lambdas.
pub(super) fn lambda_result_expressions<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    kotlin: bool,
) -> FxHashSet<ExprId<'db>> {
    use vlie_hir_queries::{Expr, HirNode, each_child};
    let body = &bwsm.body;
    let mut results = FxHashSet::default();
    for (lambda, e) in body.exprs.iter() {
        let Expr::Lambda {
            body: lambda_body, ..
        } = e
        else {
            continue;
        };
        if !matches!(body.exprs[*lambda_body], Expr::Block { .. }) {
            results.insert(*lambda_body);
            continue;
        }
        if kotlin
            && !(bwsm.is_function_expression(lambda) && is_written_kotlin_block(bwsm, *lambda_body))
        {
            let mut tail = *lambda_body;
            while let Expr::Block {
                tail: Some(next), ..
            } = body.exprs[tail]
            {
                tail = next;
            }
            results.insert(tail);
        }
        let mut work = vec![HirNode::Expr(*lambda_body)];
        while let Some(node) = work.pop() {
            if let HirNode::Expr(e) = node {
                match &body.exprs[e] {
                    Expr::Lambda { .. } => continue,
                    Expr::Return { value: Some(v), .. } => {
                        results.insert(*v);
                    }
                    _ => {}
                }
            }
            each_child(body, node, |c| work.push(c));
        }
    }
    results
}

/// Every expression of `body` whose value a Kotlin branching expression can
/// have: the last expression of a block, and the block itself.
pub(super) fn branch_result_expressions<'db>(
    body: &vlie_hir_queries::Body<'db>,
) -> FxHashSet<ExprId<'db>> {
    use vlie_hir_queries::Expr;
    let mut results = FxHashSet::default();
    let mut work: Vec<ExprId<'db>> = Vec::new();
    for (_, e) in body.exprs.iter() {
        match e {
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => work.extend([*then_branch, *else_branch]),
            Expr::Match { arms, .. } => work.extend(arms.iter().map(|arm| arm.body)),
            Expr::Elvis { expr, fallback } => work.extend([*expr, *fallback]),
            Expr::Try { body, catches, .. } => {
                work.push(*body);
                work.extend(catches.iter().map(|catch| catch.body));
            }
            _ => {}
        }
    }
    while let Some(result) = work.pop() {
        results.insert(result);
        if let Expr::Block {
            tail: Some(inner), ..
        }
        | Expr::Annotated { expr: inner, .. } = &body.exprs[result]
        {
            work.push(*inner);
        }
    }
    results
}

/// A transparent wrapper carries the completion state of its result.
pub fn branch_result_is_postponed<'db>(
    body: &vlie_hir_queries::Body<'db>,
    postponed: &FxHashSet<ExprId<'db>>,
    mut expr: ExprId<'db>,
) -> bool {
    use vlie_hir_queries::Expr;
    loop {
        match body.exprs[expr] {
            Expr::Block {
                tail: Some(inner), ..
            }
            | Expr::Annotated { expr: inner, .. } => expr = inner,
            _ => return postponed.contains(&expr),
        }
    }
}
