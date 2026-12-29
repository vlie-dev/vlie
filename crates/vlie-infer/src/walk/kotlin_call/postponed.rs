// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin candidate completion: postpone function literals and callable
//! references until their input types are known.

use std::sync::Arc;

use vlie_hir::{Expr, ExprId};
use vlie_resolve::ConventionName;
use vlie_types::{InferTy, Type, TypeKind};

use crate::context::{Expected, InferenceContext};
use crate::walk::call::{
    called_through_receiver, is_callback_argument, post_call_args, register_kotlin_lambda_args,
    type_contains_any_postponed,
};
use crate::walk::candidate::Candidate;
use crate::walk::drive::{PostStep, Step, push_post, sched_child_with_expected};
use crate::walk::func::resolve_call_targets;

/// The argument positions still waiting for attribution on a call candidate.
#[derive(Default)]
pub(in crate::walk) struct PostponedAtoms(Vec<usize>);

impl PostponedAtoms {
    /// Collect the candidate's unfinished function-literal arguments.
    pub(in crate::walk) fn of<'db>(ctx: &InferenceContext<'db>, args: &[ExprId<'db>]) -> Self {
        Self(
            args.iter()
                .enumerate()
                .filter_map(|(i, &arg)| {
                    (super::super::call::is_callback_argument(ctx, arg)
                        && ctx.in_progress.expr_tys.get(arg).is_none())
                    .then_some(i)
                })
                .collect(),
        )
    }

    /// Whether all atoms have been attributed.
    pub(in crate::walk) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The first atom with known input types, if any.
    pub(in crate::walk) fn ready<'db>(
        &self,
        ctx: &InferenceContext<'db>,
        args: &[ExprId<'db>],
        targets: &[Expected<'db>],
    ) -> Option<usize> {
        self.0.iter().copied().find(|&i| {
            targets
                .get(i)
                .is_some_and(|target| inputs_ready(ctx, args[i], target))
        })
    }

    /// The first remaining atom for recovery when completion cannot progress.
    pub(in crate::walk) fn first(&self) -> Option<usize> {
        self.0.first().copied()
    }
}

fn inputs_ready<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
    target: &Expected<'db>,
) -> bool {
    let input_known = |ty: Type<'db>| {
        !ty.has_error(ctx.db) && !super::super::call::type_contains_any_postponed(ctx, ty)
    };
    if matches!(ctx.bwsm.body.exprs[arg], Expr::MethodRef { .. }) {
        let Some((receiver, params)) =
            super::super::callable_ref::expected_callable_inputs(ctx, target)
        else {
            return matches!(target, Expected::Nothing);
        };
        return receiver.is_none_or(input_known) && params.into_iter().all(input_known);
    }
    let (receiver, params) = match target {
        Expected::Nothing => return true,
        Expected::CallbackInputs(inputs) => (inputs.receiver, inputs.params.to_vec()),
        Expected::Type(InferTy::Resolved(ty)) => match ty.kind(ctx.db) {
            TypeKind::Function {
                receiver, params, ..
            } => (*receiver, params.to_vec()),
            _ => match super::super::func::extract_sam_signature(*ty, ctx) {
                Some((params, _)) => (None, params),
                None => return false,
            },
        },
        _ => return false,
    };
    if receiver.is_some_and(|ty| !input_known(ty)) {
        return false;
    }
    match &ctx.bwsm.body.exprs[arg] {
        Expr::Lambda {
            param_types,
            params: written,
            ..
        } if !written.is_empty() => params.iter().enumerate().all(|(i, &ty)| {
            param_types
                .get(i)
                .is_some_and(|written| written.as_ref().is_some_and(|t| !t.is_var()))
                || input_known(ty)
        }),
        _ => params.into_iter().all(input_known),
    }
}

/// A candidate's partially instantiated argument targets and its atom queue.
pub(in crate::walk) struct Targets<'db> {
    /// Projected expected types in the call's argument order.
    pub(in crate::walk) types: Vec<Expected<'db>>,
    /// Atoms whose bodies have yet to be attributed.
    pub(in crate::walk) postponed: PostponedAtoms,
    /// A unique generic candidate can propagate its pending atoms to an enclosing call.
    pub(in crate::walk) can_suspend: bool,
}

