// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The calls that a change rewrites and that would then mean another method
//! than the changed one.

use std::cell::OnceCell;
use std::cmp::Ordering;
use std::sync::Arc;
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;

use vlie_hir_queries::{Expr, ExprId};
use vlie_type_model::InferTy;

use crate::new_overload::{Call, member_name};
use crate::{ChangedArgument, ChangedCall, ChangedSignatures};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::Candidate;
use vlie_inference_receiver_lookup::receiver_scope::class_with_members_of;

/// Those of `calls`, calls of the body that `ctx` has walked, that another
/// method would take from the one that `changes` gives them, or make
/// ambiguous.
pub fn moved_calls<'db>(
    ctx: &mut InferenceContext<'db>,
    changes: &ChangedSignatures<'db>,
    calls: &[ChangedCall<'db>],
) -> Vec<ExprId<'db>> {
    let body = Arc::clone(&ctx.bwsm);
    let imports = OnceCell::new();
    calls
        .iter()
        .filter(|changed| {
            ctx.db.unwind_if_revision_cancelled();
            let expr = &body.body.exprs[changed.call];
            let call = Call::of(ctx, changed.call, expr, &imports);
            !call.is_some_and(|call| keeps_method(ctx, changes, &call, changed))
        })
        .map(|changed| changed.call)
        .collect()
}

fn keeps_method<'db>(
    ctx: &mut InferenceContext<'db>,
    changes: &ChangedSignatures<'db>,
    call: &Call<'_, 'db>,
    changed: &ChangedCall<'db>,
) -> bool {
    let Some(args) = arguments_after(ctx, call, &changed.arguments) else {
        return false;
    };
    let ctx = &*ctx;
    let found = changes.overloads.iter().find_map(|overload| {
        let (site, class) = call.site_of(ctx, overload)?;
        let new = Candidate::new_overload(ctx, overload, site)?;
        Some((overload, new, site, class))
    });
    let Some((overload, new, site, class)) = found else {
        return false;
    };
    if call.finds_local_function(ctx, overload) {
        return false;
    }
    let mut rivals: Vec<_> = changed
        .rivals
        .iter()
        .copied()
        .filter(|rival| {
            class.is_none_or(|class| class_with_members_of(ctx, class, rival.owner).is_some())
        })
        .collect();
    // The method that a changed call means now stays where the change keeps it.
    if !changes.followed.contains(&call.target) {
        rivals.push(call.target);
    }
    let mut beside: Vec<_> = rivals.into_iter().map(member_name).collect();
    let mut nearer = Vec::new();
    if class.is_none() {
        for (order, name) in call.imported_beside(ctx, overload) {
            if crate::new_overload::is_followed(changes, &name) {
                continue;
            }
            match order {
                Ordering::Less => nearer.push(name),
                Ordering::Equal if !beside.contains(&name) => beside.push(name),
                Ordering::Equal | Ordering::Greater => {}
            }
        }
    }
    // Kotlin looks further where no method of a scope takes the call.
    let passes = |name| {
        !vlie_inference_context::utils::is_java(ctx)
            && Candidate::of(ctx, name, site).is_some_and(|nearer| {
                call.kotlin_selection(ctx, vec![nearer], &args)
                    .applicable_candidate()
                    .is_none()
            })
    };
    if !nearer.iter().all(passes) {
        return false;
    }
    let candidates: Option<Vec<_>> = std::iter::once(Some(new))
        .chain(beside.iter().map(|name| Candidate::of(ctx, name, site)))
        .collect();
    candidates.is_some_and(|candidates| call.settles_on_first(ctx, &candidates, &args))
}

/// The arguments that the change gives `call`. A new one stands in the body
/// as an expression without a form of its own.
fn arguments_after<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &Call<'_, 'db>,
    arguments: &[ChangedArgument<'db>],
) -> Option<Vec<ExprId<'db>>> {
    arguments
        .iter()
        .map(|argument| match *argument {
            ChangedArgument::Written(position) => call.args.get(position).copied(),
            ChangedArgument::Added(ty) => {
                let ty = vlie_type_views::platform_reading::canonicalize_type_in_view(
                    ctx.db, ctx.view, ty,
                );
                let expr = Arc::make_mut(&mut ctx.bwsm).body.exprs.alloc(Expr::Missing);
                ctx.in_progress.record_expr(expr, InferTy::Resolved(ty));
                Some(expr)
            }
        })
        .collect()
}
