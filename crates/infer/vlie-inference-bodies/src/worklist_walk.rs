// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Non-recursive worklist driver and [`WorklistWalk`] implementation.

use vlie_hir_queries::{Expr, ExprId, HirNode, flow::FlowPoint};
use vlie_inference_context::context::{Expected, InferenceContext};
pub use vlie_inference_context::expression_walk::{
    PostStep, Step, push_post, sched_body, sched_child, sched_child_with_expected, sched_operand,
    sched_safe_chain, sched_stmt,
};
use vlie_inference_context::refinements::collect_assigned_targets;
use vlie_inference_flow_facts::Narrowing;
use vlie_type_model::InferTy;

/// Zero-sized worklist driver implementing [`vlie_inference_context::ExprWalk`] with
/// static monomorphization (zero `dyn`).
#[derive(Copy, Clone, Debug, Default)]
pub struct WorklistWalk;

impl<'db> vlie_inference_context::ExprWalk<'db> for WorklistWalk {
    fn infer_expr(ctx: &mut InferenceContext<'db>, root: ExprId<'db>) -> InferTy<'db> {
        crate::expr::infer_expr(ctx, root)
    }

    fn walk_body(ctx: &mut InferenceContext<'db>) {
        crate::entry::walk_body(ctx);
    }

    fn retype_poly_argument_in_place(
        ctx: &mut InferenceContext<'db>,
        arg_id: ExprId<'db>,
        target: vlie_type_model::Type<'db>,
    ) -> Option<vlie_type_model::Type<'db>> {
        crate::call_entry::retype_poly_argument_in_place(ctx, arg_id, target)
    }

    fn post_call_args(ctx: &mut InferenceContext<'db>, expr_id: ExprId<'db>) {
        crate::call_entry::post_call_args(ctx, expr_id);
    }

    fn infer_operator_call(
        ctx: &mut InferenceContext<'db>,
        expr_id: ExprId<'db>,
        receiver: ExprId<'db>,
        convention: vlie_name_resolution::ConventionName,
        args: &[ExprId<'db>],
    ) -> Option<InferTy<'db>> {
        vlie_inference_expressions::operator_attribution::infer_operator_call::<
            crate::worklist_walk::WorklistWalk,
        >(ctx, expr_id, receiver, convention, args)
    }

    fn infer_kotlin_callable_ref(
        ctx: &mut InferenceContext<'db>,
        expr_id: ExprId<'db>,
        receiver: Option<ExprId<'db>>,
        type_ref: Option<&vlie_item_tree::TypeRef>,
        method_name: &str,
    ) -> InferTy<'db> {
        vlie_inference_expression_disambiguation::callable_ref_mod::infer_kotlin_callable_ref::<
            crate::worklist_walk::WorklistWalk,
        >(ctx, expr_id, receiver, type_ref, method_name)
    }

    fn record_implicit_it_at_class(
        ctx: &mut InferenceContext<'db>,
        class: vlie_hir_queries::InnerClass,
    ) -> Option<vlie_hir_queries::ParameterlessLambda<'db>> {
        vlie_inference_expressions::implicit_parameter_class_recording::record_at_class(ctx, class)
    }

    fn most_specific_extension_property(
        ctx: &InferenceContext<'db>,
        names: &[vlie_name_resolution::ResolvedName<'db>],
        dispatch: Option<vlie_type_model::Type<'db>>,
        receiver: vlie_type_model::Type<'db>,
    ) -> Option<vlie_name_resolution::ResolvedName<'db>> {
        vlie_inference_expressions::extension_property_priority::most_specific::<
            crate::worklist_walk::WorklistWalk,
        >(ctx, names, dispatch, receiver)
    }

    fn operator_callback_candidates(
        ctx: &InferenceContext<'db>,
        expr_id: ExprId<'db>,
        method_name: &str,
        args: &[ExprId<'db>],
        operand: ExprId<'db>,
        receiver: &InferTy<'db>,
    ) -> vlie_inference_context::state::CallCandidates<'db> {
        vlie_inference_expressions::operator_overload_selection::callback_candidates::<
            crate::worklist_walk::WorklistWalk,
        >(ctx, expr_id, method_name, args, operand, receiver)
    }

    fn narrowings_of(
        ctx: &InferenceContext<'db>,
        condition: ExprId<'db>,
    ) -> (
        vlie_inference_flow_facts::NarrowingVec<'db>,
        vlie_inference_flow_facts::NarrowingVec<'db>,
    ) {
        vlie_inference_flow_attribution::refinements_conditions::extract_narrowings::<Self>(
            ctx,
            condition,
            |e| vlie_inference_type_attribution::operand_attribution::checked_type(ctx, e),
        )
    }
}