impl<'db> Targets<'db> {
    /// Targets for a function value, SAM constructor, or unresolved callee.
    pub(in crate::walk) fn recovery(
        ctx: &InferenceContext<'db>,
        args: &[ExprId<'db>],
        types: Vec<Expected<'db>>,
    ) -> Self {
        Self {
            types,
            postponed: PostponedAtoms::of(ctx, args),
            can_suspend: false,
        }
    }
}

/// A Kotlin block's final value expression, following nested block tails.
pub(in crate::walk) fn lambda_tail<'db>(
    ctx: &InferenceContext<'db>,
    mut body: ExprId<'db>,
) -> ExprId<'db> {
    while let Expr::Block {
        tail: Some(next), ..
    } = ctx.bwsm.body.exprs[body]
    {
        body = next;
    }
    body
}

/// The attributed portion of an argument that joins the enclosing candidate's
/// bound set. Each local lambda result contributes its invocation problem or
/// its own type, preserving the call's result constraints before a LUB forms.
pub(in crate::walk) fn joint_argument<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
    formal: Type<'db>,
) -> Option<super::super::solve::JoinedKind<'db>> {
    use super::super::solve::{JoinedKind, JoinedLambda, LambdaResult};
    if let Some(call) = ctx.nested_calls.get(&arg) {
        return Some(JoinedKind::Call(Box::new(call.clone())));
    }
    let values = ctx.kotlin_joined_lambda_results.get(&arg)?;
    super::super::call::callback_return_type(ctx, formal)?;
    let results = values
        .iter()
        .map(|value| match value {
            Some(value) => match ctx.nested_calls.get(value) {
                Some(call) => LambdaResult::Call(Box::new(call.clone())),
                None => {
                    LambdaResult::Type(super::super::overload::arg_type(ctx, &ctx.expr_ty(*value)))
                }
            },
            None => LambdaResult::Type(ctx.unit_type()),
        })
        .collect();
    let params = match &ctx.bwsm.body.exprs[arg] {
        Expr::Lambda {
            params,
            param_types,
            ..
        } if !params.is_empty()
            && params.len() == param_types.len()
            && param_types
                .iter()
                .all(|ty| ty.as_ref().is_some_and(|ty| !ty.is_var())) =>
        {
            match ctx.expr_ty(arg) {
                InferTy::Resolved(ty) => match ty.kind(ctx.db) {
                    TypeKind::Function { params, .. } => Some(params.to_vec()),
                    _ => None,
                },
                _ => None,
            }
        }
        _ => None,
    };
    Some(JoinedKind::Lambda(JoinedLambda { params, results }))
}

/// Record the nested invocations' instantiations and any containing lambda
/// result types from the completed joint system without rewalking their bodies.
pub(in crate::walk) fn record_nested<'db>(
    ctx: &mut InferenceContext<'db>,
    root: ExprId<'db>,
    solution: &super::super::solve::Solution<'db>,
) {
    if solution.nested.is_empty() {
        return;
    }
    for (expr, solved) in &solution.nested {
        let Some(call) = ctx.nested_calls.get(expr) else {
            continue;
        };
        if solved.iter().all(Option::is_none) {
            continue;
        }
        let types: Vec<_> = solved
            .iter()
            .map(|ty| ty.unwrap_or_else(|| Type::new_error(ctx.db)))
            .collect();
        let ret = super::super::call::substitute_type_params(ctx, call.owner, call.ret, &types);
        ctx.in_progress
            .method_type_args
            .insert(*expr, (call.owner, types));
        ctx.in_progress.record_expr(*expr, InferTy::Resolved(ret));
    }
    let hir = Arc::clone(&ctx.bwsm);
    for call in std::iter::once(root).chain(solution.nested.iter().map(|(expr, _)| *expr)) {
        match &hir.body.exprs[call] {
            Expr::Call { args, .. } => {
                for &arg in args {
                    refresh_lambda_result(ctx, arg);
                }
            }
            expr => {
                if let Some(arg) = crate::walk::convention_argument(expr) {
                    refresh_lambda_result(ctx, arg);
                }
            }
        }
    }
}

