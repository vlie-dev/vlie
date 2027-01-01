// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin candidate completion: postpone function literals and callable
//! references until their input types are known.

use std::sync::Arc;

use la_arena::ArenaMap;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_binary_declarations::InvocationKind;
use vlie_hir_queries::{
    BindingId, Expr, ExprId, FunctionLoc, HirNode, SchemaSources, TypeName, each_child,
};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, InferVarId, Type, TypeKind};

use vlie_inference_constraints::{Bound, BoundSource};
use vlie_inference_context::context::{
    CallContractNarrowings, CallableRefMeta, DeferredAssignabilityKind, Expected, InferenceContext,
    Invocation, KotlinInvocationFact, PendingLocalSmartcast, SmartcastDemand, UnstableSmartcast,
    UnstableTypeTest,
};
use vlie_inference_context::expression_walk::{
    PostStep, Step, push_post, sched_child_with_expected,
};
use vlie_inference_context::state::Candidate;
use vlie_inference_context::state::NestedCall;
use vlie_inference_context::utils::type_contains_any_postponed;
use vlie_inference_receiver_lookup::call_site::is_callback_argument;
use vlie_inference_flow_attribution_kotlin::loop_control_facts::register_kotlin_lambda_args;
use vlie_inference_flow_facts::{FlowNodeId, RefinementCheckpoint};

use crate::kotlin_call_callee::{CallSite, callee};

/// The argument positions still waiting for attribution on a call candidate.
#[derive(Default)]
pub struct PostponedAtoms(Vec<usize>);

impl PostponedAtoms {
    /// Collect the candidate's unfinished function-literal arguments.
    pub fn of<'db>(ctx: &InferenceContext<'db>, args: &[ExprId<'db>]) -> Self {
        Self(
            args.iter()
                .enumerate()
                .filter_map(|(i, &arg)| {
                    (vlie_inference_receiver_lookup::call_site::is_callback_argument(ctx, arg)
                        && ctx.in_progress.expr_tys.get(arg).is_none())
                    .then_some(i)
                })
                .collect(),
        )
    }

    /// Whether all atoms have been attributed.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The first atom with known input types, if any.
    pub fn ready<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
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
    pub fn forced<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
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
        !ty.has_error(ctx.db)
            && !vlie_inference_context::utils::type_contains_any_postponed(ctx, ty)
    };
    if matches!(ctx.bwsm.body.exprs[arg], Expr::MethodRef { .. }) {
        let Some((receiver, params)) =
            vlie_inference_references_kotlin::callable_ref_mod::expected_callable_inputs(
                ctx, target,
            )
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
            _ => {
                match vlie_inference_overload_applicability::functional_descriptors::function_type(
                    *ty, ctx,
                ) {
                    Some(sam) => (sam.receiver, sam.params),
                    None => return false,
                }
            }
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
pub struct Targets<'db> {
    /// Projected expected types in the call's argument order.
    pub types: Vec<Expected<'db>>,
    /// Body variables fixed by attribution of the corresponding callback.
    pub input_fixations: Vec<(ExprId<'db>, InferVarId, Type<'db>)>,
    /// Callback inputs whose lookup representative is known but whose final type remains open.
    pub input_views:
        Vec<vlie_inference_receiver_lookup::callback_signatures::CallbackInputView<'db>>,
    /// Atoms whose bodies have yet to be attributed.
    pub postponed: PostponedAtoms,
    /// A unique generic candidate can propagate its pending atoms to an enclosing call.
    pub can_suspend: bool,
}

