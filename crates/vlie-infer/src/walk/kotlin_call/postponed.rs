// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin candidate completion: postpone function literals and callable
//! references until their input types are known.

use std::sync::Arc;

use vlie_hir::{Expr, ExprId};
use vlie_types::{InferTy, InferVarId, Type, TypeKind};

use crate::context::{Expected, InferenceContext};
use crate::infer::{Bound, BoundSource};
use crate::walk::call::{
    is_callback_argument, post_call_args, register_kotlin_lambda_args, type_contains_any_postponed,
};
use crate::walk::candidate::Candidate;
use crate::walk::drive::{PostStep, Step, push_post, sched_child_with_expected};

use super::callee::{CallSite, callee};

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

    /// The atom to attribute when none has known input types: a function
    /// literal passed where a type variable stands, which needs none, or else
    /// the first. kotlinc gives such a literal a function type of its own
    /// before it forces another atom
    /// (`transformToAtomWithNewFunctionExpectedType`), so in
    /// `with(block = {}, receiver = { 1 })` the second literal decides the
    /// receiver of the first.
    pub(in crate::walk) fn forced<'db>(
        &self,
        ctx: &InferenceContext<'db>,
        args: &[ExprId<'db>],
        targets: &[Expected<'db>],
    ) -> Option<usize> {
        let stands_for_variable = |&&i: &&usize| {
            matches!(ctx.bwsm.body.exprs[args[i]], Expr::Lambda { .. })
                && targets.get(i).is_some_and(|target| {
                    matches!(target, Expected::Type(InferTy::Resolved(ty))
                        if matches!(ty.kind(ctx.db), TypeKind::InferVar { .. }))
                })
        };
        self.0
            .iter()
            .find(stands_for_variable)
            .or_else(|| self.0.first())
            .copied()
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
            _ => match super::super::func::function_type(*ty, ctx) {
                Some(sam) => (sam.receiver, sam.params),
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
    /// Body variables fixed by attribution of the corresponding callback.
    pub(in crate::walk) input_fixations: Vec<(ExprId<'db>, InferVarId, Type<'db>)>,
    /// Callback inputs whose lookup representative is known but whose final type remains open.
    pub(in crate::walk) input_views: Vec<crate::walk::func::CallbackInputView<'db>>,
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
            input_fixations: Vec::new(),
            input_views: Vec::new(),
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

/// Collect the leaf value expressions of a Kotlin branching expression (`if`,
/// `when`, `try`, `?:`, blocks) together with whether each leaf sits on the
/// nullable left-hand side of an Elvis (`?:`) operator, regardless of whether
/// any leaf still remains in `ctx.nested_calls`. Returns `None` when `expr` is
/// not a branching expression.
pub(in crate::walk) fn collect_branch_leaves<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<Vec<(ExprId<'db>, bool)>> {
    if super::super::flow::is_java(ctx) {
        return None;
    }
    let is_branch = |e: ExprId<'db>| {
        matches!(
            ctx.bwsm.body.exprs[e],
            Expr::If {
                else_branch: Some(_),
                ..
            } | Expr::Match { .. }
                | Expr::Try { .. }
                | Expr::Elvis { .. }
                | Expr::Block { tail: Some(_), .. }
                | Expr::Annotated { .. }
        )
    };
    if !is_branch(expr) {
        return None;
    }
    let mut leaves = Vec::new();
    let mut stack = vec![(expr, false)];
    let mut visited = rustc_hash::FxHashSet::default();
    while let Some((cur, nullable)) = stack.pop() {
        if !visited.insert(cur) {
            continue;
        }
        match &ctx.bwsm.body.exprs[cur] {
            Expr::If {
                then_branch,
                else_branch: Some(other),
                ..
            } => {
                stack.push((*other, nullable));
                stack.push((*then_branch, nullable));
            }
            Expr::Match { arms, .. } => {
                for arm in arms.iter().rev() {
                    stack.push((arm.body, nullable));
                }
            }
            Expr::Try { body, catches, .. } => {
                for catch in catches.iter().rev() {
                    stack.push((catch.body, nullable));
                }
                stack.push((*body, nullable));
            }
            Expr::Elvis { expr, fallback } => {
                stack.push((*fallback, nullable));
                stack.push((*expr, true));
            }
            Expr::Block { tail: Some(t), .. } => {
                stack.push((*t, nullable));
            }
            Expr::Annotated { expr: inner, .. } => {
                stack.push((*inner, nullable));
            }
            _ => {
                leaves.push((cur, nullable));
            }
        }
    }
    (!leaves.is_empty()).then_some(leaves)
}

/// Collect the leaf value expressions of a Kotlin branching expression (`if`,
/// `when`, `try`, `?:`, blocks) when at least one leaf still holds a partially
/// completed nested call in `ctx.nested_calls`.
pub(in crate::walk) fn branch_results<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<Vec<(ExprId<'db>, bool)>> {
    if ctx.nested_calls.is_empty() || ctx.nested_calls.contains_key(&expr) {
        return None;
    }
    let leaves = collect_branch_leaves(ctx, expr)?;
    leaves
        .iter()
        .any(|(leaf, _)| ctx.nested_calls.contains_key(leaf))
        .then_some(leaves)
}

/// Whether `expr` is a Kotlin branching expression holding at least one
/// partially completed nested call in `ctx.nested_calls`.
pub(in crate::walk) fn has_nested_branch_call<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> bool {
    branch_results(ctx, expr).is_some()
}

/// The attributed portion of an argument that joins the enclosing candidate's
/// bound set. Each local lambda result contributes its invocation problem or
/// its own type, preserving the call's result constraints before a LUB forms.
pub(in crate::walk) fn joint_argument<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
    formal: Type<'db>,
) -> Option<super::super::solve::JoinedKind<'db>> {
    use super::super::solve::{BranchResult, JoinedKind, JoinedLambda, LambdaResult};
    if let Some(call) = ctx.nested_calls.get(&arg) {
        return Some(JoinedKind::Call(Box::new(call.clone())));
    }
    if let Some(leaves) = branch_results(ctx, arg) {
        let branches = leaves
            .into_iter()
            .map(|(leaf, nullable_target)| {
                let value = match ctx.nested_calls.get(&leaf) {
                    Some(call) => LambdaResult::Call(Box::new(call.clone())),
                    None => LambdaResult::Type(super::super::overload::arg_type(
                        ctx,
                        &ctx.expr_ty(leaf),
                    )),
                };
                BranchResult {
                    value,
                    nullable_target,
                }
            })
            .collect();
        return Some(JoinedKind::Branches(branches));
    }
    let values = ctx.kotlin_joined_lambda_results.get(&arg)?;
    super::super::call::callback_return_type(ctx, formal)?;
    let results = values
        .iter()
        .map(|value| match value {
            Some(value) => {
                if let Some(call) = ctx.nested_calls.get(value) {
                    LambdaResult::Call(Box::new(call.clone()))
                } else if let Some(leaves) = branch_results(ctx, *value) {
                    let branches: Box<[BranchResult<'db>]> = leaves
                        .into_iter()
                        .map(|(leaf, nullable_target)| {
                            let val = match ctx.nested_calls.get(&leaf) {
                                Some(call) => LambdaResult::Call(Box::new(call.clone())),
                                None => LambdaResult::Type(super::super::overload::arg_type(
                                    ctx,
                                    &ctx.expr_ty(leaf),
                                )),
                            };
                            BranchResult {
                                value: val,
                                nullable_target,
                            }
                        })
                        .collect();
                    LambdaResult::Branches(branches)
                } else {
                    LambdaResult::Type(super::super::overload::arg_type(ctx, &ctx.expr_ty(*value)))
                }
            }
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
                .any(|ty| ty.as_ref().is_some_and(|ty| !ty.is_var())) =>
        {
            match ctx.expr_ty(arg) {
                InferTy::Resolved(ty) => match ty.kind(ctx.db) {
                    TypeKind::Function {
                        params: fn_params, ..
                    } if fn_params.len() == param_types.len() => Some(
                        fn_params
                            .iter()
                            .zip(param_types.iter())
                            .map(|(&p, written)| {
                                if written.as_ref().is_some_and(|ty| !ty.is_var()) {
                                    p
                                } else {
                                    Type::new_error(ctx.db)
                                }
                            })
                            .collect(),
                    ),
                    _ => None,
                },
                _ => None,
            }
        }
        _ => None,
    };
    Some(JoinedKind::Lambda(JoinedLambda { params, results }))
}

/// Whether a result of `lambda` is a call left incomplete for the enclosing
/// call to complete ([`joint_argument`]).
pub(in crate::walk) fn has_incomplete_result<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
) -> bool {
    ctx.kotlin_joined_lambda_results
        .get(&lambda)
        .is_some_and(|results| {
            results
                .iter()
                .flatten()
                .any(|&result| is_incomplete_result(ctx, result))
        })
}

/// Whether the result `expr` of a lambda is an incomplete call or a branching
/// expression with one.
pub(in crate::walk) fn is_incomplete_result<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> bool {
    ctx.nested_calls.contains_key(&expr) || has_nested_branch_call(ctx, expr)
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
        let raw_ret = super::super::call::substitute_type_params(ctx, call.owner, call.ret, &types);
        let ret = crate::infer::kotlin::approximate_exit_captures(ctx.db, ctx.view, raw_ret);
        let stored_types: Vec<_> = types
            .iter()
            .map(|&t| crate::infer::kotlin::approximate_exit_captures(ctx.db, ctx.view, t))
            .collect();
        ctx.in_progress
            .method_type_args
            .insert(*expr, (call.owner, stored_types));
        ctx.in_progress.record_expr(*expr, InferTy::Resolved(ret));
    }
    let hir = Arc::clone(&ctx.bwsm);
    for call in std::iter::once(root).chain(solution.nested.iter().map(|(expr, _)| *expr)) {
        match &hir.body.exprs[call] {
            Expr::Call { args, .. } => {
                for &arg in args {
                    refresh_lambda_result(ctx, arg);
                    refresh_branch_expr(ctx, arg);
                }
            }
            expr => {
                if let Some(arg) = crate::walk::convention_argument(expr) {
                    refresh_lambda_result(ctx, arg);
                    refresh_branch_expr(ctx, arg);
                }
            }
        }
    }
}

