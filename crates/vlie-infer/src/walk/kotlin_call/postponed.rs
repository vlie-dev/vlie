// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin candidate completion: postpone function literals and callable
//! references until their input types are known.

use std::sync::Arc;

use la_arena::ArenaMap;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_def::InvocationKind;
use vlie_hir::{
    BindingId, Expr, ExprId, FunctionLoc, HirNode, SchemaSources, TypeName, each_child,
};
use vlie_resolve::ResolvedName;
use vlie_salsa::TypeId;
use vlie_types::{InferTy, InferVarId, Type, TypeKind};

use crate::context::{
    CallContractNarrowings, CallableRefMeta, DeferredAssignabilityKind, Expected, InferenceContext,
    Invocation, KotlinInvocationFact, PendingLocalSmartcast, SmartcastDemand, UnstableSmartcast,
    UnstableTypeTest,
};
use crate::infer::{Bound, BoundSource};
use crate::refinements::{FlowNodeId, RefinementCheckpoint};
use crate::walk::NestedCall;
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
fn collect_branch_leaves<'db>(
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
        Some(expected) if !disagree.get(i).copied().unwrap_or(false) => expected.clone(),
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
        clear_call_state(ctx, args[i]);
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

fn clone_unstable_smartcast<'db>(cast: &UnstableSmartcast<'db>) -> UnstableSmartcast<'db> {
    UnstableSmartcast {
        declared: cast.declared,
        report: cast.report.clone(),
    }
}

fn clone_pending_local_smartcast<'db>(
    pending: &PendingLocalSmartcast<'db>,
) -> PendingLocalSmartcast<'db> {
    PendingLocalSmartcast {
        read_expr: pending.read_expr,
        owner: pending.owner,
        binding: pending.binding,
        read: pending.read,
        kind: pending.kind,
        declared: pending.declared,
        narrowed: pending.narrowed,
        recorded_smart_cast: pending.recorded_smart_cast,
        suppress_diagnostic: pending.suppress_diagnostic,
    }
}

fn clone_unstable_type_test<'db>(test: &UnstableTypeTest<'db>) -> UnstableTypeTest<'db> {
    UnstableTypeTest {
        narrowed: test.narrowed,
        demands: test
            .demands
            .iter()
            .map(|demand| match demand {
                SmartcastDemand::Member(cast) => {
                    SmartcastDemand::Member(clone_unstable_smartcast(cast))
                }
                SmartcastDemand::Local(local) => {
                    SmartcastDemand::Local(clone_pending_local_smartcast(local))
                }
            })
            .collect(),
    }
}

fn clone_call_contract_narrowings<'db>(
    narrowings: &CallContractNarrowings<'db>,
) -> CallContractNarrowings<'db> {
    CallContractNarrowings {
        on_true: narrowings.on_true.clone(),
        on_false: narrowings.on_false.clone(),
        on_null: narrowings.on_null.clone(),
        on_not_null: narrowings.on_not_null.clone(),
    }
}

#[derive(Default)]
struct RollbackCounter {
    #[cfg(test)]
    entries: usize,
}

impl RollbackCounter {
    #[inline]
    fn tick(&mut self) {
        #[cfg(test)]
        {
            self.entries += 1;
        }
    }

    #[inline]
    fn commit(self, ctx: &mut InferenceContext<'_>) {
        #[cfg(test)]
        {
            ctx.speculative_rollback_entries += self.entries;
        }
        #[cfg(not(test))]
        let _ = ctx;
    }
}

/// Collect every expression reachable from `call` that a speculative
/// `post_call_args` attempt can mutate: `call` itself, its syntactic
/// descendants (receiver, arguments, nested calls, branching leaves, and
/// callback bodies), plus any enclosing `SafeCall` wrapper and its receiver.
///
/// Work is bounded by the size of `call`'s subtree and never scales with
/// unrelated expressions elsewhere in the enclosing body.
fn call_scope_exprs<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
) -> (Vec<ExprId<'db>>, FxHashSet<ExprId<'db>>) {
    let body = &ctx.bwsm.body;
    let mut visited: FxHashSet<ExprId<'db>> = FxHashSet::default();
    let mut exprs: Vec<ExprId<'db>> = Vec::new();
    let mut stack: Vec<HirNode<'db>> = Vec::new();

    if visited.insert(call) {
        exprs.push(call);
        stack.push(HirNode::Expr(call));
    }
    if let Some(&safe_call) = ctx.safe_call_inner.get(&call) {
        if visited.insert(safe_call) {
            exprs.push(safe_call);
        }
        if let Expr::SafeCall { receiver, .. } = body.exprs[safe_call]
            && visited.insert(receiver)
        {
            exprs.push(receiver);
            stack.push(HirNode::Expr(receiver));
        }
    }

    while let Some(node) = stack.pop() {
        if let HirNode::Expr(expr_id) = node
            && let Expr::SafeCall { receiver, .. } = body.exprs[expr_id]
            && visited.insert(receiver)
        {
            exprs.push(receiver);
            stack.push(HirNode::Expr(receiver));
        }
        each_child(body, node, |child| match child {
            HirNode::Expr(id) => {
                if visited.insert(id) {
                    exprs.push(id);
                    stack.push(child);
                }
            }
            HirNode::Stmt(_) => {
                stack.push(child);
            }
        });
    }

    (exprs, visited)
}

fn snapshot_arena<'db, V: Clone>(
    map: &ArenaMap<ExprId<'db>, V>,
    scope: &[ExprId<'db>],
    counter: &mut RollbackCounter,
) -> Vec<(ExprId<'db>, V)> {
    let mut saved = Vec::new();
    for &expr in scope {
        if let Some(value) = map.get(expr) {
            counter.tick();
            saved.push((expr, value.clone()));
        }
    }
    saved
}

fn restore_arena<'db, V>(
    map: &mut ArenaMap<ExprId<'db>, V>,
    scope: &[ExprId<'db>],
    saved: Vec<(ExprId<'db>, V)>,
    counter: &mut RollbackCounter,
) {
    for &expr in scope {
        if map.get(expr).is_some() {
            map.remove(expr);
            counter.tick();
        }
    }
    for (expr, value) in saved {
        counter.tick();
        map.insert(expr, value);
    }
}

fn snapshot_map<'db, V: Clone>(
    map: &FxHashMap<ExprId<'db>, V>,
    scope: &[ExprId<'db>],
    counter: &mut RollbackCounter,
) -> Vec<(ExprId<'db>, V)> {
    if map.is_empty() {
        return Vec::new();
    }
    let mut saved = Vec::new();
    for &expr in scope {
        if let Some(value) = map.get(&expr) {
            counter.tick();
            saved.push((expr, value.clone()));
        }
    }
    saved
}

fn snapshot_map_with<'db, V>(
    map: &FxHashMap<ExprId<'db>, V>,
    scope: &[ExprId<'db>],
    clone: impl Fn(&V) -> V,
    counter: &mut RollbackCounter,
) -> Vec<(ExprId<'db>, V)> {
    if map.is_empty() {
        return Vec::new();
    }
    let mut saved = Vec::new();
    for &expr in scope {
        if let Some(value) = map.get(&expr) {
            counter.tick();
            saved.push((expr, clone(value)));
        }
    }
    saved
}

fn restore_map<'db, V>(
    map: &mut FxHashMap<ExprId<'db>, V>,
    scope: &[ExprId<'db>],
    saved: Vec<(ExprId<'db>, V)>,
    counter: &mut RollbackCounter,
) {
    if !map.is_empty() {
        for &expr in scope {
            if map.remove(&expr).is_some() {
                counter.tick();
            }
        }
    }
    for (expr, value) in saved {
        counter.tick();
        map.insert(expr, value);
    }
}

fn snapshot_set<'db>(
    set: &FxHashSet<ExprId<'db>>,
    scope: &[ExprId<'db>],
    counter: &mut RollbackCounter,
) -> Vec<ExprId<'db>> {
    if set.is_empty() {
        return Vec::new();
    }
    let mut saved = Vec::new();
    for &expr in scope {
        if set.contains(&expr) {
            counter.tick();
            saved.push(expr);
        }
    }
    saved
}

fn restore_set<'db>(
    set: &mut FxHashSet<ExprId<'db>>,
    scope: &[ExprId<'db>],
    saved: Vec<ExprId<'db>>,
    counter: &mut RollbackCounter,
) {
    if !set.is_empty() {
        for &expr in scope {
            if set.remove(&expr) {
                counter.tick();
            }
        }
    }
    for expr in saved {
        counter.tick();
        set.insert(expr);
    }
}

type KotlinReferenceSite<'db> = (Option<Type<'db>>, bool, SmolStr);