fn refresh_lambda_result<'db>(ctx: &mut InferenceContext<'db>, lambda: ExprId<'db>) {
    let Some(values) = ctx.kotlin_joined_lambda_results.get(&lambda) else {
        return;
    };
    let Some(result) = values
        .iter()
        .map(|value| match value {
            Some(expr) => super::super::overload::arg_type(ctx, &ctx.expr_ty(*expr)),
            None => ctx.unit_type(),
        })
        .reduce(|a, b| crate::SubtypeChecker::new(ctx.db, ctx.view).common_supertype(a, b))
    else {
        return;
    };
    let Expr::Lambda {
        body, return_type, ..
    } = &ctx.bwsm.body.exprs[lambda]
    else {
        return;
    };
    let (body, explicit) = (*body, return_type.is_some());
    let tail = lambda_tail(ctx, body);
    if values.contains(&Some(tail)) && ctx.nested_calls.contains_key(&tail) {
        let tail_ty = ctx.recorded_ty(tail);
        let mut block = body;
        while let Expr::Block {
            tail: Some(next), ..
        } = ctx.bwsm.body.exprs[block]
        {
            ctx.in_progress.record_expr(block, tail_ty.clone());
            block = next;
        }
    }
    if explicit {
        return;
    }
    let InferTy::Resolved(ty) = ctx.recorded_ty(lambda) else {
        return;
    };
    let updated = match ty.kind(ctx.db) {
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } if !crate::kotlin_view::is_unit(ctx.db, ctx.view, *ret) => Type::new(
            ctx.db,
            TypeKind::Function {
                receiver: *receiver,
                params: params.clone(),
                ret: result,
                suspend: *suspend,
            },
            ty.nullability(ctx.db),
        ),
        TypeKind::Applied { .. } => match super::super::func::extract_sam_signature(ty, ctx) {
            Some((_, ret)) => super::super::func::refine_sam_return_type_arg(
                ctx,
                ty,
                ret,
                &InferTy::Resolved(result),
            ),
            None => ty,
        },
        _ => ty,
    };
    ctx.in_progress
        .record_expr(lambda, InferTy::Resolved(updated));
}

/// Schedule the receiver of a Kotlin call before candidate completion.
/// The Java call scheduler lives in `walk::java_call`.
pub(in crate::walk) fn schedule_call<'db>(
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    outer: Option<ExprId<'db>>,
) {
    push_post(stack, PostStep::Expr(expr_id));
    if let Some(r) = receiver {
        // A call's receiver is its own standalone expression, not a poly
        // expression subject to the *call's* enclosing target type (JLS
        // §15.12: only the whole invocation, never its receiver, is
        // context-dependent) — so it must not inherit whatever expected-type
        // frame is currently on top of the stack. Without this, a chained
        // generic call under an outer expected type (`final HashSet<Tuple2<
        // Object, Object>> actual = empty().zip(empty());`) leaked that
        // *outer* type down into solving the *receiver*'s own unrelated
        // generic method (`empty()`'s own `<T> HashSet<T>`), binding its `T`
        // to the whole outer `Tuple2<Object, Object>` instead of leaving it
        // to solve from `empty()`'s own (lack of) argument context — nesting
        // the outer type inside itself one level deeper than real.
        sched_child_with_expected(stack, r, Expected::Nothing);
    }
    // The outer instance of `outer.super(...)` is a standalone expression
    // too, evaluated before the receiver and the arguments (JLS 8.8.7.1).
    if let Some(o) = outer {
        sched_child_with_expected(stack, o, Expected::Nothing);
    }
}

/// The parts of the call `expr_id` its steps read: its receiver, method name
/// and arguments. `None` for any other expression, which no call step names.
fn call_parts<'a, 'db>(
    hir: &'a vlie_hir::BodyWithSourceMap<'db>,
    expr_id: ExprId<'db>,
) -> Option<(Option<ExprId<'db>>, &'a str, &'a [ExprId<'db>])> {
    match &hir.body.exprs[expr_id] {
        Expr::Call {
            receiver,
            method_name,
            args,
            ..
        } => Some((*receiver, method_name.as_str(), args)),
        _ => None,
    }
}

