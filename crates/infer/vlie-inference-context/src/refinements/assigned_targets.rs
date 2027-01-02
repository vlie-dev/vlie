// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The places an expression tree assigns, whose facts a repetition or an
//! exceptional exit ends.

use rustc_hash::FxHashSet;
use vlie_hir_queries::{Expr, ExprId, HirNode, each_child};
use vlie_inference_flow_facts::NarrowTarget;

use super::writes::{unwrapped_target, written_target};
use crate::context::InferenceContext;
use crate::walk_query_hooks::resolve_narrow_target;

/// Collect writes that can invalidate earlier facts in a guard or loop.
pub fn collect_assigned_targets<'db>(
    ctx: &InferenceContext<'db>,
    root: ExprId<'db>,
) -> FxHashSet<NarrowTarget<'db>> {
    collect_targets(ctx, root, written_target)
}

/// FIR's repeatable-scope assignment analysis tracks effectively local
/// declarations, excluding operator assignments (KT-57563). Property
/// writes invalidate their facts at the write, not before the loop.
pub fn collect_loop_assigned_targets<'db>(
    ctx: &InferenceContext<'db>,
    root: ExprId<'db>,
) -> FxHashSet<NarrowTarget<'db>> {
    let mut targets = collect_targets(ctx, root, |expr| match expr {
        Expr::Assign { target, .. } => Some(*target),
        _ => None,
    });
    targets.retain(|target| match target {
        NarrowTarget::Local(binding) => !ctx.bwsm.body.constructor_properties.contains(binding),
        NarrowTarget::Captured { owner, binding } => {
            !vlie_hir_queries::function_body(ctx.db, *owner)
                .body
                .constructor_properties
                .contains(binding)
        }
        _ => false,
    });
    targets
}

fn collect_targets<'db>(
    ctx: &InferenceContext<'db>,
    root: ExprId<'db>,
    written: impl Fn(&Expr<'db>) -> Option<ExprId<'db>>,
) -> FxHashSet<NarrowTarget<'db>> {
    let body = &ctx.bwsm.body;
    let mut assigned = FxHashSet::default();
    let mut pending = vec![HirNode::Expr(root)];
    let mut seen = FxHashSet::default();
    while let Some(node) = pending.pop() {
        if !seen.insert(node) {
            continue;
        }
        if let HirNode::Expr(id) = node
            && let Some(target) = written(&body.exprs[id])
            && let Some(key) = resolve_narrow_target(ctx, unwrapped_target(body, target))
        {
            assigned.insert(key);
        }
        each_child(body, node, |child| pending.push(child));
    }
    assigned
}
