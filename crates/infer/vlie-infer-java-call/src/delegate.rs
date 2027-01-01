// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `delegate` in `vlie-infer-java-call`.

use vlie_hir::ExprId;
use vlie_types::{InferTy, Type};

use vlie_infer_ctx::context::InferenceContext;

/// Outcome of resolving one delegate-operator convention by name over a
/// receiver type. Also reused by the convention analysis for the `for`-loop
/// (`iterator`/`hasNext`/`next`) and destructuring (`componentN`) conventions,
/// which share the exact same receiver-scoped resolution shape.
use vlie_infer_resolve::delegate::shares_delegate_constraints;

/// Probe a simple receiver expression (`this`, local variable, or type/object
/// name) before a qualified delegate factory call is scheduled.
pub fn probe_delegate_receiver_ty<'db>(
    ctx: &InferenceContext<'db>,
    recv_expr: ExprId<'db>,
) -> Option<InferTy<'db>> {
    let recv_expr = ctx.bwsm.body.unannotated(recv_expr).unwrap_or(recv_expr);
    if let Some(ty) = ctx.in_progress.expr_tys.get(recv_expr) {
        return Some(ty.clone());
    }
    match &ctx.bwsm.body.exprs[recv_expr] {
        vlie_hir::Expr::LocalRef(binding) => ctx.binding_types.get(binding).cloned(),
        vlie_hir::Expr::This { qualifier } => {
            crate::receivers::kotlin_this(ctx, recv_expr, qualifier.as_deref())
                .map(|(_, ty)| InferTy::Resolved(ty))
        }
        vlie_hir::Expr::Path(path) => {
            let name = path.segments.last()?.as_str();
            let at = ctx.expr_position(recv_expr);
            let tid = vlie_infer_java_func::resolve::resolve_qualifier_as_type_id(ctx, name, at)?;
            Some(InferTy::Resolved(
                vlie_infer_solve::resolve::identity_class_type(ctx, tid),
            ))
        }
        _ => None,
    }
}

/// Feed selected convention bounds into the delegate's shared system.
pub fn record_delegate_constraints<'db>(
    ctx: &mut InferenceContext<'db>,
    delegate: ExprId<'db>,
    pairs: Vec<(Type<'db>, Type<'db>)>,
) {
    if shares_delegate_constraints(ctx, delegate) {
        for (actual, expected) in pairs {
            vlie_infer_java_func::call::record_postponed_from_expected(
                ctx, delegate, actual, expected, None,
            );
        }
    }
}

/// The type of the instance the property under inference is read through:
/// the receiver of an extension property, or the class of a member one.
pub fn this_ref_type<'db>(ctx: &InferenceContext<'db>) -> Option<Type<'db>> {
    crate::receivers::extension_type(ctx, None).or_else(|| {
        vlie_hir::inner_class_type_id(ctx.db, ctx.func)
            .or_else(|| vlie_infer_solve::resolve::enclosing_owner_type_id(ctx))
            .map(|owner| vlie_infer_solve::resolve::identity_class_type(ctx, owner))
    })
}