/// Drive the worklist starting at `root` until it drains. On return, every
/// expression reachable from `root` has its inferred type recorded.
pub fn run_worklist<'db>(ctx: &mut InferenceContext<'db>, root: ExprId<'db>) {
    let mut stack: Vec<Step<'db>> = vec![Step::Eval(root)];
    while let Some(step) = stack.pop() {
        match step {
            Step::PushExpected(e) => ctx.push_expected(e),
            Step::PopExpected => ctx.pop_expected(),
            Step::PushReturnTarget(t) => ctx.push_return_target(t),
            Step::PopReturnTarget => ctx.pop_return_target(),
            Step::PushYieldTarget(t) => ctx.push_yield_target(t),
            Step::PopYieldTarget => ctx.pop_yield_target(),
            Step::DeclareClass(class) => {
                vlie_inference_type_attribution::class_facts::record::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, class);
            }
            Step::SaveRefinements => ctx.refinements.defer_continuation(),
            Step::AssumeNonNull(expr) => assume_expr_non_null(ctx, expr),
            Step::SettleSafeCallReceiver(expr) => {
                vlie_inference_call_selection::unstable_smartcast::take_safe_call_receiver(
                    ctx, expr,
                );
            }
            Step::SkipSafeCallLink => ctx.refinements.skip_safe_call_link(),
            Step::ForkElvis(expr) => {
                let entry = ctx.refinements.freeze_point();
                let null_only =
                    vlie_inference_flow_attribution::refinements_conditions::is_null_value(
                        ctx, expr,
                    ) && !vlie_inference_context::context::branch_result_is_postponed(
                        &ctx.bwsm.body,
                        &ctx.postponed_branch_results,
                        expr,
                    );
                assume_expr_non_null(ctx, expr);
                if null_only {
                    ctx.refinements.end_normal_flow();
                }
                ctx.refinements.defer_continuation();
                ctx.refinements.follow_point(entry);
                assume_expr_null(ctx, expr);
            }
            Step::Post(post) => run_post(ctx, post, &mut stack),
            // A synthesized desugar can reuse one `ExprId` as the child of two
            // different parents (a loop's iterator temporary is the receiver
            // of both `hasNext()` and `next()`, and a
            // destructuring declaration's shared receiver is the child of every
            // `componentN()` call). `expr_tys` records at most one type per
            // `ExprId` — re-running `eval_one` on an already-recorded id would
            // just overwrite that entry with an identical result while re-running
            // every side effect (diagnostics, call resolution) its subtree
            // performs. Skip it: the invariant "every reachable expression has
            // its type recorded" already holds from the first visit.
            Step::Eval(id) if ctx.in_progress.expr_tys.get(id).is_some() => {}
            Step::Eval(id) => {
                ctx.refinements
                    .record_point(FlowPoint::Enter(HirNode::Expr(id)));
                stack.push(Step::CheckFlowReachability(id));
                crate::expr::eval_one(ctx, id, &mut stack);
                vlie_inference_expression_disambiguation::integer_literal::record_contextual_type(
                    ctx, id,
                );
            }
            // The enclosing candidate checks this call after resuming its atoms.
            Step::CheckFlowReachability(id) if ctx.kotlin_suspended.contains_key(&id) => {}
            Step::CheckFlowReachability(id) => {
                if ctx.refinements.has_active_loop() {
                    vlie_inference_flow_attribution::loop_control_facts::resolve_lambda_args(
                        ctx, id,
                    );
                }
                let expr = &ctx.bwsm.body.exprs[id];
                let abrupt = matches!(
                    expr,
                    Expr::Return { .. }
                        | Expr::Throw(_)
                        | Expr::Break { .. }
                        | Expr::Continue { .. }
                        | Expr::Yield { .. }
                );
                let nonreturning_value = !vlie_inference_context::utils::is_java(ctx)
                    && expr.produces_own_value()
                    && vlie_inference_context::utils::is_never(ctx, &ctx.expr_ty(id));
                if abrupt || nonreturning_value {
                    ctx.refinements.end_normal_flow();
                }
                ctx.refinements
                    .record_point(FlowPoint::Exit(HirNode::Expr(id)));
            }
            Step::EvalStmt(id) => {
                ctx.refinements
                    .record_point(FlowPoint::Enter(HirNode::Stmt(id)));
                stack.push(Step::FinishStmt(id));
                vlie_inference_expressions::statement_attribution::eval_stmt_one::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, id, &mut stack);
            }
            Step::FinishStmt(id) => ctx
                .refinements
                .record_point(FlowPoint::Exit(HirNode::Stmt(id))),
        }
    }
}