impl<'db> Targets<'db> {
    /// Targets for a function value, SAM constructor, or unresolved callee.
    pub fn recovery<Walk: vlie_inference_context::ExprWalk<'db>>(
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
pub fn lambda_tail<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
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
    if vlie_inference_context::utils::is_java(ctx) {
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
pub fn branch_results<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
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
pub fn has_nested_branch_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> bool {
    branch_results::<Walk>(ctx, expr).is_some()
}

/// The attributed portion of an argument that joins the enclosing candidate's
/// bound set. Each local lambda result contributes its invocation problem or
/// its own type, preserving the call's result constraints before a LUB forms.
pub fn joint_argument<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
    formal: Type<'db>,
) -> Option<vlie_inference_context::state::JoinedKind<'db>> {
    use vlie_inference_context::state::{BranchResult, JoinedKind, JoinedLambda, LambdaResult};
    if let Some(call) = ctx.nested_calls.get(&arg) {
        return Some(JoinedKind::Call(Box::new(call.clone())));
    }
    if let Some(leaves) = branch_results::<Walk>(ctx, arg) {
        let branches = leaves
            .into_iter()
            .map(|(leaf, nullable_target)| {
                let value = match ctx.nested_calls.get(&leaf) {
                    Some(call) => LambdaResult::Call(Box::new(call.clone())),
                    None => LambdaResult::Type(
                        vlie_inference_receiver_lookup::overload_inputs::arg_type(
                            ctx,
                            &ctx.expr_ty(leaf),
                        ),
                    ),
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
    vlie_inference_references_kotlin::qualified_call_candidates::callback_return_type(ctx, formal)?;
    let results = values
        .iter()
        .map(|value| match value {
            Some(value) => {
                if let Some(call) = ctx.nested_calls.get(value) {
                    LambdaResult::Call(Box::new(call.clone()))
                } else if let Some(leaves) = branch_results::<Walk>(ctx, *value) {
                    let branches: Box<[BranchResult<'db>]> = leaves
                        .into_iter()
                        .map(|(leaf, nullable_target)| {
                            let val = match ctx.nested_calls.get(&leaf) {
                                Some(call) => LambdaResult::Call(Box::new(call.clone())),
                                None => LambdaResult::Type(
                                    vlie_inference_receiver_lookup::overload_inputs::arg_type(
                                        ctx,
                                        &ctx.expr_ty(leaf),
                                    ),
                                ),
                            };
                            BranchResult {
                                value: val,
                                nullable_target,
                            }
                        })
                        .collect();
                    LambdaResult::Branches(branches)
                } else {
                    LambdaResult::Type(vlie_inference_receiver_lookup::overload_inputs::arg_type(
                        ctx,
                        &ctx.expr_ty(*value),
                    ))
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
pub fn has_incomplete_result<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
) -> bool {
    ctx.kotlin_joined_lambda_results
        .get(&lambda)
        .is_some_and(|results| {
            results
                .iter()
                .flatten()
                .any(|&result| is_incomplete_result::<Walk>(ctx, result))
        })
}

/// Whether the result `expr` of a lambda is an incomplete call or a branching
/// expression with one.
pub fn is_incomplete_result<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> bool {
    ctx.nested_calls.contains_key(&expr) || has_nested_branch_call::<Walk>(ctx, expr)
}

/// Record the nested invocations' instantiations and any containing lambda
/// result types from the completed joint system without rewalking their bodies.
pub fn record_nested<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    root: ExprId<'db>,
    solution: &vlie_inference_overload_applicability::call_constraints::Solution<'db>,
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
        let raw_ret = vlie_inference_context::utils::substitute_type_params(
            ctx, call.owner, call.ret, &types,
        );
        let ret =
            vlie_inference_constraints_kotlin::approximate_exit_captures(ctx.db, ctx.view, raw_ret);
        let stored_types: Vec<_> = types
            .iter()
            .map(|&t| {
                vlie_inference_constraints_kotlin::approximate_exit_captures(ctx.db, ctx.view, t)
            })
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
                    refresh_lambda_result::<Walk>(ctx, arg);
                    refresh_branch_expr::<Walk>(ctx, arg);
                }
            }
            expr => {
                if let Some(arg) = vlie_inference_context::utils::convention_argument(expr) {
                    refresh_lambda_result::<Walk>(ctx, arg);
                    refresh_branch_expr::<Walk>(ctx, arg);
                }
            }
        }
    }
}

/// Refresh branch expr.
pub fn refresh_branch_expr<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
) {
    let Some(leaves) = collect_branch_leaves(ctx, expr) else {
        return;
    };
    let mut ty: Option<Type<'db>> = None;
    for (leaf, nullable_lhs) in leaves {
        let leaf_ty =
            vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &ctx.expr_ty(leaf));
        if leaf_ty.has_error(ctx.db) {
            continue;
        }
        let contrib = if nullable_lhs {
            vlie_type_hierarchy::kotlin_nullability::non_null(ctx.db, ctx.view, leaf_ty)
        } else {
            leaf_ty
        };
        ty = Some(match ty {
            Some(prev) => vlie_type_relations::SubtypeChecker::new(ctx.db, ctx.view)
                .common_supertype(prev, contrib),
            None => contrib,
        });
    }
    if let Some(resolved) = ty {
        ctx.in_progress
            .record_expr(expr, InferTy::Resolved(resolved));
    }
}

fn refresh_lambda_result<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
) {
    let Some(values) = ctx.kotlin_joined_lambda_results.get(&lambda).cloned() else {
        return;
    };
    for value in values.iter().flatten() {
        refresh_branch_expr::<Walk>(ctx, *value);
    }
    let Some(result) = values
        .iter()
        .map(|value| match value {
            Some(expr) => {
                vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &ctx.expr_ty(*expr))
            }
            None => ctx.unit_type(),
        })
        .reduce(|a, b| {
            vlie_type_relations::SubtypeChecker::new(ctx.db, ctx.view).common_supertype(a, b)
        })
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
    let tail = lambda_tail::<Walk>(ctx, body);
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
        } if !vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, *ret) => Type::new(
            ctx.db,
            TypeKind::Function {
                receiver: *receiver,
                params: params.clone(),
                ret: result,
                suspend: *suspend,
            },
            ty.nullability(ctx.db),
        ),
        TypeKind::Applied { .. } => {
            match vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(
                ty, ctx,
            ) {
                Some((_, ret)) => {
                    vlie_inference_functional::reference_targets::refine_sam_return_type_arg(
                        ctx,
                        ty,
                        ret,
                        &InferTy::Resolved(result),
                    )
                }
                None => ty,
            }
        }
        _ => ty,
    };
    ctx.in_progress
        .record_expr(lambda, InferTy::Resolved(updated));
}

