// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a condition, a cast or a non-null value proves about the places it
//! reads.

use rustc_hash::FxHashSet;
use vlie_hir_queries::{Expr, ExprId};
use vlie_type_model::{InferTy, Type};

use vlie_inference_context::context::InferenceContext;
use vlie_inference_contract_attribution_kotlin::narrow_places::resolve_fact_target;
use vlie_inference_flow_facts::{NarrowTarget, Narrowing, NarrowingVec, place_read};

use vlie_inference_flow_facts::excludes_null;

/// The facts that hold once `expr` gave a non-null value: the place it names
/// isn't null, the selector of a safe call ran, the operand of a safe cast
/// `v as? T` gave a `T` (which proves the operand's own facts too), and any
/// `returnsNotNull() implies` contract recorded on a call (or safe call) holds.
/// The cast target refines only the place its operand reads. A cast of
/// another cast result proves that result non-null.
pub fn non_null_facts<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> NarrowingVec<'db> {
    let body = &ctx.bwsm.body;
    let mut facts = Vec::new();
    let mut value = expr;
    loop {
        if let Some(contract) = ctx.call_contract_narrowings.get(&value) {
            facts.extend(contract.on_not_null.iter().cloned());
        }
        if let Some(target) = resolve_fact_target::<Walk>(ctx, value) {
            facts.push((target.clone(), Narrowing::NotNull));
            collect_local_not_null_implications(ctx, target, &mut facts);
            return facts;
        }
        match &body.exprs[value] {
            Expr::SafeCall { call, .. } => {
                facts.extend(ctx.refinements.non_null_result(value));
                if let Some(contract) = ctx.call_contract_narrowings.get(call) {
                    facts.extend(contract.on_not_null.iter().cloned());
                }
                return facts;
            }
            Expr::Cast {
                expr: operand,
                safe: true,
                ..
            } => {
                if let InferTy::Resolved(cast_ty) = ctx.expr_ty(value)
                    && !vlie_inference_constraints::contains_unresolved_type(ctx.db, cast_ty)
                    && let Some(target) =
                        resolve_fact_target::<Walk>(ctx, place_read(body, *operand))
                {
                    let narrowed = vlie_type_hierarchy::kotlin_nullability::non_null(
                        ctx.db, ctx.view, cast_ty,
                    );
                    facts.push((target, Narrowing::IsType(narrowed)));
                }
                value = *operand;
            }
            _ => return facts,
        }
    }
}

/// Facts on a diverging Elvis continuation. Kotlin also keeps the fact
/// from a safe cast of the source receiver if a selector writes that
/// receiver, as in `UnresolvedReference_safe_cast_elvis_write.kt`. The chain's recorded
/// end facts still describe its other places. Follow only the original
/// source for this additional fact, without replaying intermediate
/// selectors' facts.
pub fn elvis_non_null_facts<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> NarrowingVec<'db> {
    let mut facts = non_null_facts::<Walk>(ctx, expr);
    let body = &ctx.bwsm.body;
    let mut source = expr;
    let mut through_safe_call = false;
    loop {
        match &body.exprs[source] {
            Expr::SafeCall { receiver, .. } => {
                through_safe_call = true;
                source = *receiver;
            }
            Expr::Cast {
                expr: operand,
                safe: true,
                ..
            } if matches!(
                body.exprs[*operand],
                Expr::SafeCall { .. } | Expr::Cast { safe: true, .. }
            ) =>
            {
                source = *operand;
            }
            _ => break,
        }
    }
    if through_safe_call && matches!(body.exprs[source], Expr::Cast { safe: true, .. }) {
        for fact in non_null_facts::<Walk>(ctx, source) {
            if !facts.contains(&fact) {
                facts.push(fact);
            }
        }
    }
    facts
}

/// The facts that hold once `expr` gave a value of type `ty`, as a type test
/// or a cast proves it: the place is a `ty`, and where `ty` has no null,
/// those of [`non_null_facts`] that this doesn't imply.
pub fn type_facts<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    ty: Type<'db>,
) -> NarrowingVec<'db> {
    let is_type = |place| {
        resolve_fact_target::<Walk>(ctx, place).map(|target| (target, Narrowing::IsType(ty)))
    };
    if let Some(fact) = is_type(expr) {
        let target = fact.0.clone();
        let mut facts = vec![fact];
        let non_null = excludes_null(ctx.db, ctx.view, ty);
        if non_null {
            collect_local_not_null_implications(ctx, target, &mut facts);
        }
        if non_null && let Some(contract) = ctx.call_contract_narrowings.get(&expr) {
            facts.extend(contract.on_not_null.iter().cloned());
        }
        return facts;
    }
    let mut facts = if excludes_null(ctx.db, ctx.view, ty) {
        non_null_facts::<Walk>(ctx, expr)
    } else {
        Vec::new()
    };
    facts.extend(is_type(place_read(&ctx.bwsm.body, expr)));
    facts
}

/// Collect transitive `on_not_null` implications stored on `binding` using a
/// bounded worklist so chained local aliases and safe-call locals propagate
/// without recursion (`REQ-9889`).
fn collect_local_not_null_implications<'db>(
    ctx: &InferenceContext<'db>,
    target: NarrowTarget<'db>,
    out: &mut NarrowingVec<'db>,
) {
    let mut worklist = vec![target];
    let mut visited = FxHashSet::default();
    while let Some(current) = worklist.pop() {
        if !visited.insert(current.clone()) {
            continue;
        }
        let Some(imp) = ctx.refinements.implications_for(&current) else {
            continue;
        };
        for fact in &imp.on_not_null {
            if !out.contains(fact) {
                out.push(fact.clone());
            }
            let (next, narrowing) = fact;
            if (matches!(narrowing, Narrowing::NotNull)
                || matches!(narrowing, Narrowing::IsType(ty) if excludes_null(ctx.db, ctx.view, *ty)))
                && !visited.contains(next)
            {
                worklist.push(next.clone());
            }
        }
    }
}