/// Attribute the ordinary arguments with the initial candidate targets and
/// leave the postponed atoms to the completion continuation.
pub(in crate::walk) fn post_call_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
) {
    let hir = Arc::clone(&ctx.bwsm);
    let Some((receiver, method_name, args)) = call_parts(&hir, expr_id) else {
        return;
    };
    if let Some(receiver) = receiver {
        crate::walk::receivers::select_super(ctx, receiver, method_name, Some(args.len()));
    }
    if !args.is_empty() {
        let facts = ctx.refinements.snapshot_top();
        ctx.callee_facts.insert(expr_id, facts);
    }
    let receiver_ty = receiver.map(|r| ctx.call_receiver_ty(expr_id, r));
    register_kotlin_lambda_args(ctx, expr_id, args, receiver_ty.as_ref());
    let callee = callee(ctx, expr_id, receiver, receiver_ty, method_name, args);
    let no_known_args = vec![None; args.len()];
    let targets = callee.expected(ctx, expr_id, args, &no_known_args);
    let disagree = callee.disagreements(ctx, expr_id, args, &no_known_args);
    let pending = !targets.postponed.is_empty();
    push_post(
        stack,
        PostStep::CompleteKotlinCall {
            expr: expr_id,
            resumed: false,
        },
    );
    for (i, &arg) in args.iter().enumerate().rev() {
        if !is_callback_argument(ctx, arg) {
            sched_child_with_expected(stack, arg, agreed_expected(&targets.types, &disagree, i));
        }
    }
    if !pending {
        crate::walk::implicit_it::record_open_call(ctx, expr_id, std::iter::empty(), 0);
    }
}

/// What a call expects of its argument `i`: what `expected` says, unless
/// `disagree` says that the functions the call can mean expect different
/// types there. A shared callback input target already accounts for the
/// disagreement, as does a target on which they all expect nothing.
fn agreed_expected<'db>(expected: &[Expected<'db>], disagree: &[bool], i: usize) -> Expected<'db> {
    match expected.get(i) {
        Some(Expected::Nothing) => Expected::Nothing,
        Some(inputs @ Expected::CallbackInputs(_)) => inputs.clone(),
        Some(expected) if !disagree[i] => expected.clone(),
        _ => Expected::Unknown,
    }
}

/// Settle an unstable smart cast of `receiver`, which the call `expr_id`
/// needs only where no extension takes the declared type. The callbacks among
/// `args`, which aren't typed yet, fit any that has their shape.
fn settle_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: ExprId<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
) {
    if crate::walk::call::is_synthetic_iterator_call(ctx, expr_id, method_name, args) {
        crate::walk::unstable_smartcast::settle_iterable(ctx, receiver);
        return;
    }
    crate::walk::unstable_smartcast::settle_receiver(ctx, receiver, |ctx, declared| {
        let arg_tys: Vec<_> = args.iter().map(|&arg| ctx.expr_ty(arg)).collect();
        crate::walk::unstable_smartcast::search(ctx, args, &arg_tys, |arg_tys| {
            let call = crate::walk::call::ReceiverCall {
                expr_id,
                method_name,
                args,
                arg_tys,
                type_args: &[],
                pass: crate::walk::call::Pass::Final,
            };
            crate::walk::extension::takes_receiver(ctx, &call, declared).then_some(())
        })
        .is_some()
    });
}

