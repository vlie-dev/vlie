// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin candidate completion: postpone function literals and callable
//! references until their input types are known.

use std::sync::Arc;

use vlie_hir_queries::{Expr, ExprId};
use vlie_type_model::{InferTy, InferVarId, Type, TypeKind};

use vlie_inference_constraints::{Bound, BoundSource};
use vlie_inference_context::context::{Expected, InferenceContext};
use vlie_inference_context::expression_walk::{
    PostStep, Step, push_post, sched_child_with_expected,
};
use vlie_inference_context::state::Candidate;
use vlie_inference_context::utils::type_contains_any_postponed;
use vlie_inference_flow_attribution::loop_control_facts::register_kotlin_lambda_args;
use vlie_inference_receiver_lookup::call_site::is_callback_argument;

use crate::kotlin_call_callee::{CallSite, callee};
use vlie_inference_call_selection::postponed_argument_facts::{collect_branch_leaves, lambda_tail};
use vlie_inference_call_snapshots::call_snapshot::{SavedCallState, clear_call_state};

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
            vlie_inference_expression_disambiguation::callable_ref_mod::expected_callable_inputs(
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
        vlie_inference_type_lookup::implicit_parameter_context::record_open_call(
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
        vlie_inference_call_selection::unstable_smartcast::settle_iterable(ctx, receiver);
        return;
    }
    vlie_inference_call_selection::unstable_smartcast::settle_receiver(
        ctx,
        receiver,
        |ctx, declared| {
            let arg_tys: Vec<_> = args.iter().map(|&arg| ctx.expr_ty(arg)).collect();
            vlie_inference_call_selection::unstable_smartcast::search(ctx, args, &arg_tys, |arg_tys| {
            let call = vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall {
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
        },
    );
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
    let declared =
        vlie_inference_call_selection::unstable_smartcast::declared_members(ctx, args, &known)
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
        vlie_inference_type_lookup::implicit_parameter_context::record_open_call(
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
        if saved.was_reported() {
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
    for vlie_inference_candidate_mapping::kotlin_call_candidate::KotlinCandidate<'db>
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
