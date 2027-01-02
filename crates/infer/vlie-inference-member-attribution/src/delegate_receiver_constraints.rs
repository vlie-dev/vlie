// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Probes and records the constraints imposed on a delegate receiver.

use vlie_hir_queries::ExprId;
use vlie_type_model::{InferTy, Type};

use vlie_inference_context::context::InferenceContext;

/// Outcome of resolving one delegate-operator convention by name over a
/// receiver type. Also reused by the convention analysis for the `for`-loop
/// (`iterator`/`hasNext`/`next`) and destructuring (`componentN`) conventions,
/// which share the exact same receiver-scoped resolution shape.
use vlie_inference_receiver_lookup::delegate_operator_contracts::shares_delegate_constraints;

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
        vlie_hir_queries::Expr::LocalRef(binding) => ctx.binding_types.get(binding).cloned(),
        vlie_hir_queries::Expr::This { qualifier } => {
            vlie_inference_receiver_lookup::receiver_scope::kotlin_this(
                ctx,
                recv_expr,
                qualifier.as_deref(),
            )
            .map(|(_, ty)| InferTy::Resolved(ty))
        }
        vlie_hir_queries::Expr::Path(path) => {
            let [name] = path.segments.as_ref() else {
                return None;
            };
            let scope =
                vlie_inference_type_attribution::member_type_projection::path_scope(ctx, recv_expr);
            // A value shadows a classifier even when its type needs full
            // attribution. Probe the value first and leave other properties
            // to the receiver's ordinary attribution.
            let tid = match crate::member_access_and_type_resolution::path_candidates(ctx, scope, name.as_str())
                .first()
            {
                Some(vlie_name_resolution::ResolvedName::Local(binding)) => {
                    return ctx.binding_types.get(binding).cloned();
                }
                Some(vlie_name_resolution::ResolvedName::Captured { owner, binding }) => {
                    return vlie_inference_type_attribution::class_facts::captured_local_type(
                        ctx, *owner, *binding,
                    );
                }
                Some(vlie_name_resolution::ResolvedName::Type(tid)) => *tid,
                Some(_) => return None,
                None => vlie_inference_type_lookup::body_scope_type_lookup::resolve_qualifier_as_type_id(
                    ctx, name.as_str(), ctx.expr_position(recv_expr),
                )?,
            };
            Some(InferTy::Resolved(
                vlie_inference_type_attribution::member_type_projection::identity_class_type(
                    ctx, tid,
                ),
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
            vlie_inference_receiver_constraints::receiver_call_constraints::record_postponed_from_expected(
                ctx, delegate, actual, expected, None,
            );
        }
    }
}

/// The type of the instance the property under inference is read through:
/// the receiver of an extension property, or the class of a member one.
pub fn this_ref_type<'db>(ctx: &InferenceContext<'db>) -> Option<Type<'db>> {
    vlie_inference_receiver_lookup::receiver_scope::extension_type(ctx, None).or_else(|| {
        vlie_hir_queries::inner_class_type_id(ctx.db, ctx.func)
            .or_else(|| {
                vlie_inference_type_attribution::member_type_projection::enclosing_owner_type_id(
                    ctx,
                )
            })
            .map(|owner| {
                vlie_inference_type_attribution::member_type_projection::identity_class_type(
                    ctx, owner,
                )
            })
    })
}
