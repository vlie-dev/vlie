// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The common supertype of the values a Kotlin branching expression can have
//! (SPC-0560).
//!
//! kotlinc infers a branching expression as one call that takes every branch,
//! so what one branch leaves open another one decides, whichever comes first:
//! `Pair(emptyList(), names)` beside `Pair(counts, emptyList())` is a
//! `Pair<List<Int>, List<String>>`. A branch whose type is an error has a
//! report of its own and constrains nothing (`ErrorTypeInArguments`), so the
//! others alone give the type: `if (b) missing else 1` is an `Int`.

use vlie_hir_queries::{Expr, ExprId};
use vlie_type_model::{InferTy, Type, TypeKind};

use vlie_inference_call_selection::branch_type_facts::{
    complete, is_nothing, is_unknown, of_types,
};
use vlie_inference_context::context::InferenceContext;

/// The type of an expression that has the value of one of `branches`.
pub fn of_branches<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    branches: impl IntoIterator<Item = ExprId<'db>>,
) -> InferTy<'db> {
    let mut types = Vec::new();
    let mut open = Vec::new();
    for branch in branches {
        open.push(branch);
        let ty = ctx.table.shallow_resolve(ctx.expr_ty(branch));
        if is_unknown(ctx, &ty) {
            // A branching expression has no type when its own branches are
            // lambdas with none in common, and a lambda beside it doesn't
            // give it one. So the values inside it count.
            let results = vlie_inference_call_selection::unstable_smartcast::results(ctx, branch);
            for result in results {
                let result_ty = ctx.table.shallow_resolve(ctx.expr_ty(result));
                types.push(result_ty);
            }
        } else {
            types.push(ty);
        }
    }
    let joined = of_types(ctx, types);
    let joined = match joined {
        InferTy::Resolved(ty) =>
            vlie_inference_expression_disambiguation::integer_literal::unsigned_nullable_branch_type(
                ctx, expr, ty,
            )
            .map_or(InferTy::Resolved(ty), InferTy::Resolved),
        ty => ty,
    };
    let joined = complete_nested::<Walk>(ctx, expr, joined);
    inform_calls(ctx, open, &joined);
    joined
}

/// A standalone branch owns its unresolved call leaves. Use its common
/// result as the target of their retained constraints and publish their
/// actual solutions; branches of an enclosing invocation remain joint.
pub fn complete_nested<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    joined: InferTy<'db>,
) -> InferTy<'db> {
    let joined = ctx.table.shallow_resolve(joined);
    let InferTy::Resolved(target) = &joined else {
        return joined;
    };
    let mut target = *target;
    if target.has_error(ctx.db)
        || is_nothing(ctx, &joined)
        || ctx.call_arguments.contains(&expr)
        || ctx.lambda_results.contains(&expr)
        || ctx.kotlin_branch_results.contains(&expr)
        || !vlie_inference_call_selection::postponed_argument_facts::has_nested_branch_call::<Walk>(
            ctx, expr,
        )
    {
        return joined;
    }
    // An unresolved nullable result on the right of Elvis (or in an ordinary
    // branch) contributes its nullability even before its argument is known.
    // The nullable result on the left of Elvis contributes only its non-null
    // part. Preserve that distinction when choosing a completion target.
    if vlie_inference_call_selection::postponed_argument_facts::branch_results::<Walk>(ctx, expr)
        .is_some_and(|leaves| {
            leaves.into_iter().any(|(leaf, nullable_lhs)| {
                !nullable_lhs
                    && ctx.nested_calls.get(&leaf).is_some_and(|call| {
                        call.ret.nullability(ctx.db) == vlie_type_model::Nullability::Nullable
                    })
            })
        })
    {
        target = target.or_null(ctx.db);
    }
    crate::call_result_completion::finalize_nested_kotlin_args_against_params::<Walk>(
        ctx,
        &[target],
        false,
        &[expr],
    );
    ctx.in_progress
        .expr_tys
        .get(expr)
        .cloned()
        .unwrap_or(joined)
}

/// Drop what the generic calls that give `branches` their values couldn't
/// infer alone, where `joined`, the type of the whole branching expression,
/// has every type argument that a branch's own type leaves open.
pub fn inform_calls<'db>(
    ctx: &mut InferenceContext<'db>,
    branches: impl IntoIterator<Item = ExprId<'db>>,
    joined: &InferTy<'db>,
) {
    let InferTy::Resolved(joined) = ctx.table.shallow_resolve(joined.clone()) else {
        return;
    };
    if ctx.kotlin_nested_no_information.is_empty() {
        return;
    }
    let mut informed: Vec<ExprId<'db>> = Vec::new();
    for branch in branches {
        for result in vlie_inference_call_selection::unstable_smartcast::results(ctx, branch) {
            if let InferTy::Resolved(open) = ctx.table.shallow_resolve(ctx.expr_ty(result))
                && is_informed(ctx, open, joined)
            {
                informed.push(result);
            }
        }
    }
    while let Some(call) = informed.pop() {
        ctx.kotlin_nested_no_information.remove(&call);
        if let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] {
            let args = args.to_vec();
            for arg in args {
                informed.extend(vlie_inference_call_selection::unstable_smartcast::results(
                    ctx, arg,
                ));
            }
        }
    }
}

/// Whether `joined` has every type argument that `open`, the type of one of
/// its branches, leaves open, read as a value of a class they share.
fn is_informed<'db>(ctx: &InferenceContext<'db>, open: Type<'db>, joined: Type<'db>) -> bool {
    let db = ctx.db;
    let completes = |ty: Type<'db>| ty.has_error(db) && !complete(ctx, ty, joined).has_error(db);
    let (TypeKind::Applied { .. }, TypeKind::Applied { base: class, .. }) =
        (open.kind(db), joined.kind(db))
    else {
        return false;
    };
    completes(open)
        || vlie_type_hierarchy::supertypes::parameterized_supertypes(db, ctx.view, open)
            .iter()
            .copied()
            .any(|ty| {
                matches!(ty.kind(db), TypeKind::Applied { base, .. } if base == class)
                    && completes(ty)
            })
}