/// Subtree-scoped snapshot of every inference table and flow checkpoint that a
/// speculative `suspend_kotlin_call` attempt can mutate, so a dropped attempt
/// restores the context with zero leaked state in time proportional to the
/// call's subtree rather than the whole body.
struct SavedCallState<'db> {
    scope: Vec<ExprId<'db>>,
    reported: bool,
    reported_extra: Vec<(ExprId<'db>, bool)>,
    deferred_lambdas_len: usize,
    refinements: RefinementCheckpoint<'db>,
    expr_tys: Vec<(ExprId<'db>, InferTy<'db>)>,
    contextual_integer_types: Vec<(ExprId<'db>, Type<'db>)>,
    dispatch_receivers: Vec<(ExprId<'db>, Type<'db>)>,
    dispatch_receiver_types: Vec<(ExprId<'db>, Type<'db>)>,
    schema_sources: Vec<(ExprId<'db>, SchemaSources<'db>)>,
    call_resolutions: Vec<(ExprId<'db>, Option<(TypeId<'db>, u32)>)>,
    call_candidates: Vec<(ExprId<'db>, Vec<ResolvedName<'db>>)>,
    refused_call_candidates: Vec<(ExprId<'db>, Vec<ResolvedName<'db>>)>,
    reported_calls: Vec<ExprId<'db>>,
    path_resolutions: Vec<(ExprId<'db>, ResolvedName<'db>)>,
    field_resolutions: Vec<(ExprId<'db>, Option<(TypeId<'db>, u32)>)>,
    method_ref_resolutions: Vec<(ExprId<'db>, Option<(TypeId<'db>, u32)>)>,
    constructor_resolutions: Vec<(ExprId<'db>, (TypeId<'db>, u32))>,
    delegated_constructors: Vec<(ExprId<'db>, (TypeId<'db>, u32))>,
    invocations: Vec<(ExprId<'db>, Invocation<'db>)>,
    assignment_targets: Vec<(ExprId<'db>, Type<'db>)>,
    raw_method_ref_qualifiers: Vec<(ExprId<'db>, bool)>,
    method_type_args: Vec<(ExprId<'db>, (TypeId<'db>, Vec<Type<'db>>))>,
    type_names: Vec<(ExprId<'db>, TypeName<'db>)>,
    self_recursive_calls: Vec<ExprId<'db>>,
    unstable_smartcasts: Vec<(ExprId<'db>, UnstableSmartcast<'db>)>,
    unstable_type_tests: Vec<(ExprId<'db>, UnstableTypeTest<'db>)>,
    pending_local_smartcasts: Vec<(ExprId<'db>, PendingLocalSmartcast<'db>)>,
    operator_resolutions: Vec<(ExprId<'db>, (TypeId<'db>, u32))>,
    invoked_operators: Vec<(ExprId<'db>, (TypeId<'db>, u32))>,
    value_callees: Vec<(ExprId<'db>, (FunctionLoc<'db>, BindingId<'db>))>,
    smart_casts: Vec<ExprId<'db>>,
    smart_cast_reads: Vec<ExprId<'db>>,
    smart_cast_declared_types: Vec<(ExprId<'db>, (Type<'db>, Type<'db>))>,
    call_arg_targets: Vec<(ExprId<'db>, Vec<(ExprId<'db>, Type<'db>)>)>,
    call_contract_narrowings: Vec<(ExprId<'db>, CallContractNarrowings<'db>)>,
    captured_results: Vec<(ExprId<'db>, Type<'db>)>,
    targeted_calls: Vec<ExprId<'db>>,
    lambda_targets: Vec<(ExprId<'db>, Type<'db>)>,
    java_property_calls: Vec<ExprId<'db>>,
    open_calls: Vec<ExprId<'db>>,
    in_place_closures: Vec<ExprId<'db>>,
    unclassified_closures: Vec<ExprId<'db>>,
    in_place_lambdas: Vec<(ExprId<'db>, InvocationKind)>,
    inline_loop_lambdas: Vec<ExprId<'db>>,
    postponed_consumed_args: Vec<ExprId<'db>>,
    nested_calls: Vec<(ExprId<'db>, NestedCall<'db>)>,
    kotlin_nested_no_information: Vec<(ExprId<'db>, Vec<(usize, SmolStr)>)>,
    kotlin_callable_refs: Vec<(ExprId<'db>, CallableRefMeta)>,
    kotlin_suspended: Vec<(ExprId<'db>, FlowNodeId)>,
    kotlin_joined_lambda_results: Vec<(ExprId<'db>, Vec<Option<ExprId<'db>>>)>,
    kotlin_invocations: Vec<(ExprId<'db>, KotlinInvocationFact<'db>)>,
    intrinsic_signatures: Vec<(ExprId<'db>, Type<'db>)>,
    sam_conversions: Vec<(ExprId<'db>, (Type<'db>, Type<'db>))>,
    kotlin_reference_sites: Vec<(ExprId<'db>, KotlinReferenceSite<'db>)>,
    postponed_branch_results: Vec<ExprId<'db>>,
    inferred_invocations: Vec<ExprId<'db>>,
}

impl<'db> SavedCallState<'db> {
    fn snapshot(ctx: &mut InferenceContext<'db>, call: ExprId<'db>) -> Self {
        let (scope, scope_set) = call_scope_exprs(ctx, call);
        let mut counter = RollbackCounter::default();
        let mut reported_extra = Vec::new();
        if !ctx.postponed_assignability.is_empty() {
            let mut seen_extra = FxHashSet::default();
            for checks in ctx.postponed_assignability.values() {
                for check in checks {
                    if let DeferredAssignabilityKind::Argument(other) = check.kind
                        && !scope_set.contains(&other)
                        && seen_extra.insert(other)
                    {
                        counter.tick();
                        reported_extra
                            .push((other, ctx.in_progress.reported_calls.contains(&other)));
                    }
                }
            }
        }
        let saved = Self {
            reported: ctx.in_progress.reported_calls.contains(&call),
            reported_extra,
            deferred_lambdas_len: ctx.deferred_lambdas.len(),
            refinements: ctx.refinements.checkpoint(),
            expr_tys: snapshot_arena(&ctx.in_progress.expr_tys, &scope, &mut counter),
            contextual_integer_types: snapshot_map(
                &ctx.in_progress.contextual_integer_types,
                &scope,
                &mut counter,
            ),
            dispatch_receivers: snapshot_map(
                &ctx.in_progress.dispatch_receivers,
                &scope,
                &mut counter,
            ),
            dispatch_receiver_types: snapshot_map(
                &ctx.in_progress.dispatch_receiver_types,
                &scope,
                &mut counter,
            ),
            schema_sources: snapshot_map(&ctx.in_progress.schema_sources, &scope, &mut counter),
            call_resolutions: snapshot_arena(
                &ctx.in_progress.call_resolutions,
                &scope,
                &mut counter,
            ),
            call_candidates: snapshot_map(&ctx.in_progress.call_candidates, &scope, &mut counter),
            refused_call_candidates: snapshot_map(
                &ctx.in_progress.refused_call_candidates,
                &scope,
                &mut counter,
            ),
            reported_calls: snapshot_set(&ctx.in_progress.reported_calls, &scope, &mut counter),
            path_resolutions: snapshot_arena(
                &ctx.in_progress.path_resolutions,
                &scope,
                &mut counter,
            ),
            field_resolutions: snapshot_arena(
                &ctx.in_progress.field_resolutions,
                &scope,
                &mut counter,
            ),
            method_ref_resolutions: snapshot_arena(
                &ctx.in_progress.method_ref_resolutions,
                &scope,
                &mut counter,
            ),
            constructor_resolutions: snapshot_map(
                &ctx.in_progress.constructor_resolutions,
                &scope,
                &mut counter,
            ),
            delegated_constructors: snapshot_map(
                &ctx.in_progress.delegated_constructors,
                &scope,
                &mut counter,
            ),
            invocations: snapshot_map(&ctx.in_progress.invocations, &scope, &mut counter),
            assignment_targets: snapshot_map(
                &ctx.in_progress.assignment_targets,
                &scope,
                &mut counter,
            ),
            raw_method_ref_qualifiers: snapshot_map(
                &ctx.in_progress.raw_method_ref_qualifiers,
                &scope,
                &mut counter,
            ),
            method_type_args: snapshot_map(&ctx.in_progress.method_type_args, &scope, &mut counter),
            type_names: snapshot_map(&ctx.in_progress.type_names, &scope, &mut counter),
            self_recursive_calls: snapshot_set(
                &ctx.in_progress.self_recursive_calls,
                &scope,
                &mut counter,
            ),
            unstable_smartcasts: snapshot_map_with(
                &ctx.in_progress.unstable_smartcasts,
                &scope,
                clone_unstable_smartcast,
                &mut counter,
            ),
            unstable_type_tests: snapshot_map_with(
                &ctx.in_progress.unstable_type_tests,
                &scope,
                clone_unstable_type_test,
                &mut counter,
            ),
            pending_local_smartcasts: snapshot_map_with(
                &ctx.in_progress.pending_local_smartcasts,
                &scope,
                clone_pending_local_smartcast,
                &mut counter,
            ),
            operator_resolutions: snapshot_map(&ctx.operator_resolutions, &scope, &mut counter),
            invoked_operators: snapshot_map(&ctx.invoked_operators, &scope, &mut counter),
            value_callees: snapshot_map(&ctx.value_callees, &scope, &mut counter),
            smart_casts: snapshot_set(&ctx.smart_casts, &scope, &mut counter),
            smart_cast_reads: snapshot_set(&ctx.smart_cast_reads, &scope, &mut counter),
            smart_cast_declared_types: snapshot_map(
                &ctx.smart_cast_declared_types,
                &scope,
                &mut counter,
            ),
            call_arg_targets: snapshot_map(&ctx.call_arg_targets, &scope, &mut counter),
            call_contract_narrowings: snapshot_map_with(
                &ctx.call_contract_narrowings,
                &scope,
                clone_call_contract_narrowings,
                &mut counter,
            ),
            captured_results: snapshot_map(&ctx.captured_results, &scope, &mut counter),
            targeted_calls: snapshot_set(&ctx.targeted_calls, &scope, &mut counter),
            lambda_targets: snapshot_map(&ctx.lambda_targets, &scope, &mut counter),
            java_property_calls: snapshot_set(&ctx.java_property_calls, &scope, &mut counter),
            open_calls: snapshot_set(&ctx.open_calls, &scope, &mut counter),
            in_place_closures: snapshot_set(&ctx.in_place_closures, &scope, &mut counter),
            unclassified_closures: snapshot_set(&ctx.unclassified_closures, &scope, &mut counter),
            in_place_lambdas: snapshot_map(&ctx.in_place_lambdas, &scope, &mut counter),
            inline_loop_lambdas: snapshot_set(&ctx.inline_loop_lambdas, &scope, &mut counter),
            postponed_consumed_args: snapshot_set(
                &ctx.postponed_consumed_args,
                &scope,
                &mut counter,
            ),
            nested_calls: snapshot_map(&ctx.nested_calls, &scope, &mut counter),
            kotlin_nested_no_information: snapshot_map(
                &ctx.kotlin_nested_no_information,
                &scope,
                &mut counter,
            ),
            kotlin_callable_refs: snapshot_map(&ctx.kotlin_callable_refs, &scope, &mut counter),
            kotlin_suspended: snapshot_map(&ctx.kotlin_suspended, &scope, &mut counter),
            kotlin_joined_lambda_results: snapshot_map(
                &ctx.kotlin_joined_lambda_results,
                &scope,
                &mut counter,
            ),
            kotlin_invocations: snapshot_map(&ctx.kotlin_invocations, &scope, &mut counter),
            intrinsic_signatures: snapshot_map(&ctx.intrinsic_signatures, &scope, &mut counter),
            sam_conversions: snapshot_map(&ctx.sam_conversions, &scope, &mut counter),
            kotlin_reference_sites: snapshot_map(&ctx.kotlin_reference_sites, &scope, &mut counter),
            postponed_branch_results: snapshot_set(
                &ctx.postponed_branch_results,
                &scope,
                &mut counter,
            ),
            inferred_invocations: snapshot_set(&ctx.inferred_invocations, &scope, &mut counter),
            scope,
        };
        counter.commit(ctx);
        saved
    }

    fn restore(self, ctx: &mut InferenceContext<'db>) {
        let mut counter = RollbackCounter::default();
        let scope = &self.scope;
        ctx.refinements.restore(self.refinements);
        ctx.deferred_lambdas.truncate(self.deferred_lambdas_len);
        restore_arena(
            &mut ctx.in_progress.expr_tys,
            scope,
            self.expr_tys,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.contextual_integer_types,
            scope,
            self.contextual_integer_types,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.dispatch_receivers,
            scope,
            self.dispatch_receivers,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.dispatch_receiver_types,
            scope,
            self.dispatch_receiver_types,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.schema_sources,
            scope,
            self.schema_sources,
            &mut counter,
        );
        restore_arena(
            &mut ctx.in_progress.call_resolutions,
            scope,
            self.call_resolutions,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.call_candidates,
            scope,
            self.call_candidates,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.refused_call_candidates,
            scope,
            self.refused_call_candidates,
            &mut counter,
        );
        restore_set(
            &mut ctx.in_progress.reported_calls,
            scope,
            self.reported_calls,
            &mut counter,
        );
        for (other, was_reported) in self.reported_extra {
            if was_reported {
                if ctx.in_progress.reported_calls.insert(other) {
                    counter.tick();
                }
            } else if ctx.in_progress.reported_calls.remove(&other) {
                counter.tick();
            }
        }
        restore_arena(
            &mut ctx.in_progress.path_resolutions,
            scope,
            self.path_resolutions,
            &mut counter,
        );
        restore_arena(
            &mut ctx.in_progress.field_resolutions,
            scope,
            self.field_resolutions,
            &mut counter,
        );
        restore_arena(
            &mut ctx.in_progress.method_ref_resolutions,
            scope,
            self.method_ref_resolutions,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.constructor_resolutions,
            scope,
            self.constructor_resolutions,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.delegated_constructors,
            scope,
            self.delegated_constructors,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.invocations,
            scope,
            self.invocations,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.assignment_targets,
            scope,
            self.assignment_targets,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.raw_method_ref_qualifiers,
            scope,
            self.raw_method_ref_qualifiers,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.method_type_args,
            scope,
            self.method_type_args,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.type_names,
            scope,
            self.type_names,
            &mut counter,
        );
        restore_set(
            &mut ctx.in_progress.self_recursive_calls,
            scope,
            self.self_recursive_calls,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.unstable_smartcasts,
            scope,
            self.unstable_smartcasts,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.unstable_type_tests,
            scope,
            self.unstable_type_tests,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.pending_local_smartcasts,
            scope,
            self.pending_local_smartcasts,
            &mut counter,
        );
        restore_map(
            &mut ctx.operator_resolutions,
            scope,
            self.operator_resolutions,
            &mut counter,
        );
        restore_map(
            &mut ctx.invoked_operators,
            scope,
            self.invoked_operators,
            &mut counter,
        );
        restore_map(
            &mut ctx.value_callees,
            scope,
            self.value_callees,
            &mut counter,
        );
        restore_set(&mut ctx.smart_casts, scope, self.smart_casts, &mut counter);
        restore_set(
            &mut ctx.smart_cast_reads,
            scope,
            self.smart_cast_reads,
            &mut counter,
        );
        restore_map(
            &mut ctx.smart_cast_declared_types,
            scope,
            self.smart_cast_declared_types,
            &mut counter,
        );
        restore_map(
            &mut ctx.call_arg_targets,
            scope,
            self.call_arg_targets,
            &mut counter,
        );
        restore_map(
            &mut ctx.call_contract_narrowings,
            scope,
            self.call_contract_narrowings,
            &mut counter,
        );
        restore_map(
            &mut ctx.captured_results,
            scope,
            self.captured_results,
            &mut counter,
        );
        restore_set(
            &mut ctx.targeted_calls,
            scope,
            self.targeted_calls,
            &mut counter,
        );
        restore_map(
            &mut ctx.lambda_targets,
            scope,
            self.lambda_targets,
            &mut counter,
        );
        restore_set(
            &mut ctx.java_property_calls,
            scope,
            self.java_property_calls,
            &mut counter,
        );
        restore_set(&mut ctx.open_calls, scope, self.open_calls, &mut counter);
        restore_set(
            &mut ctx.in_place_closures,
            scope,
            self.in_place_closures,
            &mut counter,
        );
        restore_set(
            &mut ctx.unclassified_closures,
            scope,
            self.unclassified_closures,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_place_lambdas,
            scope,
            self.in_place_lambdas,
            &mut counter,
        );
        restore_set(
            &mut ctx.inline_loop_lambdas,
            scope,
            self.inline_loop_lambdas,
            &mut counter,
        );
        restore_set(
            &mut ctx.postponed_consumed_args,
            scope,
            self.postponed_consumed_args,
            &mut counter,
        );
        restore_map(
            &mut ctx.nested_calls,
            scope,
            self.nested_calls,
            &mut counter,
        );
        restore_map(
            &mut ctx.kotlin_nested_no_information,
            scope,
            self.kotlin_nested_no_information,
            &mut counter,
        );
        restore_map(
            &mut ctx.kotlin_callable_refs,
            scope,
            self.kotlin_callable_refs,
            &mut counter,
        );
        restore_map(
            &mut ctx.kotlin_suspended,
            scope,
            self.kotlin_suspended,
            &mut counter,
        );
        restore_map(
            &mut ctx.kotlin_joined_lambda_results,
            scope,
            self.kotlin_joined_lambda_results,
            &mut counter,
        );
        restore_map(
            &mut ctx.kotlin_invocations,
            scope,
            self.kotlin_invocations,
            &mut counter,
        );
        restore_map(
            &mut ctx.intrinsic_signatures,
            scope,
            self.intrinsic_signatures,
            &mut counter,
        );
        restore_map(
            &mut ctx.sam_conversions,
            scope,
            self.sam_conversions,
            &mut counter,
        );
        restore_map(
            &mut ctx.kotlin_reference_sites,
            scope,
            self.kotlin_reference_sites,
            &mut counter,
        );
        restore_set(
            &mut ctx.postponed_branch_results,
            scope,
            self.postponed_branch_results,
            &mut counter,
        );
        restore_set(
            &mut ctx.inferred_invocations,
            scope,
            self.inferred_invocations,
            &mut counter,
        );
        counter.commit(ctx);
    }
}

fn clear_call_state<'db>(ctx: &mut InferenceContext<'db>, call: ExprId<'db>) {
    ctx.in_progress.expr_tys.remove(call);
    ctx.in_progress.reported_calls.remove(&call);
    ctx.in_progress.call_candidates.remove(&call);
    ctx.in_progress.refused_call_candidates.remove(&call);
    ctx.in_progress.call_resolutions.remove(call);
    ctx.in_progress.method_type_args.remove(&call);
    ctx.in_progress.constructor_resolutions.remove(&call);
    ctx.in_progress.delegated_constructors.remove(&call);
    ctx.in_progress.dispatch_receivers.remove(&call);
    ctx.in_progress.dispatch_receiver_types.remove(&call);
    ctx.in_progress.field_resolutions.remove(call);
    ctx.in_progress.path_resolutions.remove(call);
    ctx.in_progress.schema_sources.remove(&call);
    ctx.in_progress.self_recursive_calls.remove(&call);
    ctx.in_progress.invocations.remove(&call);
    ctx.invoked_operators.remove(&call);
    ctx.operator_resolutions.remove(&call);
    ctx.value_callees.remove(&call);
    ctx.call_arg_targets.remove(&call);
    ctx.call_contract_narrowings.remove(&call);
    ctx.captured_results.remove(&call);
    ctx.kotlin_invocations.remove(&call);
    ctx.intrinsic_signatures.remove(&call);
    ctx.inferred_invocations.remove(&call);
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
    let saved = SavedCallState::snapshot(ctx, call);
    clear_call_state(ctx, call);
    ctx.pcla.begin_trial();
    let suspended = ctx
        .typed_if_chosen(|ctx| {
            post_call_args(ctx, call);
            ctx.nested_calls.contains_key(&call).then_some(())
        })
        .is_some();
    ctx.in_progress.diagnostics.truncate(before);
    crate::walk::pcla::finish_trial(ctx, suspended);
    if suspended {
        // Diagnostics emitted during speculative suspension were truncated, so
        // `reported_calls` must not suppress later diagnostics on resumption.
        if saved.reported {
            ctx.in_progress.reported_calls.insert(call);
        } else {
            ctx.in_progress.reported_calls.remove(&call);
        }
        ctx.kotlin_suspended
            .insert(call, ctx.refinements.freeze_point());
        true
    } else {
        // This was an attempted suspension; recovery attributes the call
        // again and must own the diagnostics and resolution state of that
        // final attribution.
        saved.restore(ctx);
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
                postponed: PostponedAtoms::default(),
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
            postponed: PostponedAtoms::of(ctx, args),
            can_suspend: candidate.signature.is_generic(),
        }
    }
}

#[cfg(test)]
mod tests {
    use rowan::{TextRange, TextSize};
    use smol_str::SmolStr;
    use vlie_common::{Diagnostic, DiagnosticKind};
    use vlie_def::InvocationKind;
    use vlie_hir::{Expr, SchemaSources, Stmt, TypeName};
    use vlie_resolve::ResolvedName;
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
    use vlie_types::{InferTy, Nullability, Type, TypeKind};

    use super::{SavedCallState, clear_call_state, suspend_kotlin_call};
    use crate::context::{
        CallContractNarrowings, CallableRefMeta, DeferredLambda, InferenceContext, Invocation,
        KotlinInvocationFact, PendingLocalSmartcast, SmartcastDemand, UnstableSmartcast,
        UnstableTypeTest,
    };
    use crate::refinements::{LocalRead, NarrowTarget, Narrowing};
    use crate::walk::call::post_call_args;

    #[test]
    fn rejected_suspend_kotlin_call_restores_all_state_without_trace() {
        let mut db = TestDb::new();
        let (sf, file_id) = db.add_kotlin(
            "import kotlin.contracts.contract
             class Box<T>
             class Holder(var prop: String?)
             class Host {
                 private fun sink(b: Box<Int>, cb: () -> Unit) = 1
             }
             fun <T> makeBox(): Box<T> = null!!
             fun checkNotNullStr(s: String?) {
                 contract {
                     returns() implies (s != null)
                 }
             }
             fun test(host: Host, h: Holder, s: String?) {
                 host.sink(makeBox()) { h.prop = null }
                 checkNotNullStr(s)
             }",
        );
        db.seal_workspace();
        let db = db.db();
        let imports = vlie_resolve::file_import_map(db, sf);
        let (func, body) = vlie_hir::file_functions(db, sf)
            .into_iter()
            .find_map(|f| {
                let body = vlie_hir::function_body(db, f);
                let has_sink = body.body.exprs.iter().any(
                    |(_, e)| matches!(e, Expr::Call { method_name, .. } if method_name == "sink"),
                );
                has_sink.then_some((f, body))
            })
            .expect("test function");

        let (sink_call, host_expr, make_box_call) = body
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| match e {
                Expr::Call {
                    receiver: Some(host_expr),
                    method_name,
                    args,
                    ..
                } if method_name == "sink" => Some((id, *host_expr, args[0])),
                _ => None,
            })
            .expect("sink call");
        let (contract_call, s_arg_expr) = body
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| match e {
                Expr::Call {
                    method_name, args, ..
                } if method_name == "checkNotNullStr" => Some((id, args[0])),
                _ => None,
            })
            .expect("contract call");
        let h_binding = body
            .body
            .bindings
            .iter()
            .find_map(|(id, b)| (b.name == "h").then_some(id))
            .expect("h binding");
        let s_binding = body
            .body
            .bindings
            .iter()
            .find_map(|(id, b)| (b.name == "s").then_some(id))
            .expect("s binding");

        let mut ctx = InferenceContext::new(db, func, body, imports);
        let host_tid = vlie_def::resolve_type_id_from(db, file_id, "", "Host").expect("Host type");
        let host_ty = Type::new(
            db,
            TypeKind::Applied {
                base: host_tid,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let nullable_string = crate::kotlin_view::builtin(db, ctx.view, "String").or_null(db);
        ctx.in_progress
            .record_expr(host_expr, InferTy::Resolved(host_ty));
        ctx.in_progress
            .record_expr(s_arg_expr, InferTy::Resolved(nullable_string));

        // Attribute `makeBox()` as a nested generic argument so it sits in
        // `ctx.nested_calls` waiting for the enclosing call.
        post_call_args(&mut ctx, make_box_call);
        assert!(
            ctx.nested_calls.contains_key(&make_box_call),
            "makeBox() must populate ctx.nested_calls before the speculative trial"
        );

        // Seed a flow narrowing that the escaping lambda `{ h.prop = null }`
        // invalidates during `post_call_args(sink_call)`.
        let h_prop = NarrowTarget::qualified(
            NarrowTarget::Local(h_binding),
            [SmolStr::new_static("prop")],
        );
        let s_target = NarrowTarget::Local(s_binding);
        ctx.refinements.narrow_target(&h_prop, Narrowing::NotNull);
        assert!(ctx.refinements.has_narrowing(&h_prop));
        assert!(!ctx.refinements.has_narrowing(&s_target));

        let make_box_ty_before = ctx.in_progress.expr_tys.get(make_box_call).cloned();
        let nested_before = ctx.nested_calls.len();
        let diag_before = ctx.in_progress.diagnostics.len();
        let reads_before = ctx.implicit_returns_read_snapshot();

        // Real rejected suspension on `host.sink(makeBox()) { h.prop = null }`:
        // `Host.sink` is non-generic, private, has an omitted return type,
        // completes `makeBox()`, and has an escaping callback writing `h.prop`.
        assert!(!suspend_kotlin_call(&mut ctx, sink_call));
        assert!(ctx.in_progress.expr_tys.get(sink_call).is_none());
        assert_eq!(
            ctx.in_progress.expr_tys.get(make_box_call),
            make_box_ty_before.as_ref()
        );
        assert!(ctx.in_progress.call_resolutions.get(sink_call).is_none());
        assert!(
            !ctx.in_progress
                .method_type_args
                .contains_key(&make_box_call)
        );
        assert!(ctx.nested_calls.contains_key(&make_box_call));
        assert_eq!(ctx.nested_calls.len(), nested_before);
        assert!(ctx.refinements.has_narrowing(&h_prop));
        assert_eq!(ctx.in_progress.diagnostics.len(), diag_before);
        assert_eq!(ctx.implicit_returns_read_snapshot(), reads_before);

        // Real rejected suspension on `checkNotNullStr(s)`: its return contract
        // narrows `s != null`, which must be completely rolled back.
        assert!(!suspend_kotlin_call(&mut ctx, contract_call));
        assert!(ctx.in_progress.expr_tys.get(contract_call).is_none());
        assert!(
            ctx.in_progress
                .call_resolutions
                .get(contract_call)
                .is_none()
        );
        assert!(
            ctx.in_progress
                .path_resolutions
                .get(contract_call)
                .is_none()
        );
        assert!(!ctx.refinements.has_narrowing(&s_target));
        assert!(ctx.refinements.has_narrowing(&h_prop));

        // Prove non-vacuity: running `post_call_args` without rollback mutates
        // expression types, `nested_calls`, `refinements` (both invalidation
        // and return contracts), `diagnostics`, and `implicit_returns_read`.
        post_call_args(&mut ctx, sink_call);
        assert!(ctx.in_progress.expr_tys.get(sink_call).is_some());
        assert!(!ctx.nested_calls.contains_key(&make_box_call));
        assert!(!ctx.refinements.has_narrowing(&h_prop));
        assert!(ctx.in_progress.diagnostics.len() > diag_before);
        assert!(ctx.implicit_returns_read_snapshot().len() > reads_before.len());

        post_call_args(&mut ctx, contract_call);
        assert!(ctx.refinements.has_narrowing(&s_target));
    }

    fn rejected_suspension_work(preceding_calls: usize) -> usize {
        use std::fmt::Write as _;

        let mut source = String::from("fun sink(a: Int): Int = a\nfun test(x: Int) {\n");
        for i in 0..preceding_calls {
            let _ = writeln!(source, "    val v{i} = sink(x)");
        }
        source.push_str("    sink(x)\n}\n");

        let mut db = TestDb::new();
        let (sf, file_id) = db.add_kotlin(&source);
        db.seal_workspace();
        let db = db.db();
        let imports = vlie_resolve::file_import_map(db, sf);
        let (func, body) = vlie_hir::file_functions(db, sf)
            .into_iter()
            .find_map(|f| {
                let body = vlie_hir::function_body(db, f);
                let has_sink = body.body.exprs.iter().any(
                    |(_, e)| matches!(e, Expr::Call { method_name, .. } if method_name == "sink"),
                );
                has_sink.then_some((f, body))
            })
            .expect("test function");

        let body_expr = body.body.body_expr.expect("body expr");
        let Expr::Block { stmts, tail, .. } = &body.body.exprs[body_expr] else {
            panic!("expected block body");
        };
        let target_call = tail.unwrap_or_else(|| {
            match body.body.stmts[*stmts.last().expect("trailing call statement")] {
                Stmt::Expr(expr) => expr,
                _ => panic!("expected trailing expression statement"),
            }
        });
        let Expr::Call { args, .. } = &body.body.exprs[target_call] else {
            panic!("expected trailing sink(x) call");
        };
        let target_arg = args[0];

        let mut ctx = InferenceContext::new(db, func, body, imports);
        let int_ty = InferTy::Resolved(crate::kotlin_view::builtin(db, ctx.view, "Int"));
        let dummy_resolved = ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 0,
        };

        // Pre-populate whole-body tables for every preceding expression outside
        // the 2-node target call so whole-body cloning would scale O(N).
        let all_exprs: Vec<_> = ctx.bwsm.body.exprs.iter().map(|(id, _)| id).collect();
        for expr in all_exprs {
            if expr == target_call || expr == target_arg {
                continue;
            }
            ctx.in_progress.record_expr(expr, int_ty.clone());
            ctx.in_progress.call_resolutions.insert(expr, None);
            ctx.in_progress
                .call_candidates
                .insert(expr, vec![dummy_resolved.clone()]);
            ctx.in_progress
                .path_resolutions
                .insert(expr, dummy_resolved.clone());
            ctx.smart_casts.insert(expr);
            ctx.targeted_calls.insert(expr);
            ctx.open_calls.insert(expr);
        }
        ctx.in_progress.record_expr(target_arg, int_ty.clone());

        ctx.speculative_rollback_entries = 0;
        let suspended = suspend_kotlin_call(&mut ctx, target_call);
        assert!(!suspended);
        assert!(ctx.in_progress.expr_tys.get(target_call).is_none());
        assert_eq!(ctx.in_progress.expr_tys.get(target_arg), Some(&int_ty));
        assert!(ctx.in_progress.expr_tys.iter().count() >= preceding_calls);
        ctx.speculative_rollback_entries
    }

    #[test]
    fn speculative_rollback_work_is_bounded_by_call_subtree() {
        let small = rejected_suspension_work(2);
        let large = rejected_suspension_work(50);
        assert!(small > 0, "counter must record real rollback work");
        assert!(
            large < 64,
            "expected subtree-bounded rollback work (< 64 entries) for 2-node call, got {large}"
        );
        assert_eq!(
            small, large,
            "rollback work for a 2-node call must be independent of preceding body size"
        );
    }

    #[test]
    fn saved_call_state_snapshot_and_restore_preserves_and_reverts_all_fields() {
        let mut db = TestDb::new();
        let (sf, file_id) = db.add_kotlin(
            "fun sink(a: Int): Int = a
             fun test(x: Int) {
                 val keep = 1
                 sink(x)
             }",
        );
        db.seal_workspace();
        let db = db.db();
        let imports = vlie_resolve::file_import_map(db, sf);
        let (func, body) = vlie_hir::file_functions(db, sf)
            .into_iter()
            .find_map(|f| {
                let body = vlie_hir::function_body(db, f);
                let has_sink = body.body.exprs.iter().any(
                    |(_, e)| matches!(e, Expr::Call { method_name, .. } if method_name == "sink"),
                );
                has_sink.then_some((f, body))
            })
            .expect("test function");

        let (call_expr, arg_expr) = body
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| match e {
                Expr::Call {
                    method_name, args, ..
                } if method_name == "sink" => Some((id, args[0])),
                _ => None,
            })
            .expect("sink(x) call");
        let sibling_expr = body
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| {
                (id != call_expr && id != arg_expr && matches!(e, Expr::Literal(_))).then_some(id)
            })
            .expect("sibling expression outside call scope");
        let binding = body
            .body
            .bindings
            .iter()
            .next()
            .map(|(id, _)| id)
            .expect("parameter binding");
        let root_scope = body.scopes.root;

        let mut ctx = InferenceContext::new(db, func, body, imports);
        let owner = TypeId::new(
            db,
            DeclOrigin::Source(file_id),
            FqName::new(
                SmolStr::new_static(""),
                vec![SmolStr::new_static("C")].into_boxed_slice(),
            ),
        );
        let int_ty = crate::kotlin_view::builtin(db, ctx.view, "Int");
        let err_ty = Type::new_error(db);
        let dummy_resolved = ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 0,
        };
        let make_diag = || {
            Diagnostic::new(
                DiagnosticKind::KTypeMismatch,
                TextRange::new(TextSize::new(0), TextSize::new(1)),
            )
        };
        let make_unstable = |ty| UnstableSmartcast {
            declared: ty,
            report: make_diag(),
        };
        let make_pending = |expr, ty| PendingLocalSmartcast {
            read_expr: expr,
            owner: func,
            binding,
            read: LocalRead {
                body: func,
                expr,
                scope: root_scope,
                at: TextSize::new(0),
                narrowed: Some(ty),
            },
            kind: DiagnosticKind::KCapturedVariableSmartcastImpossible,
            declared: ty,
            narrowed: ty,
            recorded_smart_cast: true,
            suppress_diagnostic: false,
        };
        let make_test = |ty| UnstableTypeTest {
            narrowed: ty,
            demands: smallvec::smallvec![SmartcastDemand::Member(make_unstable(ty))],
        };
        let make_invocation = |idx| Invocation {
            polymorphic_signature: false,
            member: (owner, idx),
            vararg_element: None,
            method_type_params: None,
            signature_parameters: None,
            signature_result: None,
            unchecked_args: Vec::new(),
            unchecked_bound: false,
        };
        let make_kt_invocation = |idx| KotlinInvocationFact {
            member: (owner, idx),
            is_constructor: false,
            vararg_element: None,
            signature_parameters: None,
            signature_result: None,
            extension_receiver: None,
            suspend: false,
            awaits_completion: false,
        };
        let make_contract = || CallContractNarrowings {
            on_true: vec![(NarrowTarget::Local(binding), Narrowing::NotNull)],
            on_false: Vec::new(),
            on_null: Vec::new(),
            on_not_null: Vec::new(),
        };
        let make_nested = |expr| crate::walk::NestedCall {
            call: expr,
            owner,
            declared_bounds: Vec::new(),
            pairs: vec![(int_ty, int_ty)],
            joined: Vec::new(),
            ret: int_ty,
            throws: Vec::new(),
            exact: Vec::new(),
            recorded: Vec::new(),
            pending: Vec::new(),
        };
        let make_schema = || SchemaSources {
            schema: owner,
            columns: Box::new([]),
        };
        let freeze_point = ctx.refinements.freeze_point();

        // Pre-populate every live field on `arg_expr` (inside call scope) and
        // `sibling_expr` (outside call scope) so restore must preserve both.
        for &pre in &[arg_expr, sibling_expr] {
            ctx.in_progress.record_expr(pre, InferTy::Resolved(int_ty));
            ctx.in_progress.contextual_integer_types.insert(pre, int_ty);
            ctx.in_progress.dispatch_receivers.insert(pre, int_ty);
            ctx.in_progress.dispatch_receiver_types.insert(pre, int_ty);
            ctx.in_progress.schema_sources.insert(pre, make_schema());
            ctx.in_progress
                .call_resolutions
                .insert(pre, Some((owner, 1)));
            ctx.in_progress
                .call_candidates
                .insert(pre, vec![dummy_resolved.clone()]);
            ctx.in_progress
                .refused_call_candidates
                .insert(pre, vec![dummy_resolved.clone()]);
            ctx.in_progress.reported_calls.insert(pre);
            ctx.in_progress
                .path_resolutions
                .insert(pre, dummy_resolved.clone());
            ctx.in_progress
                .field_resolutions
                .insert(pre, Some((owner, 2)));
            ctx.in_progress
                .method_ref_resolutions
                .insert(pre, Some((owner, 3)));
            ctx.in_progress
                .constructor_resolutions
                .insert(pre, (owner, 4));
            ctx.in_progress
                .delegated_constructors
                .insert(pre, (owner, 5));
            ctx.in_progress.invocations.insert(pre, make_invocation(6));
            ctx.in_progress.assignment_targets.insert(pre, int_ty);
            ctx.in_progress.raw_method_ref_qualifiers.insert(pre, true);
            ctx.in_progress
                .method_type_args
                .insert(pre, (owner, vec![int_ty]));
            ctx.in_progress
                .type_names
                .insert(pre, TypeName::Type(owner));
            ctx.in_progress.self_recursive_calls.insert(pre);
            ctx.in_progress
                .unstable_smartcasts
                .insert(pre, make_unstable(int_ty));
            ctx.in_progress
                .unstable_type_tests
                .insert(pre, make_test(int_ty));
            ctx.in_progress
                .pending_local_smartcasts
                .insert(pre, make_pending(pre, int_ty));
            ctx.operator_resolutions.insert(pre, (owner, 7));
            ctx.invoked_operators.insert(pre, (owner, 8));
            ctx.value_callees.insert(pre, (func, binding));
            ctx.smart_casts.insert(pre);
            ctx.smart_cast_reads.insert(pre);
            ctx.smart_cast_declared_types.insert(pre, (int_ty, int_ty));
            ctx.call_arg_targets.insert(pre, vec![(arg_expr, int_ty)]);
            ctx.call_contract_narrowings.insert(pre, make_contract());
            ctx.captured_results.insert(pre, int_ty);
            ctx.targeted_calls.insert(pre);
            ctx.lambda_targets.insert(pre, int_ty);
            ctx.java_property_calls.insert(pre);
            ctx.open_calls.insert(pre);
            ctx.in_place_closures.insert(pre);
            ctx.unclassified_closures.insert(pre);
            ctx.in_place_lambdas
                .insert(pre, InvocationKind::ExactlyOnce);
            ctx.inline_loop_lambdas.insert(pre);
            ctx.postponed_consumed_args.insert(pre);
            ctx.nested_calls.insert(pre, make_nested(arg_expr));
            ctx.kotlin_nested_no_information
                .insert(pre, vec![(0, SmolStr::new_static("T"))]);
            ctx.kotlin_callable_refs.insert(
                pre,
                CallableRefMeta {
                    property_mutable: Some(false),
                    adapted: true,
                    accepts_nullable_receiver: true,
                },
            );
            ctx.kotlin_suspended.insert(pre, freeze_point);
            ctx.kotlin_joined_lambda_results
                .insert(pre, vec![Some(arg_expr)]);
            ctx.kotlin_invocations.insert(pre, make_kt_invocation(9));
            ctx.intrinsic_signatures.insert(pre, int_ty);
            ctx.sam_conversions.insert(pre, (int_ty, int_ty));
            ctx.kotlin_reference_sites
                .insert(pre, (Some(int_ty), false, SmolStr::new_static("f")));
            ctx.postponed_branch_results.insert(pre);
            ctx.inferred_invocations.insert(pre);
        }

        let saved = SavedCallState::snapshot(&mut ctx, call_expr);
        clear_call_state(&mut ctx, call_expr);

        // Speculatively remove every preexisting `arg_expr` entry and write
        // speculative entries on `call_expr` across all 53 live fields.
        ctx.in_progress.expr_tys.remove(arg_expr);
        ctx.in_progress.contextual_integer_types.remove(&arg_expr);
        ctx.in_progress.dispatch_receivers.remove(&arg_expr);
        ctx.in_progress.dispatch_receiver_types.remove(&arg_expr);
        ctx.in_progress.schema_sources.remove(&arg_expr);
        ctx.in_progress.call_resolutions.remove(arg_expr);
        ctx.in_progress.call_candidates.remove(&arg_expr);
        ctx.in_progress.refused_call_candidates.remove(&arg_expr);
        ctx.in_progress.reported_calls.remove(&arg_expr);
        ctx.in_progress.path_resolutions.remove(arg_expr);
        ctx.in_progress.field_resolutions.remove(arg_expr);
        ctx.in_progress.method_ref_resolutions.remove(arg_expr);
        ctx.in_progress.constructor_resolutions.remove(&arg_expr);
        ctx.in_progress.delegated_constructors.remove(&arg_expr);
        ctx.in_progress.invocations.remove(&arg_expr);
        ctx.in_progress.assignment_targets.remove(&arg_expr);
        ctx.in_progress.raw_method_ref_qualifiers.remove(&arg_expr);
        ctx.in_progress.method_type_args.remove(&arg_expr);
        ctx.in_progress.type_names.remove(&arg_expr);
        ctx.in_progress.self_recursive_calls.remove(&arg_expr);
        ctx.in_progress.unstable_smartcasts.remove(&arg_expr);
        ctx.in_progress.unstable_type_tests.remove(&arg_expr);
        ctx.in_progress.pending_local_smartcasts.remove(&arg_expr);
        ctx.operator_resolutions.remove(&arg_expr);
        ctx.invoked_operators.remove(&arg_expr);
        ctx.value_callees.remove(&arg_expr);
        ctx.smart_casts.remove(&arg_expr);
        ctx.smart_cast_reads.remove(&arg_expr);
        ctx.smart_cast_declared_types.remove(&arg_expr);
        ctx.call_arg_targets.remove(&arg_expr);
        ctx.call_contract_narrowings.remove(&arg_expr);
        ctx.captured_results.remove(&arg_expr);
        ctx.targeted_calls.remove(&arg_expr);
        ctx.lambda_targets.remove(&arg_expr);
        ctx.java_property_calls.remove(&arg_expr);
        ctx.open_calls.remove(&arg_expr);
        ctx.in_place_closures.remove(&arg_expr);
        ctx.unclassified_closures.remove(&arg_expr);
        ctx.in_place_lambdas.remove(&arg_expr);
        ctx.inline_loop_lambdas.remove(&arg_expr);
        ctx.postponed_consumed_args.remove(&arg_expr);
        ctx.nested_calls.remove(&arg_expr);
        ctx.kotlin_nested_no_information.remove(&arg_expr);
        ctx.kotlin_callable_refs.remove(&arg_expr);
        ctx.kotlin_suspended.remove(&arg_expr);
        ctx.kotlin_joined_lambda_results.remove(&arg_expr);
        ctx.kotlin_invocations.remove(&arg_expr);
        ctx.intrinsic_signatures.remove(&arg_expr);
        ctx.sam_conversions.remove(&arg_expr);
        ctx.kotlin_reference_sites.remove(&arg_expr);
        ctx.postponed_branch_results.remove(&arg_expr);
        ctx.inferred_invocations.remove(&arg_expr);

        ctx.in_progress
            .record_expr(call_expr, InferTy::Resolved(err_ty));
        ctx.in_progress
            .contextual_integer_types
            .insert(call_expr, err_ty);
        ctx.in_progress.dispatch_receivers.insert(call_expr, err_ty);
        ctx.in_progress
            .dispatch_receiver_types
            .insert(call_expr, err_ty);
        ctx.in_progress
            .schema_sources
            .insert(call_expr, make_schema());
        ctx.in_progress
            .call_resolutions
            .insert(call_expr, Some((owner, 10)));
        ctx.in_progress
            .call_candidates
            .insert(call_expr, vec![dummy_resolved.clone()]);
        ctx.in_progress
            .refused_call_candidates
            .insert(call_expr, vec![dummy_resolved.clone()]);
        ctx.in_progress.reported_calls.insert(call_expr);
        ctx.in_progress
            .path_resolutions
            .insert(call_expr, dummy_resolved.clone());
        ctx.in_progress
            .field_resolutions
            .insert(call_expr, Some((owner, 11)));
        ctx.in_progress
            .method_ref_resolutions
            .insert(call_expr, Some((owner, 12)));
        ctx.in_progress
            .constructor_resolutions
            .insert(call_expr, (owner, 13));
        ctx.in_progress
            .delegated_constructors
            .insert(call_expr, (owner, 14));
        ctx.in_progress
            .invocations
            .insert(call_expr, make_invocation(15));
        ctx.in_progress.assignment_targets.insert(call_expr, err_ty);
        ctx.in_progress
            .raw_method_ref_qualifiers
            .insert(call_expr, false);
        ctx.in_progress
            .method_type_args
            .insert(call_expr, (owner, vec![err_ty]));
        ctx.in_progress
            .type_names
            .insert(call_expr, TypeName::ClassLiteral(owner));
        ctx.in_progress.self_recursive_calls.insert(call_expr);
        ctx.in_progress
            .unstable_smartcasts
            .insert(call_expr, make_unstable(err_ty));
        ctx.in_progress
            .unstable_type_tests
            .insert(call_expr, make_test(err_ty));
        ctx.in_progress
            .pending_local_smartcasts
            .insert(call_expr, make_pending(call_expr, err_ty));
        ctx.operator_resolutions.insert(call_expr, (owner, 16));
        ctx.invoked_operators.insert(call_expr, (owner, 17));
        ctx.value_callees.insert(call_expr, (func, binding));
        ctx.smart_casts.insert(call_expr);
        ctx.smart_cast_reads.insert(call_expr);
        ctx.smart_cast_declared_types
            .insert(call_expr, (err_ty, err_ty));
        ctx.call_arg_targets
            .insert(call_expr, vec![(call_expr, err_ty)]);
        ctx.call_contract_narrowings
            .insert(call_expr, make_contract());
        ctx.captured_results.insert(call_expr, err_ty);
        ctx.targeted_calls.insert(call_expr);
        ctx.lambda_targets.insert(call_expr, err_ty);
        ctx.java_property_calls.insert(call_expr);
        ctx.open_calls.insert(call_expr);
        ctx.in_place_closures.insert(call_expr);
        ctx.unclassified_closures.insert(call_expr);
        ctx.in_place_lambdas
            .insert(call_expr, InvocationKind::AtLeastOnce);
        ctx.inline_loop_lambdas.insert(call_expr);
        ctx.postponed_consumed_args.insert(call_expr);
        ctx.nested_calls.insert(call_expr, make_nested(call_expr));
        ctx.kotlin_nested_no_information
            .insert(call_expr, vec![(1, SmolStr::new_static("U"))]);
        ctx.kotlin_callable_refs.insert(
            call_expr,
            CallableRefMeta {
                property_mutable: None,
                adapted: false,
                accepts_nullable_receiver: false,
            },
        );
        ctx.kotlin_suspended.insert(call_expr, freeze_point);
        ctx.kotlin_joined_lambda_results
            .insert(call_expr, vec![None]);
        ctx.kotlin_invocations
            .insert(call_expr, make_kt_invocation(18));
        ctx.intrinsic_signatures.insert(call_expr, err_ty);
        ctx.sam_conversions.insert(call_expr, (err_ty, err_ty));
        ctx.kotlin_reference_sites
            .insert(call_expr, (None, true, SmolStr::new_static("g")));
        ctx.postponed_branch_results.insert(call_expr);
        ctx.inferred_invocations.insert(call_expr);
        ctx.deferred_lambdas.push(DeferredLambda {
            expr_id: call_expr,
            visit_count: 1,
            entry: freeze_point,
        });
        ctx.refinements
            .narrow_target(&NarrowTarget::Local(binding), Narrowing::NotNull);

        saved.restore(&mut ctx);

        // 1. Every speculative entry on `call_expr` must be gone.
        assert!(ctx.in_progress.expr_tys.get(call_expr).is_none());
        assert!(
            !ctx.in_progress
                .contextual_integer_types
                .contains_key(&call_expr)
        );
        assert!(!ctx.in_progress.dispatch_receivers.contains_key(&call_expr));
        assert!(
            !ctx.in_progress
                .dispatch_receiver_types
                .contains_key(&call_expr)
        );
        assert!(!ctx.in_progress.schema_sources.contains_key(&call_expr));
        assert!(ctx.in_progress.call_resolutions.get(call_expr).is_none());
        assert!(!ctx.in_progress.call_candidates.contains_key(&call_expr));
        assert!(
            !ctx.in_progress
                .refused_call_candidates
                .contains_key(&call_expr)
        );
        assert!(!ctx.in_progress.reported_calls.contains(&call_expr));
        assert!(ctx.in_progress.path_resolutions.get(call_expr).is_none());
        assert!(ctx.in_progress.field_resolutions.get(call_expr).is_none());
        assert!(
            ctx.in_progress
                .method_ref_resolutions
                .get(call_expr)
                .is_none()
        );
        assert!(
            !ctx.in_progress
                .constructor_resolutions
                .contains_key(&call_expr)
        );
        assert!(
            !ctx.in_progress
                .delegated_constructors
                .contains_key(&call_expr)
        );
        assert!(!ctx.in_progress.invocations.contains_key(&call_expr));
        assert!(!ctx.in_progress.assignment_targets.contains_key(&call_expr));
        assert!(
            !ctx.in_progress
                .raw_method_ref_qualifiers
                .contains_key(&call_expr)
        );
        assert!(!ctx.in_progress.method_type_args.contains_key(&call_expr));
        assert!(!ctx.in_progress.type_names.contains_key(&call_expr));
        assert!(!ctx.in_progress.self_recursive_calls.contains(&call_expr));
        assert!(!ctx.in_progress.unstable_smartcasts.contains_key(&call_expr));
        assert!(!ctx.in_progress.unstable_type_tests.contains_key(&call_expr));
        assert!(
            !ctx.in_progress
                .pending_local_smartcasts
                .contains_key(&call_expr)
        );
        assert!(!ctx.operator_resolutions.contains_key(&call_expr));
        assert!(!ctx.invoked_operators.contains_key(&call_expr));
        assert!(!ctx.value_callees.contains_key(&call_expr));
        assert!(!ctx.smart_casts.contains(&call_expr));
        assert!(!ctx.smart_cast_reads.contains(&call_expr));
        assert!(!ctx.smart_cast_declared_types.contains_key(&call_expr));
        assert!(!ctx.call_arg_targets.contains_key(&call_expr));
        assert!(!ctx.call_contract_narrowings.contains_key(&call_expr));
        assert!(!ctx.captured_results.contains_key(&call_expr));
        assert!(!ctx.targeted_calls.contains(&call_expr));
        assert!(!ctx.lambda_targets.contains_key(&call_expr));
        assert!(!ctx.java_property_calls.contains(&call_expr));
        assert!(!ctx.open_calls.contains(&call_expr));
        assert!(!ctx.in_place_closures.contains(&call_expr));
        assert!(!ctx.unclassified_closures.contains(&call_expr));
        assert!(!ctx.in_place_lambdas.contains_key(&call_expr));
        assert!(!ctx.inline_loop_lambdas.contains(&call_expr));
        assert!(!ctx.postponed_consumed_args.contains(&call_expr));
        assert!(!ctx.nested_calls.contains_key(&call_expr));
        assert!(!ctx.kotlin_nested_no_information.contains_key(&call_expr));
        assert!(!ctx.kotlin_callable_refs.contains_key(&call_expr));
        assert!(!ctx.kotlin_suspended.contains_key(&call_expr));
        assert!(!ctx.kotlin_joined_lambda_results.contains_key(&call_expr));
        assert!(!ctx.kotlin_invocations.contains_key(&call_expr));
        assert!(!ctx.intrinsic_signatures.contains_key(&call_expr));
        assert!(!ctx.sam_conversions.contains_key(&call_expr));
        assert!(!ctx.kotlin_reference_sites.contains_key(&call_expr));
        assert!(!ctx.postponed_branch_results.contains(&call_expr));
        assert!(!ctx.inferred_invocations.contains(&call_expr));
        assert!(ctx.deferred_lambdas.is_empty());
        assert!(!ctx.refinements.has_narrowing(&NarrowTarget::Local(binding)));

        // 2. Every preexisting entry on both `arg_expr` (in-scope) and
        //    `sibling_expr` (out-of-scope) must be intact.
        for &pre in &[arg_expr, sibling_expr] {
            assert_eq!(
                ctx.in_progress.expr_tys.get(pre),
                Some(&InferTy::Resolved(int_ty))
            );
            assert_eq!(
                ctx.in_progress.contextual_integer_types.get(&pre),
                Some(&int_ty)
            );
            assert_eq!(ctx.in_progress.dispatch_receivers.get(&pre), Some(&int_ty));
            assert_eq!(
                ctx.in_progress.dispatch_receiver_types.get(&pre),
                Some(&int_ty)
            );
            assert!(ctx.in_progress.schema_sources.contains_key(&pre));
            assert_eq!(
                ctx.in_progress.call_resolutions.get(pre),
                Some(&Some((owner, 1)))
            );
            assert!(ctx.in_progress.call_candidates.contains_key(&pre));
            assert!(ctx.in_progress.refused_call_candidates.contains_key(&pre));
            assert!(ctx.in_progress.reported_calls.contains(&pre));
            assert_eq!(
                ctx.in_progress.path_resolutions.get(pre),
                Some(&dummy_resolved)
            );
            assert_eq!(
                ctx.in_progress.field_resolutions.get(pre),
                Some(&Some((owner, 2)))
            );
            assert_eq!(
                ctx.in_progress.method_ref_resolutions.get(pre),
                Some(&Some((owner, 3)))
            );
            assert_eq!(
                ctx.in_progress.constructor_resolutions.get(&pre),
                Some(&(owner, 4))
            );
            assert_eq!(
                ctx.in_progress.delegated_constructors.get(&pre),
                Some(&(owner, 5))
            );
            assert_eq!(
                ctx.in_progress.invocations.get(&pre).map(|i| i.member),
                Some((owner, 6))
            );
            assert_eq!(ctx.in_progress.assignment_targets.get(&pre), Some(&int_ty));
            assert_eq!(
                ctx.in_progress.raw_method_ref_qualifiers.get(&pre),
                Some(&true)
            );
            assert_eq!(
                ctx.in_progress.method_type_args.get(&pre),
                Some(&(owner, vec![int_ty]))
            );
            assert!(ctx.in_progress.type_names.contains_key(&pre));
            assert!(ctx.in_progress.self_recursive_calls.contains(&pre));
            assert_eq!(
                ctx.in_progress
                    .unstable_smartcasts
                    .get(&pre)
                    .map(|u| u.declared),
                Some(int_ty)
            );
            assert_eq!(
                ctx.in_progress
                    .unstable_type_tests
                    .get(&pre)
                    .map(|t| t.narrowed),
                Some(int_ty)
            );
            assert_eq!(
                ctx.in_progress
                    .pending_local_smartcasts
                    .get(&pre)
                    .map(|p| p.declared),
                Some(int_ty)
            );
            assert_eq!(ctx.operator_resolutions.get(&pre), Some(&(owner, 7)));
            assert_eq!(ctx.invoked_operators.get(&pre), Some(&(owner, 8)));
            assert_eq!(ctx.value_callees.get(&pre), Some(&(func, binding)));
            assert!(ctx.smart_casts.contains(&pre));
            assert!(ctx.smart_cast_reads.contains(&pre));
            assert_eq!(
                ctx.smart_cast_declared_types.get(&pre),
                Some(&(int_ty, int_ty))
            );
            assert_eq!(
                ctx.call_arg_targets.get(&pre),
                Some(&vec![(arg_expr, int_ty)])
            );
            assert_eq!(
                ctx.call_contract_narrowings
                    .get(&pre)
                    .map(|c| c.on_true.len()),
                Some(1)
            );
            assert_eq!(ctx.captured_results.get(&pre), Some(&int_ty));
            assert!(ctx.targeted_calls.contains(&pre));
            assert_eq!(ctx.lambda_targets.get(&pre), Some(&int_ty));
            assert!(ctx.java_property_calls.contains(&pre));
            assert!(ctx.open_calls.contains(&pre));
            assert!(ctx.in_place_closures.contains(&pre));
            assert!(ctx.unclassified_closures.contains(&pre));
            assert_eq!(
                ctx.in_place_lambdas.get(&pre),
                Some(&InvocationKind::ExactlyOnce)
            );
            assert!(ctx.inline_loop_lambdas.contains(&pre));
            assert!(ctx.postponed_consumed_args.contains(&pre));
            assert!(ctx.nested_calls.contains_key(&pre));
            assert_eq!(
                ctx.kotlin_nested_no_information.get(&pre),
                Some(&vec![(0, SmolStr::new_static("T"))])
            );
            assert!(
                ctx.kotlin_callable_refs
                    .get(&pre)
                    .is_some_and(|m| m.adapted)
            );
            assert_eq!(ctx.kotlin_suspended.get(&pre), Some(&freeze_point));
            assert_eq!(
                ctx.kotlin_joined_lambda_results.get(&pre),
                Some(&vec![Some(arg_expr)])
            );
            assert_eq!(
                ctx.kotlin_invocations.get(&pre).map(|k| k.member),
                Some((owner, 9))
            );
            assert_eq!(ctx.intrinsic_signatures.get(&pre), Some(&int_ty));
            assert_eq!(ctx.sam_conversions.get(&pre), Some(&(int_ty, int_ty)));
            assert_eq!(
                ctx.kotlin_reference_sites.get(&pre),
                Some(&(Some(int_ty), false, SmolStr::new_static("f")))
            );
            assert!(ctx.postponed_branch_results.contains(&pre));
            assert!(ctx.inferred_invocations.contains(&pre));
        }
    }
}
