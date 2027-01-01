// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Read retained partially completed call and branch facts.

use vlie_hir_queries::{Expr, ExprId};
use vlie_type_model::{InferTy, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// A Kotlin block's final value expression, following nested block tails.
pub fn lambda_tail<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    mut body: ExprId<'db>,
) -> ExprId<'db> {
    while let Expr::Block {
        tail: Some(next), ..
    } = ctx.bwsm.body.exprs[body]
    {
        body = next;
    }
    body
}

/// Collect the leaf value expressions of a Kotlin branching expression (`if`,
/// `when`, `try`, `?:`, blocks) together with whether each leaf sits on the
/// nullable left-hand side of an Elvis (`?:`) operator, regardless of whether
/// any leaf still remains in `ctx.nested_calls`. Returns `None` when `expr` is
/// not a branching expression.
pub fn collect_branch_leaves<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<Vec<(ExprId<'db>, bool)>> {
    if vlie_inference_context::utils::is_java(ctx) {
        return None;
    }
    let is_branch = |e: ExprId<'db>| {
        matches!(
            ctx.bwsm.body.exprs[e],
            Expr::If {
                else_branch: Some(_),
                ..
            } | Expr::Match { .. }
                | Expr::Try { .. }
                | Expr::Elvis { .. }
                | Expr::Block { tail: Some(_), .. }
                | Expr::Annotated { .. }
        )
    };
    if !is_branch(expr) {
        return None;
    }
    let mut leaves = Vec::new();
    let mut stack = vec![(expr, false)];
    let mut visited = rustc_hash::FxHashSet::default();
    while let Some((cur, nullable)) = stack.pop() {
        if !visited.insert(cur) {
            continue;
        }
        match &ctx.bwsm.body.exprs[cur] {
            Expr::If {
                then_branch,
                else_branch: Some(other),
                ..
            } => {
                stack.push((*other, nullable));
                stack.push((*then_branch, nullable));
            }
            Expr::Match { arms, .. } => {
                for arm in arms.iter().rev() {
                    stack.push((arm.body, nullable));
                }
            }
            Expr::Try { body, catches, .. } => {
                for catch in catches.iter().rev() {
                    stack.push((catch.body, nullable));
                }
                stack.push((*body, nullable));
            }
            Expr::Elvis { expr, fallback } => {
                stack.push((*fallback, nullable));
                stack.push((*expr, true));
            }
            Expr::Block { tail: Some(t), .. } => {
                stack.push((*t, nullable));
            }
            Expr::Annotated { expr: inner, .. } => {
                stack.push((*inner, nullable));
            }
            _ => {
                leaves.push((cur, nullable));
            }
        }
    }
    (!leaves.is_empty()).then_some(leaves)
}

/// Collect the leaf value expressions of a Kotlin branching expression (`if`,
/// `when`, `try`, `?:`, blocks) when at least one leaf still holds a partially
/// completed nested call in `ctx.nested_calls`.
pub fn branch_results<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<Vec<(ExprId<'db>, bool)>> {
    if ctx.nested_calls.is_empty() || ctx.nested_calls.contains_key(&expr) {
        return None;
    }
    let leaves = collect_branch_leaves(ctx, expr)?;
    leaves
        .iter()
        .any(|(leaf, _)| ctx.nested_calls.contains_key(leaf))
        .then_some(leaves)
}

/// Whether `expr` is a Kotlin branching expression holding at least one
/// partially completed nested call in `ctx.nested_calls`.
pub fn has_nested_branch_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> bool {
    branch_results::<Walk>(ctx, expr).is_some()
}