/// Dispatch one post-child step to the logic it names.
fn run_post<'db>(ctx: &mut InferenceContext<'db>, post: PostStep<'db>, stack: &mut Vec<Step<'db>>) {
    match post {
        PostStep::JoinSafeCall(call) => ctx.refinements.join_safe_call(call),
        PostStep::LoopAfterBody(id) => ctx
            .refinements
            .finish_loop_body(id, &ctx.inline_loop_lambdas),
        PostStep::JoinRefinements(call) => {
            // A resumed argument that cannot complete has no edge into its
            // enclosing call, even when its callback was typed later.
            if ctx.refinements.dead_exit(call) {
                ctx.refinements.follow_continuation();
                ctx.refinements.end_normal_flow();
            } else {
                ctx.refinements.join_continuation();
            }
        }
        PostStep::TryAfterBody(body) => {
            let writes = collect_assigned_targets(ctx, body);
            ctx.refinements.finish_try_body(&writes);
        }
        PostStep::TryAfterCatch(catch_body) => {
            let writes = collect_assigned_targets(ctx, catch_body);
            ctx.refinements.finish_try_catch(&writes);
        }
        PostStep::TryBeforeFinally => {
            let depth = ctx.refinements.try_depth();
            if depth > 0 {
                for frame in &mut ctx.lambda_return_frames {
                    for exit in frame.return_exits.iter_mut().rev() {
                        if exit.try_depth != depth {
                            break;
                        }
                        exit.through_finally = true;
                    }
                }
            }
            ctx.refinements.begin_try_finally();
        }
        PostStep::TryAfterFinally(finally) => {
            let writes = collect_assigned_targets(ctx, finally);
            let depth = ctx.refinements.try_depth();
            let exit = ctx.refinements.freeze_point();
            ctx.refinements.finish_try_finally(&writes);
            if depth > 0 {
                let reaches = ctx.refinements.reaches(exit);
                for frame in &mut ctx.lambda_return_frames {
                    let start = frame
                        .return_exits
                        .iter()
                        .rposition(|e| e.try_depth != depth)
                        .map_or(0, |i| i + 1);
                    if start == frame.return_exits.len() {
                        continue;
                    }
                    let mut write = start;
                    for read in start..frame.return_exits.len() {
                        let returned = &mut frame.return_exits[read];
                        returned.try_depth = returned.try_depth.saturating_sub(1);
                        if returned.through_finally {
                            returned.through_finally = false;
                            if !reaches {
                                continue;
                            }
                            returned.node =
                                ctx.refinements
                                    .through_finally(returned.node, exit, &writes);
                        }
                        if write != read {
                            frame.return_exits.swap(write, read);
                        }
                        write += 1;
                    }
                    frame.return_exits.truncate(write);
                }
            }
        }
        PostStep::TryFinish => {
            let depth = ctx.refinements.try_depth();
            ctx.refinements.finish_try_without_finally();
            if depth > 0 {
                for frame in &mut ctx.lambda_return_frames {
                    for exit in frame.return_exits.iter_mut().rev() {
                        if exit.try_depth != depth {
                            break;
                        }
                        exit.try_depth = exit.try_depth.saturating_sub(1);
                    }
                }
            }
        }
        PostStep::Expr(expr) => {
            crate::expr::post_expr(ctx, expr, stack);
            vlie_inference_expression_disambiguation::integer_literal::record_contextual_type(
                ctx, expr,
            );
        }
        PostStep::AssignValue { target, value } => {
            // The value is in an assignment context (JLS 15.26 / Kotlin): it
            // takes the target's declared type as its own expected type. In
            // Kotlin, prefer `property::assigned_type` for bare locals/properties
            // (so smart casts on a local never leak into the expected type) and
            // fall back to the typed member/field expression `ctx.expr_ty(target)`.
            let expected = if vlie_inference_context::utils::is_java(ctx) {
                match ctx.expr_ty(target) {
                    t @ InferTy::Resolved(_) => Some(t),
                    _ => None,
                }
            } else {
                match vlie_inference_candidate_mapping::property_assignment_types::assigned_type::<
                    crate::worklist_walk::WorklistWalk,
                >(ctx, target)
                {
                    InferTy::Resolved(t) if !t.has_error(ctx.db) => Some(InferTy::Resolved(t)),
                    _ => match ctx.expr_ty(target) {
                        InferTy::Resolved(t) if !t.has_error(ctx.db) => Some(InferTy::Resolved(t)),
                        _ => None,
                    },
                }
            };
            sched_child_with_expected(stack, value, Expected::of_argument(expected));
        }
        PostStep::KotlinAssignValue {
            target,
            value,
            expected,
        } => {
            if vlie_inference_candidate_mapping::assignment_plugin_receiver_fit::takes(ctx, target)
            {
                sched_child(stack, value);
            } else {
                sched_child_with_expected(stack, value, Expected::Type(expected));
            }
        }
        PostStep::NarrowingAfterRhs {
            expr,
            rhs,
            op,
            lhs_ty,
        } => vlie_inference_expressions::statement_attribution::post_narrowing_rhs::<
            crate::worklist_walk::WorklistWalk,
        >(ctx, expr, rhs, op, lhs_ty),
        PostStep::EqualityOperand { lhs, rhs } => {
            let lhs_ty = ctx.expr_ty(lhs);
            let lhs_ty = ctx.table.shallow_resolve(lhs_ty);
            match vlie_inference_member_attribution::member_access_and_type_resolution::resolve_context_operand(ctx, rhs, &lhs_ty) {
                Some(ty) => ctx.in_progress.record_expr(rhs, ty),
                None => sched_operand(stack, rhs, false),
            }
        }
        PostStep::AssertAfterMessage {
            expr,
            message,
            holds,
        } => {
            vlie_inference_type_attribution::operand_attribution::post_assert(
                ctx,
                expr,
                Some(message),
                &holds,
            );
        }
        PostStep::IfAfterThen {
            expr,
            then_branch,
            else_branch,
            neg_narrowings,
        } => vlie_inference_expressions::statement_attribution::post_if_then(
            ctx,
            stack,
            expr,
            then_branch,
            else_branch,
            &neg_narrowings,
        ),
        PostStep::IfAfterElse {
            expr,
            then_branch,
            else_branch,
        } => vlie_inference_expressions::statement_attribution::post_if_else::<
            crate::worklist_walk::WorklistWalk,
        >(ctx, expr, then_branch, else_branch),
        PostStep::WhenGuard(guard) => {
            vlie_inference_operand_attribution::numeric_and_condition_attribution::post_when_guard::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, guard);
        }
        PostStep::MatchArmDone {
            expr,
            arm,
            result,
            lub_from_first,
        } => vlie_inference_expressions::statement_attribution::post_match_arm::<
            crate::worklist_walk::WorklistWalk,
        >(ctx, stack, expr, arm, result, lub_from_first),
        PostStep::CompleteKotlinCall { expr, resumed } => {
            vlie_inference_call_completion::kotlin_call_postponed::complete_kotlin_call::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, stack, expr, resumed);
        }
        PostStep::EndCallbackInputView => ctx.pcla.pop_input_view(),
        PostStep::CallAfterArgs(expr) => crate::call_entry::post_call_args(ctx, expr),
        PostStep::OperatorCallback(expr) => {
            vlie_inference_expressions::operator_attribution::post_receiver::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, stack, expr);
        }
        PostStep::IndexedAssignmentValue { target, value } => {
            vlie_inference_expressions::operator_attribution::schedule_indexed_value::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, stack, target, value);
        }
        PostStep::Let { stmt, declared } => {
            vlie_inference_expressions::statement_attribution::post_let::<
                crate::worklist_walk::WorklistWalk,
            >(ctx, stmt, declared);
        }
    }
}

