// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Normal completion of loops in the forward inference walk.

use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use vlie_hir_queries::{Body, Expr, ExprId, HirNode, LiteralKind, UnaryOp, each_child};

use vlie_inference_context::context::InferenceContext;
use vlie_inference_flow_facts::LoopJump;
use vlie_type_model::InferTy;

/// A conditional loop has a synthetic break. An explicit break exits the
/// innermost loop or Java switch statement unless it names a label.
pub fn can_exit<'db>(ctx: &InferenceContext<'db>, id: ExprId<'db>) -> bool {
    let body = &ctx.bwsm.body;
    let mut pending = Vec::new();
    each_child(body, HirNode::Expr(id), |child| pending.push(child));
    let mut seen = FxHashSet::default();
    while let Some(node) = pending.pop() {
        if !seen.insert(node) {
            continue;
        }
        if let HirNode::Expr(expr) = node {
            match &body.exprs[expr] {
                Expr::Lambda { .. } if !ctx.inline_loop_lambdas.contains(&expr) => continue,
                Expr::Break { .. } if ctx.refinements.jump_owner(expr) == Some(id) => return true,
                Expr::If { condition, .. }
                    if body.loop_condition_tests.contains(&expr)
                        && constant_true_test(body, *condition) =>
                {
                    continue;
                }
                _ => {}
            }
        }
        each_child(body, node, |child| pending.push(child));
    }
    false
}

/// In the lowered `if (!condition) break`, a literal true disables the exit.
pub fn constant_true_test<'db>(body: &Body<'db>, test: ExprId<'db>) -> bool {
    matches!(body.exprs[test], Expr::UnaryOp { op: UnaryOp::Not, expr }
        if matches!(&body.exprs[expr], Expr::Literal(lit) if matches!(lit.kind, LiteralKind::Bool(true))))
}

/// Register direct lambda arguments before typing their bodies. Do not decide
/// transparency from a candidate that may lose overload selection.
fn register_lambda_args<'db>(ctx: &mut InferenceContext<'db>, args: &[ExprId<'db>]) {
    if ctx.refinements.has_active_loop() {
        for &arg in args {
            if let Some(lambda) = vlie_hir_model::unwrap_annotated_lambda(&ctx.bwsm.body, arg) {
                ctx.loop_lambda_args.insert(lambda);
            }
        }
    }
}

/// The selected call's parameters decide whether its lambda jumps can reach
/// an outer loop. This is the same rule the flow diagnostics apply.
pub fn resolve_lambda_args<'db>(ctx: &mut InferenceContext<'db>, call: ExprId<'db>) {
    let hir = std::sync::Arc::clone(&ctx.bwsm);
    let Expr::Call { args, .. } = &hir.body.exprs[call] else {
        return;
    };
    if !args.iter().any(|&arg| {
        vlie_hir_model::unwrap_annotated_lambda(&hir.body, arg)
            .is_some_and(|lambda| ctx.loop_lambda_args.contains(&lambda))
    }) || !vlie_salsa::resolve_target_versions(ctx.db, ctx.file)
        .kotlin_feature_enabled("BreakContinueInInlineLambdas")
    {
        return;
    }
    let selected = ctx
        .in_progress
        .call_resolutions
        .get(call)
        .copied()
        .flatten()
        .map(|(owner, index)| {
            vlie_type_relations::inline_argument::InlineCallee::Function(owner, index)
        })
        .or_else(|| {
            ctx.in_progress
                .constructor_resolutions
                .get(&call)
                .copied()
                .map(|(owner, index)| {
                    vlie_type_relations::inline_argument::InlineCallee::Constructor(owner, index)
                })
        });
    for (index, &arg) in args.iter().enumerate() {
        let Some(lambda) = vlie_hir_model::unwrap_annotated_lambda(&hir.body, arg) else {
            continue;
        };
        if ctx.bwsm.is_function_expression(lambda) {
            continue;
        }
        let transparent = vlie_type_relations::inline_argument::inline_argument_is_transparent(
            ctx.db,
            ctx.file,
            &hir,
            call,
            index,
            selected,
            |expr| match ctx.expr_ty(expr) {
                vlie_type_model::InferTy::Resolved(ty) => Some(ty),
                _ => None,
            },
        )
        .unwrap_or(false);
        if transparent {
            ctx.inline_loop_lambdas.insert(lambda);
        } else {
            ctx.inline_loop_lambdas.remove(&lambda);
        }
    }
}

/// Record a jump only when its label resolved (or it has no written label).
/// A lambda literal supplied as a call argument can cross its callable
/// boundary; the resolved call decides that when the target joins its exits.
///
/// # Panics
///
/// Panics if an active target loop has an enclosing callable depth greater
/// than the current callable stack, contrary to the walk's nesting invariant.
pub fn record_jump<'db>(ctx: &mut InferenceContext<'db>, expr: ExprId<'db>, jump: LoopJump) {
    if ctx.bwsm.source_map.unresolved_jump_label(&expr).is_some() {
        return;
    }
    let Some((target, depth)) = ctx.refinements.loop_target(expr) else {
        return;
    };
    // The target loop is active, so its enclosing callable frames are
    // still on the stack. Only frames entered inside the loop are crossed.
    let frames = &ctx.lambda_return_frames[depth..];
    let mut crossed = SmallVec::new();
    for frame in frames {
        if !matches!(
            frame.scope,
            vlie_hir_queries::ReturnScope::KotlinLambda { .. }
        ) || !ctx.loop_lambda_args.contains(&frame.lambda)
        {
            return;
        }
        crossed.push(frame.lambda);
    }
    ctx.refinements
        .record_loop_jump(target, expr, crossed, jump);
}

/// Register lambda arguments for loop analysis and inline contracts before
/// the Kotlin candidate attributes any of their bodies.
pub fn register_kotlin_lambda_args<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    args: &[ExprId<'db>],
    receiver_ty: Option<&InferTy<'db>>,
) {
    register_lambda_args(ctx, args);
    vlie_inference_contract_attribution_kotlin::contracts::record_in_place_lambda_args(
        ctx,
        expr_id,
        receiver_ty,
    );
    vlie_inference_contract_attribution_kotlin::contracts::complete_lambda_classification(
        ctx, args,
    );
}
