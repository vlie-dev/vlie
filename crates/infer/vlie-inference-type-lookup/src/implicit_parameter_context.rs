// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tracks implicit lambda parameters and the targets that inform their types.

use vlie_hir_queries::{Expr, ExprId, IMPLICIT_PARAMETER, ParameterlessLambda, ScopeIdx};
use vlie_type_model::{InferTy, Type, TypeKind};

use vlie_inference_context::context::{Expected, InferenceContext};

/// The implicit parameter that `it` names somewhere.
use vlie_inference_context::state::ImplicitIt;
use vlie_inference_receiver_lookup::implicit_parameter_types::informs_target;
use vlie_inference_receiver_lookup::implicit_parameter_types::takes_implicit_param;
use vlie_inference_type_attribution::implicit_parameter_inference::inform;
use vlie_inference_type_attribution::implicit_parameter_inference::inside;
use vlie_inference_type_attribution::implicit_parameter_inference::is_open_result;

/// Whether nothing around the expression the walk stands at says what type
/// it should have: it has no context that does, or only the result of a call
/// that nothing else informs, `run { { it } }`.
pub fn asks_nothing(ctx: &InferenceContext<'_>) -> bool {
    match ctx.expected() {
        Expected::Nothing | Expected::Inferred(_) => true,
        Expected::Unknown | Expected::CallbackInputs(_) => false,
        // A function type for `Unit` coerces its lambda's last value.
        Expected::Type(InferTy::Resolved(ty)) => {
            vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, *ty) || is_open_result(ctx, *ty)
        }
        Expected::Type(_) | Expected::Hint(_) => false,
    }
}

/// The implicit parameter that the name `expr` names: that of the innermost
/// lambda around it whose target takes one parameter. A lambda with a
/// parameter list, or whose target takes no parameter or several, leaves `it`
/// to the lambda around it, and so does one without a target. `None` when
/// `expr` is no such name, when no lambda gives it a parameter, and when it
/// names a local declared inside the lambda.
pub fn implicit_it<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> Option<ImplicitIt<'db>> {
    let lambda = *ctx.kotlin_sites().implicit_it(&expr)?;
    named_in(ctx, lambda, ctx.bwsm.scopes.scope_of(expr))
}

/// The frame to push around the Kotlin branching expression `expr`, when its
/// context asks nothing but one of its results informs the others:
/// `f ?: { it.size() }` types the lambda as `f` is.
pub fn informed_frame<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<Expected<'db>> {
    if vlie_inference_context::utils::is_java(ctx) || !asks_nothing(ctx) {
        return None;
    }
    let body = &ctx.bwsm.body;
    let informs = |result: ExprId<'db>| informs_target(ctx, result);
    let informed = match &body.exprs[expr] {
        Expr::If {
            then_branch,
            else_branch: Some(else_branch),
            ..
        } => informs(*then_branch) || informs(*else_branch),
        Expr::Elvis { expr, fallback } => informs(*expr) || informs(*fallback),
        Expr::Match { arms, .. } => arms.iter().any(|arm| informs(arm.body)),
        Expr::Try { body, catches, .. } => {
            informs(*body) || catches.iter().any(|catch| informs(catch.body))
        }
        _ => false,
    };
    informed.then(|| inform(ctx))
}

/// Whether the scope `declared` lies around `lambda`, whose own `it` then
/// hides a local of the name declared there.
pub fn is_declared_around<'db>(
    ctx: &InferenceContext<'db>,
    declared: ScopeIdx<'db>,
    lambda: ParameterlessLambda<'db>,
) -> bool {
    let ParameterlessLambda::Own(lambda) = lambda else {
        return false;
    };
    let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
        return false;
    };
    let scopes = &ctx.bwsm.scopes;
    let inside = scopes.lambda_scopes(scopes.scope_of(body)).next();
    inside.is_some_and(|inside| scopes.strictly_encloses(declared, inside))
}

/// Whether nothing says what the type variable `index` of `owner` is in a
/// call that expects `params` of its arguments `args`: the call itself is
/// expected to give nothing, and only lambdas without a parameter list, which
/// take their type from their target, stand for the variable, `listOf({ it })`.
pub fn is_uninformed<'db>(
    ctx: &InferenceContext<'db>,
    owner: vlie_salsa::TypeId<'db>,
    index: u16,
    params: impl Iterator<Item = Option<Type<'db>>>,
    args: &[ExprId<'db>],
) -> bool {
    asks_nothing(ctx)
        && params.zip(args).all(|(param, &arg)| {
            param.is_some_and(|param| {
                matches!(param.kind(ctx.db), TypeKind::TypeParam { .. })
                    && takes_implicit_param(ctx, arg)
                    || !param.mentions_type_param(ctx.db, owner, index)
            })
        })
}

/// The implicit parameter that `it` names in `scope`, whose innermost lambda
/// without a parameter list is `lambda`.
pub fn named_in<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ParameterlessLambda<'db>,
    scope: ScopeIdx<'db>,
) -> Option<ImplicitIt<'db>> {
    let it = inside(ctx, lambda)?;
    let local = ctx
        .bwsm
        .scopes
        .bindings_named(scope, IMPLICIT_PARAMETER)
        .next();
    let hidden = local.is_some_and(|(declared, _)| {
        it.ty.is_none() || !is_declared_around(ctx, declared, it.lambda)
    });
    (!hidden).then_some(it)
}

/// Record whether the call `call`, whose plain arguments have the types
/// `plain` and which has `callbacks` callback arguments, is one whose result
/// variable only the result of its callback can solve.
pub fn record_open_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    mut plain: impl Iterator<Item = Type<'db>>,
    callbacks: usize,
) {
    if callbacks == 1 && asks_nothing(ctx) && plain.all(|ty| !ty.has_error(ctx.db)) {
        ctx.open_calls.insert(call);
    }
}
