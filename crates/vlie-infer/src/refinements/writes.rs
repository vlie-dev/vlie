// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_hir::{
    BindingId, Body, BodyScopes, Expr, ExprId, HirNode, ScopeIdx, ScopeKind, WalkStep, each_child,
    walk_body,
};

use crate::context::InferenceContext;
use crate::walk::resolve_narrow_target;

use super::{NarrowTarget, resolve_local};

/// K17005/K17006: local `var` bindings that are captured and reassigned by a
/// nested closure (a Kotlin lambda literal or local function — both lower to
/// `Expr::Lambda`, see `lower_kt_local_fun`).
///
/// A capture makes the binding globally unstable for smart-cast narrowing: the
/// closure could run between the guard and any later read, anywhere in the
/// binding's scope, so the compiler cannot trust a narrowing established before
/// (or even after) the closure was defined. Computed once per body, up front —
/// same shape as `InferenceContext::safe_call_inner`.
///
/// A binding is captured when some assignment to it (`=`, compound-assign,
/// `++`/`--`) occurs while the walk is inside a `Lambda` scope that the binding
/// itself was not declared in — i.e. the binding's declaring scope is a strict
/// ancestor of the innermost enclosing lambda's own scope. A `var` declared
/// *inside* a lambda and mutated within that same lambda (or a nested one) is
/// not captured — it is the lambda's own local, with its own smart-cast concerns
/// scoped to that lambda's own body.
pub(crate) fn compute_captured_mutated_locals<'db>(
    body: &Body<'db>,
    scopes: &BodyScopes<'db>,
) -> FxHashSet<BindingId<'db>> {
    let mut decl_scope: FxHashMap<BindingId<'db>, ScopeIdx<'db>> = FxHashMap::default();
    for (idx, data) in scopes.scopes.iter() {
        for &b in &data.bindings {
            decl_scope.insert(b, idx);
        }
    }

    let mut captured = FxHashSet::default();
    let mut lambda_scopes = Vec::new();
    walk_body(body, |step| match step {
        WalkStep::Enter(HirNode::Expr(id)) => {
            let expr = &body.exprs[id];
            if let Expr::Lambda { body, .. } = expr {
                lambda_scopes.push(lambda_boundary_scope(*body, scopes));
            } else if let Some(target) = written_target(expr)
                && let Some(&Some(boundary)) = lambda_scopes.last()
            {
                mark_if_captured(target, body, scopes, &decl_scope, boundary, &mut captured);
            }
        }
        WalkStep::Exit(HirNode::Expr(id)) if matches!(body.exprs[id], Expr::Lambda { .. }) => {
            lambda_scopes.pop();
        }
        _ => {}
    });
    captured
}

/// The `ScopeKind::Lambda` scope that owns `lambda_body`'s bindings (its
/// parameters and any top-level `val`/`var` in its body), found by walking up
/// from the body's own scope — which may be a nested `Block` scope — to the
/// first `Lambda`-kind ancestor.
fn lambda_boundary_scope<'db>(
    lambda_body: ExprId<'db>,
    scopes: &BodyScopes<'db>,
) -> Option<ScopeIdx<'db>> {
    let mut scope = *scopes.expr_scopes.get(&lambda_body)?;
    loop {
        if scopes.scopes[scope].kind == ScopeKind::Lambda {
            return Some(scope);
        }
        scope = scopes.scopes[scope].parent?;
    }
}

/// Whether `ancestor` is a strict ancestor of `scope` in the scope tree.
fn is_strict_ancestor<'db>(
    scopes: &BodyScopes<'db>,
    ancestor: ScopeIdx<'db>,
    scope: ScopeIdx<'db>,
) -> bool {
    let mut cur = scopes.scopes[scope].parent;
    while let Some(s) = cur {
        if s == ancestor {
            return true;
        }
        cur = scopes.scopes[s].parent;
    }
    false
}

/// Mark a mutable local declared outside the innermost lambda as captured.
fn mark_if_captured<'db>(
    target: ExprId<'db>,
    body: &Body<'db>,
    scopes: &BodyScopes<'db>,
    decl_scope: &FxHashMap<BindingId<'db>, ScopeIdx<'db>>,
    innermost: ScopeIdx<'db>,
    captured: &mut FxHashSet<BindingId<'db>>,
) {
    let Some(binding) = resolve_local(target, body, scopes) else {
        return;
    };
    if !body.bindings[binding].is_mutable {
        return;
    }
    let Some(&owner_scope) = decl_scope.get(&binding) else {
        return;
    };
    if is_strict_ancestor(scopes, owner_scope, innermost) {
        captured.insert(binding);
    }
}

fn written_target<'db>(expr: &Expr<'db>) -> Option<ExprId<'db>> {
    match expr {
        Expr::Assign { target, .. }
        | Expr::CompoundAssign { target, .. }
        | Expr::PreIncrement { target }
        | Expr::PreDecrement { target }
        | Expr::PostIncrement { target }
        | Expr::PostDecrement { target } => Some(*target),
        _ => None,
    }
}

/// Collect writes that can invalidate earlier facts in a guard or loop.
pub(crate) fn collect_assigned_targets<'db>(
    ctx: &InferenceContext<'db>,
    root: ExprId<'db>,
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
            && let Some(target) = written_target(&body.exprs[id])
            && let Some(key) = resolve_narrow_target(ctx, target)
        {
            assigned.insert(key);
        }
        each_child(body, node, |child| pending.push(child));
    }
    assigned
}