pub(in crate::walk) fn refresh_branch_expr<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
) {
    let Some(leaves) = collect_branch_leaves(ctx, expr) else {
        return;
    };
    let mut ty: Option<Type<'db>> = None;
    for (leaf, nullable_lhs) in leaves {
        let leaf_ty = super::super::overload::arg_type(ctx, &ctx.expr_ty(leaf));
        if leaf_ty.has_error(ctx.db) {
            continue;
        }
        let contrib = if nullable_lhs {
            crate::kotlin_view::non_null(ctx.db, ctx.view, leaf_ty)
        } else {
            leaf_ty
        };
        ty = Some(match ty {
            Some(prev) => {
                crate::SubtypeChecker::new(ctx.db, ctx.view).common_supertype(prev, contrib)
            }
            None => contrib,
        });
    }
    if let Some(resolved) = ty {
        ctx.in_progress
            .record_expr(expr, InferTy::Resolved(resolved));
    }
}

fn refresh_lambda_result<'db>(ctx: &mut InferenceContext<'db>, lambda: ExprId<'db>) {
    let Some(values) = ctx.kotlin_joined_lambda_results.get(&lambda).cloned() else {
        return;
    };
    for value in values.iter().flatten() {
        refresh_branch_expr(ctx, *value);
    }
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
        let facts = ctx.refinements.freeze_point();
        ctx.callee_facts.insert(expr_id, facts);
    }
    let receiver_ty = receiver.map(|r| ctx.access_receiver_ty(expr_id, r));
    register_kotlin_lambda_args(ctx, expr_id, args, receiver_ty.as_ref());
    let no_known_args = vec![None; args.len()];
    let site = CallSite {
        expr_id,
        receiver,
        name: method_name,
        args,
        known_args: &no_known_args,
        no_known_args: &no_known_args,
    };
    let callee = callee(ctx, &site, receiver_ty);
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
    let receiver_ty = receiver.map(|r| ctx.access_receiver_ty(expr_id, r));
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
    let site = CallSite {
        expr_id,
        receiver,
        name: method_name,
        args,
        known_args: &known,
        no_known_args: &vec![None; args.len()],
    };
    let callee = callee(ctx, &site, receiver_ty);
    let declared = crate::walk::unstable_smartcast::declared_members(ctx, args, &known)
        .filter(|declared| callee.takes(ctx, expr_id, args, declared));
    let known = declared.as_ref().unwrap_or(&known);
    let targets = callee.expected(ctx, expr_id, args, known);
    let disagreements = callee.disagreements(ctx, expr_id, args, known);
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
        && let Some(chosen) = callee.chosen(ctx, expr_id, args, known)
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
            .chain(targets.postponed.forced(ctx, args, &agreed))
            .min(),
    };
    let Some(i) = selected else {
        post_call_args(ctx, expr_id);
        return;
    };
    for (arg, id, ty) in targets.input_fixations {
        if arg == args[i] && inputs_ready(ctx, arg, &agreed[i]) {
            super::super::call::record_postponed_bindings(
                ctx,
                arg,
                vec![(id, Bound::equal(ty, BoundSource::Receiver))],
            );
            ctx.pcla.complete(&[(id, ty)]);
        }
    }
    push_post(
        stack,
        PostStep::CompleteKotlinCall {
            expr: expr_id,
            resumed,
        },
    );
    if let Some(view) = targets
        .input_views
        .into_iter()
        .find(|view| view.arg == args[i])
        && inputs_ready(ctx, args[i], &agreed[i])
    {
        agreed[i] = if matches!(agreed[i], Expected::CallbackInputs(_))
            && let Some((receiver, params, suspend)) =
                crate::walk::func::callback_input_shape(ctx, &view.target)
        {
            Expected::CallbackInputs(Arc::new(crate::context::CallbackInputs {
                receiver,
                params: params.into_boxed_slice(),
                suspend,
            }))
        } else {
            view.target
        };
        ctx.pcla.push_input_view(view.representatives);
        push_post(stack, PostStep::EndCallbackInputView);
    }
    if let Some(facts) = ctx.kotlin_suspended.remove(&args[i]) {
        ctx.kotlin_nested_no_information.remove(&args[i]);
        ctx.open_calls.remove(&args[i]);
        ctx.refinements.defer_continuation();
        ctx.refinements.follow_point(facts);
        push_post(stack, PostStep::JoinRefinements(args[i]));
        stack.push(Step::CheckFlowReachability(args[i]));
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
    ctx.pcla.begin_trial();
    post_call_args(ctx, call);
    ctx.in_progress.diagnostics.truncate(before);
    let suspended = ctx.nested_calls.contains_key(&call);
    crate::walk::pcla::finish_trial(ctx, suspended);
    if suspended {
        ctx.kotlin_suspended
            .insert(call, ctx.refinements.freeze_point());
        true
    } else {
        // This was an attempted suspension; recovery attributes the call
        // again and must own the diagnostics of that final attribution.
        ctx.kotlin_nested_no_information.remove(&call);
        false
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
            let instantiated = crate::walk::func::candidate_target_instantiation(
                ctx, call, signature, args, known,
            );
            return super::Targets {
                types: instantiated.types,
                input_fixations: instantiated.input_fixations,
                input_views: instantiated.input_views,
                postponed: super::PostponedAtoms::default(),
                can_suspend: signature.is_generic(),
            };
        }
        let candidate = Self::new(ctx, signature.clone(), Some(call), args, args.len(), &[]);
        let instantiated = crate::walk::func::candidate_target_instantiation(
            ctx,
            call,
            &candidate.signature,
            args,
            known,
        );
        super::Targets {
            types: instantiated.types,
            input_fixations: instantiated.input_fixations,
            input_views: instantiated.input_views,
            postponed: candidate.postponed,
            can_suspend: candidate.signature.is_generic(),
        }
    }
}