/// Complete a Kotlin call by attributing one ready atom at a time. Each atom
/// contributes bounds before the next atom's input types are selected.
pub(in crate::walk) fn complete_kotlin_call<'db>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    resumed: bool,
) {
    let hir = Arc::clone(&ctx.bwsm);
    let Some((receiver, method_name, args)) = call_parts(&hir, expr_id) else {
        return;
    };
    if let Some(receiver) = receiver {
        settle_receiver(ctx, expr_id, receiver, method_name, args);
    }
    let atoms = PostponedAtoms::of(ctx, args);
    let nested: Vec<_> = args
        .iter()
        .enumerate()
        .filter_map(|(i, arg)| ctx.kotlin_suspended.contains_key(arg).then_some(i))
        .collect();
    if atoms.is_empty() && nested.is_empty() {
        post_call_args(ctx, expr_id);
        return;
    }
    let receiver_ty = receiver.map(|r| ctx.call_receiver_ty(expr_id, r));
    let callee = callee(ctx, expr_id, receiver, receiver_ty, method_name, args);
    let known: Vec<_> = args
        .iter()
        .map(|&arg| {
            ctx.in_progress
                .expr_tys
                .get(arg)
                .is_some()
                .then(|| ctx.table.resolve_completely(ctx.expr_ty(arg), None, ctx.db))
        })
        .collect();
    let known = crate::walk::unstable_smartcast::declared_members(ctx, args, &known)
        .filter(|declared| callee.takes(ctx, expr_id, args, declared))
        .unwrap_or(known);
    let targets = callee.expected(ctx, expr_id, args, &known);
    let disagreements = callee.disagreements(ctx, expr_id, args, &known);
    let mut agreed: Vec<_> = (0..args.len())
        .map(|i| agreed_expected(&targets.types, &disagreements, i))
        .collect();
    // Where an argument that waits for its target has none yet, a lambda that
    // writes no parameter type and whose inputs are unknown or a suspended
    // nested call, the call chooses its candidate first, and that candidate
    // gives the target.
    let undecided: Vec<_> = (0..args.len())
        .filter(|&i| {
            if nested.contains(&i) {
                return matches!(agreed[i], Expected::Unknown);
            }
            crate::walk::func::takes_inputs_from_target(ctx, args[i])
                && ctx.in_progress.expr_tys.get(args[i]).is_none()
                && !inputs_ready(ctx, args[i], &agreed[i])
        })
        .collect();
    if !undecided.is_empty()
        && let Some(chosen) = callee.chosen(ctx, expr_id, args, &known)
    {
        for i in undecided {
            if let Some(target) = chosen.get(i)
                && (nested.contains(&i) || inputs_ready(ctx, args[i], target))
            {
                agreed[i] = target.clone();
            }
        }
    }
    if args
        .iter()
        .all(|&a| !is_callback_argument(ctx, a) || ctx.in_progress.expr_tys.get(a).is_none())
    {
        let plain = known.iter().copied().flatten();
        let callbacks = args.len() - plain.clone().count();
        crate::walk::implicit_it::record_open_call(ctx, expr_id, plain, callbacks);
    }
    let ready_nested = nested
        .iter()
        .copied()
        .find(|&i| proper_completion_target(ctx, &agreed[i]));
    let ready = ready_nested
        .into_iter()
        .chain(targets.postponed.ready(ctx, args, &agreed))
        .min();
    let selected = match ready {
        Some(i) => Some(i),
        None if !resumed
            && targets.can_suspend
            && ctx.kotlin_resumable_arguments.contains(&expr_id)
            && !proper_completion_target(ctx, ctx.expected())
            && suspend_kotlin_call(ctx, expr_id) =>
        {
            return;
        }
        None => nested
            .first()
            .copied()
            .into_iter()
            .chain(targets.postponed.first())
            .min(),
    };
    let Some(i) = selected else {
        post_call_args(ctx, expr_id);
        return;
    };
    push_post(
        stack,
        PostStep::CompleteKotlinCall {
            expr: expr_id,
            resumed,
        },
    );
    if let Some(facts) = ctx.kotlin_suspended.remove(&args[i]) {
        ctx.kotlin_nested_no_information.remove(&args[i]);
        ctx.open_calls.remove(&args[i]);
        ctx.refinements.save_top();
        ctx.refinements.replace_top(facts);
        if ctx.refinements.has_active_loop() {
            stack.push(Step::CheckLoopReachability(args[i]));
        }
        push_post(stack, PostStep::JoinRefinements);
        stack.push(Step::PopExpected);
        push_post(
            stack,
            PostStep::CompleteKotlinCall {
                expr: args[i],
                resumed: true,
            },
        );
        stack.push(Step::PushExpected(agreed[i].clone()));
    } else {
        sched_child_with_expected(stack, args[i], agreed[i].clone());
    }
}