/// Schedule the receiver of a Kotlin call before candidate completion.
/// The Java call scheduler lives in `walk::java_call`.
pub fn schedule_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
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
    hir: &'a vlie_hir_queries::BodyWithSourceMap<'db>,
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
pub fn post_call_receiver<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
) {
    let hir = Arc::clone(&ctx.bwsm);
    let Some((receiver, method_name, args)) = call_parts(&hir, expr_id) else {
        return;
    };
    if let Some(receiver) = receiver {
        vlie_inference_receiver_lookup::receiver_scope::select_super(
            ctx,
            receiver,
            method_name,
            Some(args.len()),
        );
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
    let callee = callee::<Walk>(ctx, &site, receiver_ty);
    let targets = callee.expected::<Walk>(ctx, expr_id, args, &no_known_args);
    let disagree = callee.disagreements::<Walk>(ctx, expr_id, args, &no_known_args);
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
        vlie_inference_functional::implicit_parameter_context::record_open_call(
            ctx,
            expr_id,
            std::iter::empty(),
            0,
        );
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
fn settle_receiver<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: ExprId<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
) {
    if vlie_inference_receiver_lookup::call_site::is_synthetic_iterator_call(
        ctx,
        expr_id,
        method_name,
        args,
    ) {
        crate::unstable_smartcast::settle_iterable(ctx, receiver);
        return;
    }
    crate::unstable_smartcast::settle_receiver(ctx, receiver, |ctx, declared| {
        let arg_tys: Vec<_> = args.iter().map(|&arg| ctx.expr_ty(arg)).collect();
        crate::unstable_smartcast::search(ctx, args, &arg_tys, |arg_tys| {
            let call = vlie_inference_functional::receiver_call_constraints::ReceiverCall {
                expr_id,
                method_name,
                args,
                arg_tys,
                type_args: &[],
                pass: vlie_inference_type_attribution::invocation_types::Pass::Final,
            };
            crate::extension_applicability::takes_receiver::<Walk>(ctx, &call, declared)
                .then_some(())
        })
        .is_some()
    });
}

/// Complete a Kotlin call by attributing one ready atom at a time. Each atom
/// contributes bounds before the next atom's input types are selected.
pub fn complete_kotlin_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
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
        settle_receiver::<Walk>(ctx, expr_id, receiver, method_name, args);
    }
    let atoms = PostponedAtoms::of(ctx, args);
    let nested: Vec<_> = args
        .iter()
        .enumerate()
        .filter_map(|(i, arg)| ctx.kotlin_suspended.contains_key(arg).then_some(i))
        .collect();
    if atoms.is_empty() && nested.is_empty() {
        Walk::post_call_args(ctx, expr_id);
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
    let callee = callee::<Walk>(ctx, &site, receiver_ty);
    let declared = crate::unstable_smartcast::declared_members(ctx, args, &known)
        .filter(|declared| callee.takes::<Walk>(ctx, expr_id, args, declared));
    let known = declared.as_ref().unwrap_or(&known);
    let targets = callee.expected::<Walk>(ctx, expr_id, args, known);
    let disagreements = callee.disagreements::<Walk>(ctx, expr_id, args, known);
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
            vlie_inference_receiver_lookup::callback_signatures::takes_inputs_from_target(
                ctx, args[i],
            ) && ctx.in_progress.expr_tys.get(args[i]).is_none()
                && !inputs_ready(ctx, args[i], &agreed[i])
        })
        .collect();
    if !undecided.is_empty()
        && let Some(chosen) = callee.chosen::<Walk>(ctx, expr_id, args, known)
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
        vlie_inference_functional::implicit_parameter_context::record_open_call(
            ctx, expr_id, plain, callbacks,
        );
    }
    let ready_nested = nested
        .iter()
        .copied()
        .find(|&i| proper_completion_target(ctx, &agreed[i]));
    let ready = ready_nested
        .into_iter()
        .chain(targets.postponed.ready::<Walk>(ctx, args, &agreed))
        .min();
    let selected = match ready {
        Some(i) => Some(i),
        None if !resumed
            && targets.can_suspend
            && ctx.kotlin_resumable_arguments.contains(&expr_id)
            && !proper_completion_target(ctx, ctx.expected())
            && suspend_kotlin_call::<Walk>(ctx, expr_id) =>
        {
            return;
        }
        None => nested
            .first()
            .copied()
            .into_iter()
            .chain(targets.postponed.forced::<Walk>(ctx, args, &agreed))
            .min(),
    };
    let Some(i) = selected else {
        Walk::post_call_args(ctx, expr_id);
        return;
    };
    for (arg, id, ty) in targets.input_fixations {
        if arg == args[i] && inputs_ready(ctx, arg, &agreed[i]) {
            vlie_inference_context::utils::record_postponed_bindings(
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
                vlie_inference_receiver_lookup::callback_signatures::callback_input_shape(
                    ctx,
                    &view.target,
                ) {
            Expected::CallbackInputs(Arc::new(vlie_inference_context::context::CallbackInputs {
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
    #[cfg(feature = "test-utils")]
    entries: usize,
}

impl RollbackCounter {
    #[inline]
    fn tick(&mut self) {
        #[cfg(feature = "test-utils")]
        {
            self.entries += 1;
        }
    }

    #[inline]
    fn commit(self, ctx: &mut InferenceContext<'_>) {
        #[cfg(feature = "test-utils")]
        {
            ctx.speculative_rollback_entries += self.entries;
        }
        #[cfg(not(feature = "test-utils"))]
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
pub struct SavedCallState<'db> {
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
    pub fn snapshot(ctx: &mut InferenceContext<'db>, call: ExprId<'db>) -> Self {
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

    pub fn restore(self, ctx: &mut InferenceContext<'db>) {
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

pub fn clear_call_state<'db>(ctx: &mut InferenceContext<'db>, call: ExprId<'db>) {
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
pub fn suspend_kotlin_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
) -> bool {
    let before = ctx.in_progress.diagnostics.len();
    let saved = SavedCallState::snapshot(ctx, call);
    clear_call_state(ctx, call);
    ctx.pcla.begin_trial();
    let suspended = ctx
        .typed_if_chosen(|ctx| {
            Walk::post_call_args(ctx, call);
            ctx.nested_calls.contains_key(&call).then_some(())
        })
        .is_some();
    ctx.in_progress.diagnostics.truncate(before);
    vlie_inference_context::pcla::finish_trial(ctx, suspended);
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

/// Postponed completion operations on `KotlinCandidate`.
pub trait KotlinCandidatePostponedOps<'db>: Sized {
    /// Instantiate the targets of this candidate with its currently known
    /// arguments, retaining the atoms that have not yet been attributed.
    fn completion_targets<Walk: vlie_inference_context::ExprWalk<'db>>(
        ctx: &InferenceContext<'db>,
        signature: &Candidate<'db>,
        call: ExprId<'db>,
        args: &[ExprId<'db>],
        known: &[Option<Type<'db>>],
    ) -> crate::kotlin_call_postponed::Targets<'db>;
}

impl<'db> KotlinCandidatePostponedOps<'db>
    for vlie_inference_candidate_mapping_kotlin::kotlin_call_candidate::KotlinCandidate<'db>
{
    /// Instantiate the targets of this candidate with its currently known
    /// arguments, retaining the atoms that have not yet been attributed.
    fn completion_targets<Walk: vlie_inference_context::ExprWalk<'db>>(
        ctx: &InferenceContext<'db>,
        signature: &Candidate<'db>,
        call: ExprId<'db>,
        args: &[ExprId<'db>],
        known: &[Option<Type<'db>>],
    ) -> crate::kotlin_call_postponed::Targets<'db> {
        if !args
            .iter()
            .any(|&arg| vlie_inference_receiver_lookup::call_site::is_callback_argument(ctx, arg))
        {
            let instantiated =
                crate::invocation_and_lambda_attribution::candidate_target_instantiation::<Walk>(
                    ctx, call, signature, args, known,
                );
            return crate::kotlin_call_postponed::Targets {
                types: instantiated.types,
                input_fixations: instantiated.input_fixations,
                input_views: instantiated.input_views,
                postponed: PostponedAtoms::default(),
                can_suspend: signature.is_generic(),
            };
        }
        let candidate = Self::new(ctx, signature.clone(), Some(call), args, args.len(), &[]);
        let instantiated = crate::invocation_and_lambda_attribution::candidate_target_instantiation::<
            Walk,
        >(ctx, call, &candidate.signature, args, known);
        crate::kotlin_call_postponed::Targets {
            types: instantiated.types,
            input_fixations: instantiated.input_fixations,
            input_views: instantiated.input_views,
            postponed: PostponedAtoms::of(ctx, args),
            can_suspend: candidate.signature.is_generic(),
        }
    }
}
