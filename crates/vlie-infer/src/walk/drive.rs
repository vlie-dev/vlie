// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Non-recursive driver for the inference walk.
//!
//! Bidirectional type inference is a Layer-1 model builder, and its expression
//! walk must not track expression-nesting depth on the native call stack (a
//! deeply nested expression would overflow it). This module replaces the
//! recursive `infer_expr → infer_expr` descent with an explicit heap worklist of
//! [`Step`]s driven by [`run_worklist`].
//!
//! Each expression is evaluated by [`super::expr::eval_one`], which — instead of
//! recursing into a child — schedules the child as a [`Step::Eval`] and pushes a
//! [`Step::Post`] that runs the expression's post-child logic once its children
//! have been evaluated. A [`PostStep`] names that logic and carries only ids and
//! small values; the logic reads its children's results from the recorded
//! [`InferenceContext::expr_ty`] table and every other field from the
//! expression's HIR node. Expected-type context is threaded with paired
//! [`Step::PushExpected`]/[`Step::PopExpected`] steps so bidirectional
//! inference is preserved exactly, without call recursion.

use vlie_hir::{BinaryOp, Expr, ExprId, HirNode, StmtId, flow::FlowPoint};
use vlie_types::InferTy;

use crate::context::{Expected, InferenceContext};
use crate::refinements::{NarrowTarget, Narrowing};

