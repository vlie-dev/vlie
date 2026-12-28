// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The implicit parameter `it` of a Kotlin lambda written without a
//! parameter list.
//!
//! Such a lambda has the parameter only where its target is a function type
//! or a functional interface of one parameter. Everywhere else `it` in it
//! means what it means around it: the parameter of an outer lambda, also one
//! around the class whose member the body is, or a declaration of the name.

use vlie_hir::{
    Expr, ExprId, IMPLICIT_PARAMETER, ImplicitParam, InnerClass, NarrowTarget, ParameterlessLambda,
    ScopeIdx,
};
use vlie_types::{InferTy, InferVarFlavour, Type, TypeKind};

use crate::context::{Expected, InferenceContext};

use super::functional::{Descriptor, target_descriptor};

/// The implicit parameter that `it` names somewhere.
#[derive(Copy, Clone)]
pub(crate) struct ImplicitIt<'db> {
    /// The lambda whose parameter it is.
    pub(crate) lambda: ParameterlessLambda<'db>,
    /// The parameter's type. `None` where the walk doesn't know the lambda's
    /// target, which may then give the lambda no parameter at all.
    pub(crate) ty: Option<Type<'db>>,
}

/// Whether the Kotlin lambda `lambda` is written without a parameter list, so
/// a target of one parameter gives it the implicit parameter `it`.
pub(super) fn takes_implicit_param<'db>(ctx: &InferenceContext<'db>, lambda: ExprId<'db>) -> bool {
    ctx.kotlin_sites().is_parameterless_lambda(lambda)
}

/// Record what `it` names in the Kotlin lambda `lambda`, which the walk has
/// reached with its target in `ctx`, and return the lambda's own implicit
/// parameter. `taken` is the parameter list of the target, a function type
/// without its receiver or a functional interface's method, when it is known
/// to be either. `None` for a lambda that has a parameter list, an anonymous
/// `fun` and a Java lambda, which have no implicit parameter.
pub(super) fn enter<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    taken: Option<&[Type<'db>]>,
) -> Option<Type<'db>> {
    if super::flow::is_java(ctx) || !takes_implicit_param(ctx, lambda) {
        return None;
    }
    let own = match taken {
        Some(&[only]) => ImplicitParam::Typed(only),
        Some(_) => ImplicitParam::Absent,
        None if gives_no_target(ctx) => ImplicitParam::Absent,
        None => ImplicitParam::Unknown,
    };
    // The lambdas around this one are typed first, so theirs is known and
    // no use of `it` has to follow the chain of lambdas again.
    let it = match own {
        ImplicitParam::Absent => ctx
            .kotlin_sites()
            .parameterless_lambda_around(lambda)
            .and_then(|around| inside(ctx, around)),
        _ => of(ParameterlessLambda::Own(lambda), own),
    };
    ctx.implicit_its.insert(lambda, it);
    match own {
        ImplicitParam::Typed(ty) => Some(ty),
        ImplicitParam::Absent | ImplicitParam::Unknown => None,
    }
}

/// The implicit parameter that `param` says `lambda` gives its body.
fn of<'db>(lambda: ParameterlessLambda<'db>, param: ImplicitParam<'db>) -> Option<ImplicitIt<'db>> {
    let ty = match param {
        ImplicitParam::Typed(ty) => Some(ty),
        ImplicitParam::Unknown => None,
        ImplicitParam::Absent => return None,
    };
    Some(ImplicitIt { lambda, ty })
}

/// The implicit parameter that `it` names directly inside `lambda`: its own,
/// or the one around it when its target gives it none.
fn inside<'db>(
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

/// The implicit parameter that the name `expr` names: that of the innermost
/// lambda around it whose target takes one parameter. A lambda with a
/// parameter list, or whose target takes no parameter or several, leaves `it`
/// to the lambda around it, and so does one without a target. `None` when
/// `expr` is no such name, when no lambda gives it a parameter, and when it
/// names a local declared inside the lambda.
pub(super) fn implicit_it<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<ImplicitIt<'db>> {
    let lambda = *ctx.kotlin_sites().implicit_it.get(&expr)?;
    named_in(ctx, lambda, ctx.bwsm.scopes.scope_of(expr))
}

/// The implicit parameter that `it` names in `scope`, whose innermost lambda
/// without a parameter list is `lambda`.
fn named_in<'db>(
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

/// The type the implicit parameter `it` has where the walk stands, narrowed
/// by the smart casts in force.
pub(super) fn implicit_it_type<'db>(
    ctx: &InferenceContext<'db>,
    it: ImplicitIt<'db>,
) -> Option<Type<'db>> {
    let target = NarrowTarget::ImplicitIt(it.lambda);
    it.ty
        .map(|ty| ctx.refinements.narrowed_type_target(&target, ty, ctx.db))
}

/// The type the call `call`, `it(..)`, reads its callee at, narrowed by the
/// smart casts in force before its arguments.
pub(super) fn callee_type<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    it: ImplicitIt<'db>,
) -> Option<Type<'db>> {
    let target = NarrowTarget::ImplicitIt(it.lambda);
    it.ty.map(|ty| ctx.callee_type(call, &target, ty))
}

/// Record whether a smart cast gives `it` the type `narrowed` where `expr`,
/// a read or a call of it, names it.
pub(super) fn note_smart_cast<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    it: ImplicitIt<'db>,
    narrowed: Type<'db>,
) {
    if let Some(declared) = it.ty {
        super::resolve::note_smart_cast(ctx, expr, declared, narrowed);
    }
}

