// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Normal completion of loops in the forward inference walk.

use rustc_hash::FxHashSet;
use vlie_hir::{Body, Expr, ExprId, HirNode, LiteralKind, UnaryOp, each_child};

use crate::context::InferenceContext;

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
                Expr::Lambda { .. } => continue,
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
fn constant_true_test<'db>(body: &Body<'db>, test: ExprId<'db>) -> bool {
    matches!(body.exprs[test], Expr::UnaryOp { op: UnaryOp::Not, expr }
        if matches!(&body.exprs[expr], Expr::Literal(lit) if matches!(lit.kind, LiteralKind::Bool(true))))
}