fn proper_completion_target<'db>(ctx: &InferenceContext<'db>, target: &Expected<'db>) -> bool {
    matches!(target.ty(), Some(InferTy::Resolved(ty))
        if !ty.has_error(ctx.db) && !type_contains_any_postponed(ctx, *ty))
}

/// Propagate an incomplete nested candidate's bounds. Its actual argument
/// attribution and diagnostics resume once the enclosing candidate gives it
/// more information.
fn suspend_kotlin_call<'db>(ctx: &mut InferenceContext<'db>, call: ExprId<'db>) -> bool {
    let before = ctx.in_progress.diagnostics.len();
    post_call_args(ctx, call);
    ctx.in_progress.diagnostics.truncate(before);
    if ctx.nested_calls.contains_key(&call) {
        ctx.kotlin_suspended
            .insert(call, ctx.refinements.snapshot_top());
        true
    } else {
        // This was an attempted suspension; recovery attributes the call
        // again and must own the diagnostics of that final attribution.
        ctx.kotlin_nested_no_information.remove(&call);
        false
    }
}

/// What a Kotlin call passes its arguments to.
enum Callee<'a, 'db> {
    /// A function of this name: a member or an extension of the receiver's
    /// type, or without a receiver, one in scope.
    Function(Option<InferTy<'db>>, &'a str),
    /// A value of a function type, which declares these parameters.
    Value(Vec<Type<'db>>),
}

impl<'db> Callee<'_, 'db> {
    /// What the callee expects of each argument, as far as the types
    /// `known_arg_tys` of the arguments typed so far tell. Empty when it is
    /// no function of the name that takes the arguments.
    fn expected(
        &self,
        ctx: &InferenceContext<'db>,
        expr_id: ExprId<'db>,
        args: &[ExprId<'db>],
        known_arg_tys: &[Option<Type<'db>>],
    ) -> Targets<'db> {
        match self {
            Self::Function(receiver, name) => {
                resolve_call_targets(ctx, expr_id, receiver.as_ref(), name, args, known_arg_tys)
                    .unwrap_or_else(|| Targets::recovery(ctx, args, Vec::new()))
            }
            Self::Value(params) => Targets::recovery(
                ctx,
                args,
                params
                    .iter()
                    .map(|&param| Expected::Type(InferTy::Resolved(param)))
                    .collect(),
            ),
        }
    }

    /// The targets of the one function the call chooses before attributing
    /// its pending lambdas. A value of a function type has no overloads.
    fn chosen(
        &self,
        ctx: &InferenceContext<'db>,
        expr_id: ExprId<'db>,
        args: &[ExprId<'db>],
        known_arg_tys: &[Option<Type<'db>>],
    ) -> Option<Vec<Expected<'db>>> {
        match self {
            Self::Function(receiver, name) => crate::walk::func::chosen_expected_types(
                ctx,
                expr_id,
                receiver.as_ref(),
                name,
                args,
                known_arg_tys,
            ),
            Self::Value(_) => None,
        }
    }

    /// Whether the callee takes arguments of the types `known_arg_tys`, as
    /// far as they are known.
    fn takes(
        &self,
        ctx: &InferenceContext<'db>,
        expr_id: ExprId<'db>,
        args: &[ExprId<'db>],
        known_arg_tys: &[Option<Type<'db>>],
    ) -> bool {
        match self {
            Self::Function(receiver, name) => crate::walk::func::takes_known_args(
                ctx,
                expr_id,
                receiver.as_ref(),
                name,
                args,
                known_arg_tys,
            ),
            Self::Value(params) => {
                let mut checker = crate::subtype_checker::SubtypeChecker::new(ctx.db, ctx.view);
                params
                    .iter()
                    .zip(known_arg_tys)
                    .all(|(&param, known)| known.is_none_or(|ty| checker.is_assignable(ty, param)))
            }
        }
    }
    /// The argument positions at which the functions the call can mean
    /// expect different types.
    fn disagreements(
        &self,
        ctx: &InferenceContext<'db>,
        expr_id: ExprId<'db>,
        args: &[ExprId<'db>],
        known_arg_tys: &[Option<Type<'db>>],
    ) -> Vec<bool> {
        match self {
            Self::Function(receiver, name) => crate::walk::func::positions_candidates_disagree_on(
                ctx,
                expr_id,
                receiver.as_ref(),
                name,
                args,
                known_arg_tys,
            ),
            Self::Value(_) => vec![false; args.len()],
        }
    }
}

/// What the Kotlin call `expr_id` of `name` on `receiver`, of type
/// `receiver_ty`, passes a callback argument to. A call of a value, a name in
/// scope or a property of `receiver`, calls the function its function type
/// describes, or for a class type, its `invoke` operator. A call without a
/// callback argument keeps its receiver and name, since only a callback needs
/// the parameters before it is typed.
fn callee<'a, 'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    receiver_ty: Option<InferTy<'db>>,
    name: &'a str,
    args: &[ExprId<'db>],
) -> Callee<'a, 'db> {
    if crate::walk::flow::is_java(ctx) || !args.iter().any(|&arg| is_callback_argument(ctx, arg)) {
        return Callee::Function(receiver_ty, name);
    }
    let value = match (receiver, &receiver_ty) {
        (None, _) => match crate::walk::implicit_it::implicit_it(ctx, expr_id) {
            Some(it) => {
                crate::walk::implicit_it::callee_type(ctx, expr_id, it).map(InferTy::Resolved)
            }
            None => return Callee::Function(receiver_ty, name),
        },
        (Some(_), Some(InferTy::Resolved(site))) => {
            called_through_receiver(ctx, expr_id, receiver, &receiver_ty, *site, name)
        }
        _ => None,
    };
    let Some(InferTy::Resolved(value)) = value else {
        return Callee::Function(receiver_ty, name);
    };
    match value.kind(ctx.db) {
        // A value none of whose `invoke`s takes the arguments leaves the
        // call to the functions of its name. Without one that takes them,
        // the value is still what the call is judged against.
        TypeKind::Applied { .. }
            if crate::walk::invoke::applicable_so_far(ctx, expr_id, value)
                || !crate::walk::func::function_takes_shape(
                    ctx,
                    expr_id,
                    receiver_ty.as_ref(),
                    name,
                    args,
                ) =>
        {
            Callee::Function(
                Some(InferTy::Resolved(value)),
                ConventionName::Invoke.as_str(),
            )
        }
        // An extension function type takes its receiver before the call's
        // dot or as the first argument.
        TypeKind::Function {
            receiver, params, ..
        } => match receiver {
            Some(own) if args.len() == params.len() + 1 => Callee::Value(
                std::iter::once(*own)
                    .chain(params.iter().copied())
                    .collect(),
            ),
            _ if args.len() == params.len() => Callee::Value(params.to_vec()),
            _ => Callee::Function(receiver_ty, name),
        },
        _ => Callee::Function(receiver_ty, name),
    }
}

impl<'db> super::KotlinCandidate<'db> {
    /// Instantiate the targets of this candidate with its currently known
    /// arguments, retaining the atoms that have not yet been attributed.
    pub(in crate::walk) fn completion_targets(
        ctx: &InferenceContext<'db>,
        signature: &Candidate<'db>,
        call: ExprId<'db>,
        args: &[ExprId<'db>],
        known: &[Option<Type<'db>>],
    ) -> super::Targets<'db> {
        if !args
            .iter()
            .any(|&arg| crate::walk::call::is_callback_argument(ctx, arg))
        {
            return super::Targets {
                types: crate::walk::func::candidate_expected_types(
                    ctx, call, signature, args, known,
                ),
                postponed: super::PostponedAtoms::default(),
                can_suspend: signature.is_generic(),
            };
        }
        let candidate = Self::new(ctx, signature.clone(), Some(call), args, args.len(), &[]);
        super::Targets {
            types: crate::walk::func::candidate_expected_types(
                ctx,
                call,
                &candidate.signature,
                args,
                known,
            ),
            postponed: candidate.postponed,
            can_suspend: candidate.signature.is_generic(),
        }
    }
}
