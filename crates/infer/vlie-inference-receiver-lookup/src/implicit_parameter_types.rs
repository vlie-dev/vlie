// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Obtains the known type and target of an implicit lambda parameter.

use vlie_hir_queries::{Expr, ExprId, ImplicitParam, NarrowTarget, ParameterlessLambda};
use vlie_type_model::{InferVarFlavour, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// The implicit parameter that `it` names somewhere.
use vlie_inference_context::state::ImplicitIt;

/// Maximum recursion depth when unwrapping aliases, flexible types,
/// intersections, and declared type-parameter bounds in `is_no_target`.
pub const MAX_NO_TARGET_DEPTH: usize = 16;

/// The type the call `call`, `it(..)`, reads its callee at, narrowed by the
/// smart casts in force before its arguments.
pub fn callee_type<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    it: ImplicitIt<'db>,
) -> Option<Type<'db>> {
    let target = NarrowTarget::ImplicitIt(it.lambda);
    it.ty.map(|ty| ctx.callee_type(call, &target, ty))
}

/// The type the implicit parameter `it` has where the walk stands, narrowed
/// by the smart casts in force.
pub fn implicit_it_type<'db>(
    ctx: &InferenceContext<'db>,
    it: ImplicitIt<'db>,
) -> Option<Type<'db>> {
    let target = NarrowTarget::ImplicitIt(it.lambda);
    it.ty
        .map(|ty| ctx.refinements.narrowed_type_target(&target, ty, ctx.db))
}

/// Whether the result `expr` of a branching expression may say what function
/// type a lambda beside it has. A lambda of no parameter doesn't, nor do a
/// literal and an expression that gives no value.
pub fn informs_target<'db>(ctx: &InferenceContext<'db>, mut expr: ExprId<'db>) -> bool {
    loop {
        match &ctx.bwsm.body.exprs[expr] {
            Expr::Block {
                tail: Some(tail), ..
            } => expr = *tail,
            Expr::Block { tail: None, .. } => return false,
            Expr::Lambda { params, .. } => return !params.is_empty(),
            Expr::Literal(_)
            | Expr::Throw(_)
            | Expr::Return { .. }
            | Expr::Break { .. }
            | Expr::Continue { .. } => return false,
            _ => return true,
        }
    }
}

/// The implicit parameter that `param` says `lambda` gives its body.
pub fn of<'db>(
    lambda: ParameterlessLambda<'db>,
    param: ImplicitParam<'db>,
) -> Option<ImplicitIt<'db>> {
    let ty = match param {
        ImplicitParam::Typed(ty) => Some(ty),
        ImplicitParam::Unknown => None,
        ImplicitParam::Absent => return None,
    };
    Some(ImplicitIt { lambda, ty })
}

/// The call whose postponed type variable `ty` is.
pub fn open_call<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Option<ExprId<'db>> {
    match ty.kind(ctx.db) {
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        } => ctx.pcla.local_call(*id),
        _ => None,
    }
}

/// Whether the Kotlin lambda `lambda` is written without a parameter list, so
/// a target of one parameter gives it the implicit parameter `it`.
pub fn takes_implicit_param<'db>(ctx: &InferenceContext<'db>, lambda: ExprId<'db>) -> bool {
    ctx.kotlin_sites().is_parameterless_lambda(lambda)
}
