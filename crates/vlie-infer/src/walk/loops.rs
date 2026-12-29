// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Normal completion of loops in the forward inference walk.

use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use vlie_hir::{Body, Expr, ExprId, HirNode, LabelId, LiteralKind, UnaryOp, each_child};

use crate::context::{InferenceContext, LambdaReturnKind};
use crate::refinements::LoopJump;

/// A conditional loop has a synthetic break. An explicit break exits the
/// innermost loop or Java switch statement unless it names a label.
pub(super) fn can_exit<'db>(ctx: &InferenceContext<'db>, id: ExprId<'db>) -> bool {
    let java = super::flow::is_java(ctx);
    let body = &ctx.bwsm.body;
    let label = match body.exprs[id] {
        Expr::Loop { label, .. } => label,
        _ => None,
    };
    // Carry the nearest unlabeled break target with each pending subtree.
    // HIR labels are unique IDs, so a named jump needs no name lookup.
    let mut pending = Vec::new();
    each_child(body, HirNode::Expr(id), |child| pending.push((child, id)));
    let mut seen = FxHashSet::default();
    while let Some((node, mut nearest)) = pending.pop() {
        if !seen.insert((node, nearest)) {
            continue;
        }
        if let HirNode::Expr(expr) = node {
            match &body.exprs[expr] {
                Expr::Lambda { .. } if !ctx.inline_loop_lambdas.contains(&expr) => continue,
                Expr::Loop { .. } => nearest = expr,
                Expr::Match {
                    is_expression: false,
                    ..
                } if java => nearest = expr,
                Expr::Break { label: None, .. } if nearest == id => return true,
                Expr::Break {
                    label: Some(target),
                    ..
                } if label == Some(*target) => return true,
                Expr::If { condition, .. }
                    if body.loop_condition_tests.contains(&expr)
                        && constant_true_test(body, *condition) =>
                {
                    continue;
                }
                _ => {}
            }
        }
        each_child(body, node, |child| pending.push((child, nearest)));
    }
    false
}

/// In the lowered `if (!condition) break`, a literal true disables the exit.
pub(super) fn constant_true_test<'db>(body: &Body<'db>, test: ExprId<'db>) -> bool {
    matches!(body.exprs[test], Expr::UnaryOp { op: UnaryOp::Not, expr }
        if matches!(&body.exprs[expr], Expr::Literal(lit) if matches!(lit.kind, LiteralKind::Bool(true))))
}

/// Register direct lambda arguments before typing their bodies. Do not decide
/// transparency from a candidate that may lose overload selection.
pub(super) fn register_lambda_args<'db>(ctx: &mut InferenceContext<'db>, args: &[ExprId<'db>]) {
    if ctx.refinements.has_active_loop() {
        for &arg in args {
            if let Some(lambda) = super::contracts::unwrap_annotated_lambda(&ctx.bwsm.body, arg) {
                ctx.loop_lambda_args.insert(lambda);
            }
        }
    }
}

/// The selected call's parameters decide whether its lambda jumps can reach
/// an outer loop. This is the same rule the flow diagnostics apply.
pub(super) fn resolve_lambda_args<'db>(ctx: &mut InferenceContext<'db>, call: ExprId<'db>) {
    let hir = std::sync::Arc::clone(&ctx.bwsm);
    let Expr::Call { args, .. } = &hir.body.exprs[call] else {
        return;
    };
    if !args.iter().any(|&arg| {
        super::contracts::unwrap_annotated_lambda(&hir.body, arg)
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
        .map(|(owner, index)| crate::InlineCallee::Function(owner, index))
        .or_else(|| {
            ctx.in_progress
                .constructor_resolutions
                .get(&call)
                .copied()
                .map(|(owner, index)| crate::InlineCallee::Constructor(owner, index))
        });
    for (index, &arg) in args.iter().enumerate() {
        let Some(lambda) = super::contracts::unwrap_annotated_lambda(&hir.body, arg) else {
            continue;
        };
        if super::func::is_kotlin_local_function(ctx, lambda) {
            continue;
        }
        let transparent = crate::inline_argument_is_transparent(
            ctx.db,
            ctx.file,
            &hir,
            call,
            index,
            selected,
            |expr| match ctx.expr_ty(expr) {
                vlie_types::InferTy::Resolved(ty) => Some(ty),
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
pub(super) fn record_jump<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    label: Option<LabelId>,
    jump: LoopJump,
) {
    if ctx
        .bwsm
        .source_map
        .unresolved_jump_labels
        .contains_key(&expr)
    {
        return;
    }
    let Some((target, depth)) = ctx.refinements.loop_target(label) else {
        return;
    };
    let Some(frames) = ctx.lambda_return_frames.get(depth..) else {
        return;
    };
    let mut crossed = SmallVec::new();
    for frame in frames {
        if !matches!(frame.kind, LambdaReturnKind::KotlinLambda { .. })
            || !ctx.loop_lambda_args.contains(&frame.lambda)
        {
            return;
        }
        crossed.push(frame.lambda);
    }
    ctx.refinements
        .record_loop_jump(target, expr, crossed, jump);
}
