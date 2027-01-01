// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Informs implicit callback parameter types from the current target.

use vlie_hir_queries::{ExprId, ImplicitParam, ParameterlessLambda};
use vlie_type_model::{InferTy, Type};

use vlie_inference_context::context::{Expected, InferenceContext};

/// The implicit parameter that `it` names somewhere.
use vlie_inference_context::state::ImplicitIt;
use vlie_inference_receiver_lookup::implicit_parameter_types::informs_target;
use vlie_inference_receiver_lookup::implicit_parameter_types::of;
use vlie_inference_receiver_lookup::implicit_parameter_types::open_call;

/// The current frame once a result of its expression has said something of
/// its type, which the walk doesn't read there.
pub fn inform<'db>(ctx: &mut InferenceContext<'db>) -> Expected<'db> {
    let frame = ctx.expected().clone();
    match frame {
        Expected::Nothing => Expected::Unknown,
        Expected::Inferred(ty) => Expected::Type(ty),
        Expected::Type(InferTy::Resolved(ty)) => {
            if let Some(call) = open_call(ctx, ty) {
                ctx.open_calls.remove(&call);
            }
            frame
        }
        frame => frame,
    }
}

/// Note that the Kotlin `return` of `value` informs the target it returns
/// to, which the walk stands in.
pub fn inform_by_return<'db>(
    ctx: &mut InferenceContext<'db>,
    target: &Expected<'db>,
    value: ExprId<'db>,
) {
    if let Expected::Type(InferTy::Resolved(ty)) = target
        && let Some(call) = open_call(ctx, *ty)
        && informs_target(ctx, value)
    {
        ctx.open_calls.remove(&call);
    }
}

/// The implicit parameter that `it` names directly inside `lambda`: its own,
/// or the one around it when its target gives it none.
pub fn inside<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ParameterlessLambda<'db>,
) -> Option<ImplicitIt<'db>> {
    let ParameterlessLambda::Own(own) = lambda else {
        return of(lambda, ctx.enclosing_it);
    };
    match ctx.implicit_its.get(&own) {
        Some(&it) => it,
        None => of(lambda, ImplicitParam::Unknown),
    }
}

/// Whether `ty` is the result type variable of a call that only the result
/// of its one callback can solve.
pub fn is_open_result<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    open_call(ctx, ty).is_some_and(|call| ctx.open_calls.contains(&call))
}

/// Record whether a smart cast gives `it` the type `narrowed` where `expr`,
/// a read or a call of it, names it.
pub fn note_smart_cast<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    it: ImplicitIt<'db>,
    narrowed: Type<'db>,
) {
    if let Some(declared) = it.ty {
        crate::member_type_projection::note_smart_cast(ctx, expr, declared, narrowed);
    }
}