/// Whether the scope `declared` lies around `lambda`, whose own `it` then
/// hides a local of the name declared there.
fn is_declared_around<'db>(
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

/// Record what `it` names where the body declares `class`, which an `it` in
/// the class's members names too. `it` is never assigned, so its smart casts
/// there hold in the members.
pub(super) fn record_at_class<'db>(ctx: &mut InferenceContext<'db>, class: InnerClass) {
    let Some(&lambda) = ctx.kotlin_sites().class_lambdas.get(&class) else {
        return;
    };
    let scope = vlie_resolve::capture_scope(&ctx.bwsm, class);
    let param = match named_in(ctx, lambda, scope) {
        None => ImplicitParam::Absent,
        Some(it) => implicit_it_type(ctx, it).map_or(ImplicitParam::Unknown, ImplicitParam::Typed),
    };
    ctx.class_implicit_params.insert(class, param);
}

/// Whether the context the walk stands in gives an expression no target at
/// all, or one that makes no function of a lambda. False where inference
/// doesn't know the target, about which nothing may be concluded.
pub(super) fn gives_no_target(ctx: &InferenceContext<'_>) -> bool {
    match ctx.expected() {
        Expected::Type(InferTy::Resolved(ty)) => is_no_target(ctx, *ty),
        _ => asks_nothing(ctx),
    }
}

/// Whether nothing around the expression the walk stands at says what type
/// it should have: it has no context that does, or only the result of a call
/// that nothing else informs, `run { { it } }`.
pub(super) fn asks_nothing(ctx: &InferenceContext<'_>) -> bool {
    match ctx.expected() {
        Expected::Nothing | Expected::Inferred(_) => true,
        Expected::Unknown | Expected::CallbackInputs(_) => false,
        // A function type for `Unit` coerces its lambda's last value.
        Expected::Type(InferTy::Resolved(ty)) => {
            crate::kotlin_view::is_unit(ctx.db, ctx.view, *ty) || is_open_result(ctx, *ty)
        }
        Expected::Type(_) => false,
    }
}

/// Whether `ty` is the result type variable of a call that only the result
/// of its one callback can solve.
fn is_open_result<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    open_call(ctx, ty).is_some_and(|call| ctx.open_calls.contains(&call))
}

/// The call whose postponed type variable `ty` is.
fn open_call<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Option<ExprId<'db>> {
    match ty.kind(ctx.db) {
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        } => Some(super::call::postponed_var_call(*id)),
        _ => None,
    }
}

/// Whether a lambda written against `ty` is a function of no known type:
/// `ty` is neither a function type nor an interface Kotlin converts a lambda
/// to, such as `Any` or a plain interface. False for a type that can't be
/// read far enough to tell.
pub(super) fn is_no_target<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    match ty.kind(ctx.db) {
        TypeKind::Primitive(_) | TypeKind::Array(_) | TypeKind::Unit => true,
        TypeKind::Applied { .. } => {
            matches!(target_descriptor(ty, ctx), Descriptor::NotFunctional(_))
        }
        TypeKind::TypeParam { owner, index } => {
            super::call::type_param_member_bounds(ctx, *owner, *index)
                .into_iter()
                .all(|bound| is_no_target(ctx, bound))
        }
        TypeKind::InferVar { .. } => is_open_result(ctx, ty),
        _ => false,
    }
}

/// Whether nothing says what the type variable `index` of `owner` is in a
/// call that expects `params` of its arguments `args`: the call itself is
/// expected to give nothing, and only lambdas without a parameter list, which
/// take their type from their target, stand for the variable, `listOf({ it })`.
pub(super) fn is_uninformed<'db>(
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

/// Record whether the call `call`, whose plain arguments have the types
/// `plain` and which has `callbacks` callback arguments, is one whose result
/// variable only the result of its callback can solve.
pub(super) fn record_open_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    mut plain: impl Iterator<Item = Type<'db>>,
    callbacks: usize,
) {
    if callbacks == 1 && asks_nothing(ctx) && plain.all(|ty| !ty.has_error(ctx.db)) {
        ctx.open_calls.insert(call);
    }
}

/// The frame to push around the Kotlin branching expression `expr`, when its
/// context asks nothing but one of its results informs the others:
/// `f ?: { it.size() }` types the lambda as `f` is.
pub(super) fn informed_frame<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<Expected<'db>> {
    if super::flow::is_java(ctx) || !asks_nothing(ctx) {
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

/// Note that the Kotlin `return` of `value` informs the target it returns
/// to, which the walk stands in.
pub(super) fn inform_by_return<'db>(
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

/// The current frame once a result of its expression has said something of
/// its type, which the walk doesn't read there.
fn inform<'db>(ctx: &mut InferenceContext<'db>) -> Expected<'db> {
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

/// Whether the result `expr` of a branching expression may say what function
/// type a lambda beside it has. A lambda of no parameter doesn't, nor do a
/// literal and an expression that gives no value.
fn informs_target<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> bool {
    match &ctx.bwsm.body.exprs[expr] {
        Expr::Block { tail, .. } => tail.is_some_and(|tail| informs_target(ctx, tail)),
        Expr::Lambda { params, .. } => !params.is_empty(),
        Expr::Literal(_)
        | Expr::Throw(_)
        | Expr::Return { .. }
        | Expr::Break { .. }
        | Expr::Continue { .. } => false,
        _ => true,
    }
}