/// The post-child logic of an expression or a statement, run once the children
/// it waits on have been evaluated. A closed set, so the walk boxes no closure
/// per expression: each variant carries the node's id and the few values the
/// logic computed before its children ran, and everything else is read again
/// from the HIR node. Kept at most 32 bytes, because a larger step makes every
/// worklist push and pop dearer than the box it replaces (ADR-0862).
pub(super) enum PostStep<'db> {
    /// The post-child step [`super::expr::eval_one`] schedules for the
    /// expression: it reads the children it scheduled and records the
    /// expression's type, or schedules the next stage of a staged expression.
    Expr(ExprId<'db>),
    /// Join a safe call's exit with the paths that skipped a link of it.
    JoinSafeCall(ExprId<'db>),
    /// Join normal body completion and continues before a Kotlin loop step.
    LoopAfterBody(ExprId<'db>),
    /// Join the resumed Kotlin call's exit facts with the saved facts.
    JoinRefinements(ExprId<'db>),
    /// Record a `try` body's completion and switch to exceptional catch entry.
    TryAfterBody(ExprId<'db>),
    /// Fold a `catch` handler's completion and restore sibling catch entry.
    TryAfterCatch(ExprId<'db>),
    /// Switch to the facts guaranteed on every entry into `finally`.
    TryBeforeFinally,
    /// Combine normal `try`/`catch` completion with `finally`'s exit.
    TryAfterFinally(ExprId<'db>),
    /// Finish a `try` expression that has no `finally` clause.
    TryFinish,
    /// A Java assignment's value, scheduled once its target is typed so the
    /// value takes the target's type as its target (JLS 15.26).
    AssignValue {
        target: ExprId<'db>,
        value: ExprId<'db>,
    },
    /// A Kotlin assignment's value once its target is typed, in a
    /// compilation whose assignment plugin may turn the assignment into a
    /// call, which the value is then an argument of rather than a value of
    /// the target's type, `expected`.
    KotlinAssignValue {
        target: ExprId<'db>,
        value: ExprId<'db>,
        expected: InferTy<'db>,
    },
    /// The result of `&&`, `||`, `&` or `|`, the operators that narrow their
    /// right operand ([`super::flow::narrows_rhs`]), once the right operand
    /// is typed under the left operand's narrowings.
    NarrowingAfterRhs {
        expr: ExprId<'db>,
        rhs: ExprId<'db>,
        op: BinaryOp,
        /// The left operand's type, read before the right operand ran.
        lhs_ty: InferTy<'db>,
    },
    /// A Kotlin equality's bare right operand, once the left operand is
    /// typed: it names a value of that type, or is typed as written.
    EqualityOperand { lhs: ExprId<'db>, rhs: ExprId<'db> },
    /// An `if`'s else branch, or its result when it has none, once its
    /// then branch is typed.
    IfAfterThen {
        expr: ExprId<'db>,
        then_branch: ExprId<'db>,
        else_branch: Option<ExprId<'db>>,
        /// The narrowings the condition makes when it doesn't hold, read
        /// before the then branch ran.
        neg_narrowings: Box<[(NarrowTarget<'db>, Narrowing<'db>)]>,
    },
    /// An `if`'s result, once its else branch is typed.
    IfAfterElse {
        expr: ExprId<'db>,
        then_branch: ExprId<'db>,
        else_branch: ExprId<'db>,
    },
    /// An `assert`, once its message is typed.
    AssertAfterMessage {
        expr: ExprId<'db>,
        message: ExprId<'db>,
        /// The narrowings the condition makes when it holds.
        holds: Box<[(NarrowTarget<'db>, Narrowing<'db>)]>,
    },
    /// A Kotlin `when` entry's guard, once it is typed and before the entry's
    /// body is.
    WhenGuard(ExprId<'db>),
    /// A `match` arm's result folded into the switch's, once the arm is typed,
    /// then the next arm.
    MatchArmDone {
        expr: ExprId<'db>,
        /// The index of the arm just typed.
        arm: u32,
        /// The result type folded from the arms before this one. A Kotlin
        /// `when` leaves it alone and joins its entries at the end.
        result: InferTy<'db>,
        /// Whether the switch's type starts from the first arm's (JLS 15.28.1).
        lub_from_first: bool,
    },
    /// Resume Kotlin candidate completion after an argument is attributed.
    CompleteKotlinCall {
        expr: ExprId<'db>,
        /// True once an enclosing candidate resumes this call's atoms.
        resumed: bool,
    },
    /// Leave the temporary member lookup view of a callback's open input.
    EndCallbackInputView,
    /// A Java call's type once its arguments are typed.
    CallAfterArgs(ExprId<'db>),
    /// The callback operand of a Kotlin operator that stands for a call,
    /// scheduled once the operand that receives the call is typed.
    OperatorCallback(ExprId<'db>),
    /// The value of an indexed Kotlin assignment, after its receiver and indices.
    IndexedAssignmentValue {
        target: ExprId<'db>,
        value: ExprId<'db>,
    },
    /// A local declaration's binding, once its initializer is typed.
    Let {
        stmt: StmtId<'db>,
        /// The declared type, resolved before the initializer ran.
        declared: Option<InferTy<'db>>,
    },
}

const _: () = assert!(size_of::<PostStep<'static>>() <= 32);

/// One unit of work on the inference worklist.
pub(super) enum Step<'db> {
    /// Evaluate an expression: record its inferred type, scheduling its children
    /// and a [`Step::Post`] for its post-child logic.
    Eval(ExprId<'db>),
    /// A Nothing-typed expression has no normal continuation.
    CheckFlowReachability(ExprId<'db>),
    /// Evaluate a statement: bind its pattern / drive its initializer, scheduling
    /// its child expressions.
    EvalStmt(StmtId<'db>),
    /// Associate the statement exit with its resulting flow.
    FinishStmt(StmtId<'db>),
    /// Record the facts in force where a local class is declared.
    DeclareClass(vlie_hir::InnerClass),
    /// Snapshot facts immediately before a conditional child starts.
    SaveRefinements,
    /// Prove the place an expression names non-null, as the selector of a
    /// safe call `x?.f(..)` runs only when its receiver `x` isn't null.
    AssumeNonNull(ExprId<'db>),
    /// Revert an unstable smart-cast receiver of a Kotlin safe call back to
    /// its declared type before its selector resolves members or extensions.
    SettleSafeCallReceiver(ExprId<'db>),
    /// Fold the paths that skip the next link of a safe-call chain into the
    /// saved ones.
    SkipSafeCallLink,
    /// Fork an Elvis operand into its non-null result and null fallback.
    ForkElvis(ExprId<'db>),
    /// Push an expected-type frame for the duration of the next scheduled child.
    PushExpected(Expected<'db>),
    /// Pop the expected-type frame pushed by a matching [`Step::PushExpected`].
    PopExpected,
    /// Push a return-target frame: the type a `return` inside the body being
    /// scheduled returns to — a method's declared return type, or a lambda's.
    /// Kept apart from the expected-type stack because a Java block hides the
    /// expected type from its statements, and `return` is a statement that
    /// still needs its target.
    PushReturnTarget(Option<InferTy<'db>>),
    /// Pop the frame pushed by a matching [`Step::PushReturnTarget`].
    PopReturnTarget,
    /// Push a yield-target frame: the type a `yield` inside the switch arm
    /// being scheduled yields to — the switch expression's own target. The
    /// arm's body is a block that hides the expected type from its
    /// statements, as with `return`.
    PushYieldTarget(Option<InferTy<'db>>),
    /// Pop the frame pushed by a matching [`Step::PushYieldTarget`].
    PopYieldTarget,
    /// Run an expression's or a statement's post-child logic.
    Post(PostStep<'db>),
}

/// Drive the worklist starting at `root` until it drains. On return, every
/// expression reachable from `root` has its inferred type recorded.
pub(super) fn run_worklist<'db>(ctx: &mut InferenceContext<'db>, root: ExprId<'db>) {
    let mut stack: Vec<Step<'db>> = vec![Step::Eval(root)];
    while let Some(step) = stack.pop() {
        match step {
            Step::PushExpected(e) => ctx.push_expected(e),
            Step::PopExpected => ctx.pop_expected(),
            Step::PushReturnTarget(t) => ctx.push_return_target(t),
            Step::PopReturnTarget => ctx.pop_return_target(),
            Step::PushYieldTarget(t) => ctx.push_yield_target(t),
            Step::PopYieldTarget => ctx.pop_yield_target(),
            Step::DeclareClass(class) => super::class_facts::record(ctx, class),
            Step::SaveRefinements => ctx.refinements.defer_continuation(),
            Step::AssumeNonNull(expr) => assume_expr_non_null(ctx, expr),
            Step::SettleSafeCallReceiver(expr) => {
                super::unstable_smartcast::take_safe_call_receiver(ctx, expr);
            }
            Step::SkipSafeCallLink => ctx.refinements.skip_safe_call_link(),
            Step::ForkElvis(expr) => {
                let entry = ctx.refinements.freeze_point();
                let null_only = crate::refinements::is_null_value(ctx, expr)
                    && !crate::context::branch_result_is_postponed(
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
                super::expr::eval_one(ctx, id, &mut stack);
                super::integer_literal::record_contextual_type(ctx, id);
            }
            // The enclosing candidate checks this call after resuming its atoms.
            Step::CheckFlowReachability(id) if ctx.kotlin_suspended.contains_key(&id) => {}
            Step::CheckFlowReachability(id) => {
                if ctx.refinements.has_active_loop() {
                    super::loops::resolve_lambda_args(ctx, id);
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
                let nonreturning_value = !super::flow::is_java(ctx)
                    && expr.produces_own_value()
                    && super::flow::is_never(ctx, &ctx.expr_ty(id));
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
                super::flow::eval_stmt_one(ctx, id, &mut stack);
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
            let writes = crate::refinements::collect_assigned_targets(ctx, body);
            ctx.refinements.finish_try_body(&writes);
        }
        PostStep::TryAfterCatch(catch_body) => {
            let writes = crate::refinements::collect_assigned_targets(ctx, catch_body);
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
            let writes = crate::refinements::collect_assigned_targets(ctx, finally);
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
            super::expr::post_expr(ctx, expr, stack);
            super::integer_literal::record_contextual_type(ctx, expr);
        }
        PostStep::AssignValue { target, value } => {
            // The value is in an assignment context (JLS 15.26 / Kotlin): it
            // takes the target's declared type as its own expected type. In
            // Kotlin, prefer `property::assigned_type` for bare locals/properties
            // (so smart casts on a local never leak into the expected type) and
            // fall back to the typed member/field expression `ctx.expr_ty(target)`.
            let expected = if super::flow::is_java(ctx) {
                match ctx.expr_ty(target) {
                    t @ InferTy::Resolved(_) => Some(t),
                    _ => None,
                }
            } else {
                match super::property::assigned_type(ctx, target) {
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
            if super::assign_plugin::takes(ctx, target) {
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
        } => super::flow::post_narrowing_rhs(ctx, expr, rhs, op, lhs_ty),
        PostStep::EqualityOperand { lhs, rhs } => {
            let lhs_ty = ctx.expr_ty(lhs);
            let lhs_ty = ctx.table.shallow_resolve(lhs_ty);
            match super::resolve::resolve_context_operand(ctx, rhs, &lhs_ty) {
                Some(ty) => ctx.in_progress.record_expr(rhs, ty),
                None => sched_operand(stack, rhs, false),
            }
        }
        PostStep::AssertAfterMessage {
            expr,
            message,
            holds,
        } => {
            super::flow::post_assert(ctx, expr, Some(message), &holds);
        }
        PostStep::IfAfterThen {
            expr,
            then_branch,
            else_branch,
            neg_narrowings,
        } => super::flow::post_if_then(ctx, stack, expr, then_branch, else_branch, &neg_narrowings),
        PostStep::IfAfterElse {
            expr,
            then_branch,
            else_branch,
        } => super::flow::post_if_else(ctx, expr, then_branch, else_branch),
        PostStep::WhenGuard(guard) => super::flow::post_when_guard(ctx, guard),
        PostStep::MatchArmDone {
            expr,
            arm,
            result,
            lub_from_first,
        } => super::flow::post_match_arm(ctx, stack, expr, arm, result, lub_from_first),
        PostStep::CompleteKotlinCall { expr, resumed } => {
            super::kotlin_call::complete_kotlin_call(ctx, stack, expr, resumed);
        }
        PostStep::EndCallbackInputView => ctx.pcla.pop_input_view(),
        PostStep::CallAfterArgs(expr) => super::call::post_call_args(ctx, expr),
        PostStep::OperatorCallback(expr) => {
            super::operator_call::post_receiver(ctx, stack, expr);
        }
        PostStep::IndexedAssignmentValue { target, value } => {
            super::operator_call::schedule_indexed_value(ctx, stack, target, value);
        }
        PostStep::Let { stmt, declared } => super::flow::post_let(ctx, stmt, declared),
    }
}

/// Record that `expr` evaluated to a non-null value, with every fact this
/// proves ([`crate::refinements::non_null_facts`]).
pub(super) fn assume_expr_non_null<'db>(ctx: &mut InferenceContext<'db>, expr: ExprId<'db>) {
    for (target, fact) in crate::refinements::non_null_facts(ctx, expr) {
        ctx.refinements.narrow_target(&target, fact);
    }
}

/// Record that `expr` evaluated to `null` in Kotlin (for an Elvis fallback
/// `x ?: y`): narrow the place `expr` names to `Null` and apply any
/// `returns(null) implies` contract facts recorded for `expr`.
fn assume_expr_null<'db>(ctx: &mut InferenceContext<'db>, expr: ExprId<'db>) {
    if let Some(target) = super::resolve_fact_target(ctx, expr) {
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

/// Schedule a Kotlin safe call `x?.f(a)`, or the whole chain
/// `x?.f(a)?.g(b)` it ends: the receiver `x`, then each selector, which runs
/// only when `x` and the links before it gave a value. A selector, its
/// arguments and its lambdas see the place `x` names as non-null and every
/// fact the links before it proved, and the code after the chain keeps the
/// facts common to the paths that skip a link. The chain has one snapshot
/// and one join, however long it is, because a snapshot for each link would
/// copy the facts of all the links before it. Only the last selector gives the
/// chain its value, so the type expected of the chain reaches no receiver
/// before it. Returns `x`.
pub(super) fn sched_safe_chain<'db>(
    ctx: &InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    chain: ExprId<'db>,
) -> ExprId<'db> {
    let exprs = &ctx.bwsm.body.exprs;
    // Each link with its selector, the last link first. A receiver typed
    // already, one that a desugaring shares, starts the chain.
    let mut links = Vec::new();
    let mut receiver = chain;
    while let vlie_hir::Expr::SafeCall {
        receiver: inner,
        call,
    } = &exprs[receiver]
        && (receiver == chain || ctx.in_progress.expr_tys.get(receiver).is_none())
    {
        links.push((receiver, *call));
        receiver = *inner;
    }
    push_post(stack, PostStep::JoinSafeCall(chain));
    if let Some(&(_, last)) = links.first() {
        stack.push(Step::AssumeNonNull(last));
    }
    for (index, &(link, selector)) in links.iter().enumerate() {
        push_post(stack, PostStep::Expr(link));
        if index == 0 {
            sched_child(stack, selector);
        } else {
            sched_child_with_expected(stack, selector, Expected::Nothing);
        }
        if let Some(&(prev_link, before)) = links.get(index + 1) {
            stack.push(Step::SettleSafeCallReceiver(prev_link));
            stack.push(Step::AssumeNonNull(before));
            stack.push(Step::SkipSafeCallLink);
        }
    }
    stack.push(Step::SettleSafeCallReceiver(receiver));
    stack.push(Step::AssumeNonNull(receiver));
    stack.push(Step::SaveRefinements);
    sched_child_with_expected(stack, receiver, Expected::Nothing);
    receiver
}

/// Schedule a lambda body: `expected` becomes both the body's
/// expected type and the target of every `return` inside it. Push order is
/// arranged so both frames are live for the whole of the body's subtree;
/// [`super::func::begin_lambda_body`] and [`super::func::finish_lambda_body`]
/// manage refinement entry/exit around the body.
pub(super) fn sched_body<'db>(
    stack: &mut Vec<Step<'db>>,
    body: ExprId<'db>,
    expected: Expected<'db>,
) {
    stack.push(Step::PopReturnTarget);
    stack.push(Step::PopExpected);
    sched_child(stack, body);
    let returned = expected.ty().cloned();
    stack.push(Step::PushExpected(expected));
    stack.push(Step::PushReturnTarget(returned));
}

/// Schedule `child` as an operand of a parent expression. When `standalone`
/// is `true`, `child` is isolated from the enclosing expected-type frame
/// with `Expected::Nothing` (used for Java non-poly operands per JLS §15.12
/// and for Kotlin operator convention receivers and arguments); when
/// `false`, `child` inherits the current expected-type frame.
pub(super) fn sched_operand<'db>(stack: &mut Vec<Step<'db>>, child: ExprId<'db>, standalone: bool) {
    if standalone {
        sched_child_with_expected(stack, child, Expected::Nothing);
    } else {
        sched_child(stack, child);
    }
}

/// Schedule `child` for evaluation. Its subtree runs to completion (enter…record)
/// before the next item popped after it.
pub(super) fn sched_child<'db>(stack: &mut Vec<Step<'db>>, child: ExprId<'db>) {
    stack.push(Step::Eval(child));
}

/// Schedule a statement for evaluation.
pub(super) fn sched_stmt<'db>(stack: &mut Vec<Step<'db>>, stmt: StmtId<'db>) {
    stack.push(Step::EvalStmt(stmt));
}

/// Schedule `child` for evaluation with `expected` pushed for the whole of its
/// subtree. Push order is arranged so that, once these steps are popped,
/// `expected` is pushed, the child's subtree runs, then `expected` is popped.
pub(super) fn sched_child_with_expected<'db>(
    stack: &mut Vec<Step<'db>>,
    child: ExprId<'db>,
    expected: Expected<'db>,
) {
    stack.push(Step::PopExpected);
    stack.push(Step::Eval(child));
    stack.push(Step::PushExpected(expected));
}

/// Push a post-child step to run after everything scheduled *after* this call
/// (and so popped before it) has completed.
///
/// Because the worklist is LIFO, schedule a post step **before** scheduling
/// the children it depends on, so the children run first and the step runs
/// once they are all recorded.
pub(super) fn push_post<'db>(stack: &mut Vec<Step<'db>>, post: PostStep<'db>) {
    stack.push(Step::Post(post));
}