/// Record that `expr` evaluated to a non-null value, with every fact this
/// proves ([`vlie_inference_flow_attribution::refinements_facts::non_null_facts`]).
pub fn assume_expr_non_null<'db>(ctx: &mut InferenceContext<'db>, expr: ExprId<'db>) {
    for (target, fact) in vlie_inference_flow_attribution::refinements_facts::non_null_facts::<
        crate::worklist_walk::WorklistWalk,
    >(ctx, expr)
    {
        ctx.refinements.narrow_target(&target, fact);
    }
}

/// Record that `expr` evaluated to `null` in Kotlin (for an Elvis fallback
/// `x ?: y`): narrow the place `expr` names to `Null` and apply any
/// `returns(null) implies` contract facts recorded for `expr`.
fn assume_expr_null<'db>(ctx: &mut InferenceContext<'db>, expr: ExprId<'db>) {
    if let Some(target) =
        vlie_inference_contract_attribution_kotlin::narrow_places::resolve_fact_target::<
            crate::worklist_walk::WorklistWalk,
        >(ctx, expr)
    {
        if let Some(imp) = ctx.refinements.implications_for(&target) {
            let on_null = imp.on_null.clone();
            for (t, narrowing) in on_null {
                ctx.refinements.narrow_target(&t, narrowing);
            }
        }
        ctx.refinements.narrow_target(&target, Narrowing::Null);
    }
    if let Some(facts) = ctx.call_contract_narrowings.get(&expr) {
        let on_null = facts.on_null.clone();
        for (target, narrowing) in on_null {
            ctx.refinements.narrow_target(&target, narrowing);
        }
    }
}