/// The attributed portion of an argument that joins the enclosing candidate's
/// bound set. Each local lambda result contributes its invocation problem or
/// its own type, preserving the call's result constraints before a LUB forms.
pub fn joint_argument<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
    formal: Type<'db>,
) -> Option<vlie_inference_context::state::JoinedKind<'db>> {
    use vlie_inference_context::state::{BranchResult, JoinedKind, JoinedLambda, LambdaResult};
    if let Some(call) = ctx.nested_calls.get(&arg) {
        return Some(JoinedKind::Call(Box::new(call.clone())));
    }
    if let Some(leaves) = branch_results::<Walk>(ctx, arg) {
        let branches = leaves
            .into_iter()
            .map(|(leaf, nullable_target)| {
                let value = match ctx.nested_calls.get(&leaf) {
                    Some(call) => LambdaResult::Call(Box::new(call.clone())),
                    None => LambdaResult::Type(
                        vlie_inference_receiver_lookup::overload_inputs::arg_type(
                            ctx,
                            &ctx.expr_ty(leaf),
                        ),
                    ),
                };
                BranchResult {
                    value,
                    nullable_target,
                }
            })
            .collect();
        return Some(JoinedKind::Branches(branches));
    }
    let values = ctx.kotlin_joined_lambda_results.get(&arg)?;
    vlie_inference_expression_disambiguation::qualified_call_candidates::callback_return_type(
        ctx, formal,
    )?;
    let results = values
        .iter()
        .map(|value| match value {
            Some(value) => {
                if let Some(call) = ctx.nested_calls.get(value) {
                    LambdaResult::Call(Box::new(call.clone()))
                } else if let Some(leaves) = branch_results::<Walk>(ctx, *value) {
                    let branches: Box<[BranchResult<'db>]> = leaves
                        .into_iter()
                        .map(|(leaf, nullable_target)| {
                            let val = match ctx.nested_calls.get(&leaf) {
                                Some(call) => LambdaResult::Call(Box::new(call.clone())),
                                None => LambdaResult::Type(
                                    vlie_inference_receiver_lookup::overload_inputs::arg_type(
                                        ctx,
                                        &ctx.expr_ty(leaf),
                                    ),
                                ),
                            };
                            BranchResult {
                                value: val,
                                nullable_target,
                            }
                        })
                        .collect();
                    LambdaResult::Branches(branches)
                } else {
                    LambdaResult::Type(vlie_inference_receiver_lookup::overload_inputs::arg_type(
                        ctx,
                        &ctx.expr_ty(*value),
                    ))
                }
            }
            None => LambdaResult::Type(ctx.unit_type()),
        })
        .collect();
    let params = match &ctx.bwsm.body.exprs[arg] {
        Expr::Lambda {
            params,
            param_types,
            ..
        } if !params.is_empty()
            && params.len() == param_types.len()
            && param_types
                .iter()
                .any(|ty| ty.as_ref().is_some_and(|ty| !ty.is_var())) =>
        {
            match ctx.expr_ty(arg) {
                InferTy::Resolved(ty) => match ty.kind(ctx.db) {
                    TypeKind::Function {
                        params: fn_params, ..
                    } if fn_params.len() == param_types.len() => Some(
                        fn_params
                            .iter()
                            .zip(param_types.iter())
                            .map(|(&p, written)| {
                                if written.as_ref().is_some_and(|ty| !ty.is_var()) {
                                    p
                                } else {
                                    Type::new_error(ctx.db)
                                }
                            })
                            .collect(),
                    ),
                    _ => None,
                },
                _ => None,
            }
        }
        _ => None,
    };
    Some(JoinedKind::Lambda(JoinedLambda { params, results }))
}

/// Whether a result of `lambda` is a call left incomplete for the enclosing
/// call to complete ([`joint_argument`]).
pub fn has_incomplete_result<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
) -> bool {
    ctx.kotlin_joined_lambda_results
        .get(&lambda)
        .is_some_and(|results| {
            results
                .iter()
                .flatten()
                .any(|&result| is_incomplete_result::<Walk>(ctx, result))
        })
}

/// Whether the result `expr` of a lambda is an incomplete call or a branching
/// expression with one.
pub fn is_incomplete_result<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> bool {
    ctx.nested_calls.contains_key(&expr) || has_nested_branch_call::<Walk>(ctx, expr)
}
