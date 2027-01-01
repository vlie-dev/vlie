// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Worklist step definitions, scheduling helpers, and the statically
//! monomorphized [`ExprWalk`] trait.

use vlie_hir_queries::{BinaryOp, ExprId, StmtId};
use vlie_type_model::{InferTy, Type};

use crate::context::{Expected, InferenceContext};
use vlie_inference_refinements::{NarrowTarget, Narrowing};

/// Zero-sized, statically monomorphized expression walk driver.
///
/// Implemented once by `WorklistWalk` in `vlie-inference-bodies`, breaking mutual
/// recursion across the walk crates with zero dynamic dispatch (`dyn`).
pub trait ExprWalk<'db>: Copy {
    /// Evaluate `root` to completion on the worklist and return its type.
    fn infer_expr(ctx: &mut InferenceContext<'db>, root: ExprId<'db>) -> InferTy<'db>;
    /// Walk a function or local-class body to completion.
    fn walk_body(ctx: &mut InferenceContext<'db>);
    /// Re-attribute a polymorphic argument in place against a solved target type.
    fn retype_poly_argument_in_place(
        ctx: &mut InferenceContext<'db>,
        arg_id: ExprId<'db>,
        target: Type<'db>,
    ) -> Option<Type<'db>>;
    /// Finish a call expression after its arguments have been evaluated.
    fn post_call_args(ctx: &mut InferenceContext<'db>, expr_id: ExprId<'db>);
    /// Resolve a Kotlin operator convention call.
    fn infer_operator_call(
        ctx: &mut InferenceContext<'db>,
        expr_id: ExprId<'db>,
        receiver: ExprId<'db>,
        convention: vlie_name_resolution::ConventionName,
        args: &[ExprId<'db>],
    ) -> Option<InferTy<'db>>;
    /// Infer a Kotlin callable reference expression (`::foo`, `A::bar`, `x::baz`).
    fn infer_kotlin_callable_ref(
        ctx: &mut InferenceContext<'db>,
        expr_id: ExprId<'db>,
        receiver: Option<ExprId<'db>>,
        type_ref: Option<&vlie_item_tree::TypeRef>,
        method_name: &str,
    ) -> InferTy<'db>;
    /// Record what `it` names where the body declares a local class.
    fn record_implicit_it_at_class(
        ctx: &mut InferenceContext<'db>,
        class: vlie_hir_queries::InnerClass,
    ) -> Option<vlie_hir_queries::ParameterlessLambda<'db>>;
    /// Choose the most specific extension property from `names` on `receiver`.
    fn most_specific_extension_property(
        ctx: &InferenceContext<'db>,
        names: &[vlie_name_resolution::ResolvedName<'db>],
        dispatch: Option<Type<'db>>,
        receiver: Type<'db>,
    ) -> Option<vlie_name_resolution::ResolvedName<'db>>;
    /// Resolve callback candidates for a Kotlin operator call.
    fn operator_callback_candidates(
        ctx: &InferenceContext<'db>,
        expr_id: ExprId<'db>,
        method_name: &str,
        args: &[ExprId<'db>],
        operand: ExprId<'db>,
        receiver: &InferTy<'db>,
    ) -> crate::state::CallCandidates<'db>;
    /// Extract positive and negative flow narrowings implied by `condition`.
    fn narrowings_of(
        ctx: &InferenceContext<'db>,
        condition: ExprId<'db>,
    ) -> (
        vlie_inference_refinements::NarrowingVec<'db>,
        vlie_inference_refinements::NarrowingVec<'db>,
    );
}

/// The post-child logic of an expression or a statement, run once the children
/// it waits on have been evaluated. A closed set, so the walk boxes no closure
/// per expression: each variant carries the node's id and the few values the
/// logic computed before its children ran, and everything else is read again
/// from the HIR node. Kept at most 32 bytes, because a larger step makes every
/// worklist push and pop dearer than the box it replaces (ADR-0862).
pub enum PostStep<'db> {
    /// The post-child step `super::expr::eval_one` schedules for the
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
    /// right operand (`super::flow::narrows_rhs`), once the right operand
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
pub enum Step<'db> {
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
    DeclareClass(vlie_hir_queries::InnerClass),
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
pub fn sched_safe_chain<'db>(
    ctx: &InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    chain: ExprId<'db>,
) -> ExprId<'db> {
    let exprs = &ctx.bwsm.body.exprs;
    // Each link with its selector, the last link first. A receiver typed
    // already, one that a desugaring shares, starts the chain.
    let mut links = Vec::new();
    let mut receiver = chain;
    while let vlie_hir_queries::Expr::SafeCall {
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
/// `super::func::begin_lambda_body` and `super::func::finish_lambda_body`
/// manage refinement entry/exit around the body.
pub fn sched_body<'db>(stack: &mut Vec<Step<'db>>, body: ExprId<'db>, expected: Expected<'db>) {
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
pub fn sched_operand<'db>(stack: &mut Vec<Step<'db>>, child: ExprId<'db>, standalone: bool) {
    if standalone {
        sched_child_with_expected(stack, child, Expected::Nothing);
    } else {
        sched_child(stack, child);
    }
}

/// Schedule `child` for evaluation. Its subtree runs to completion (enter…record)
/// before the next item popped after it.
pub fn sched_child<'db>(stack: &mut Vec<Step<'db>>, child: ExprId<'db>) {
    stack.push(Step::Eval(child));
}

/// Schedule a statement for evaluation.
pub fn sched_stmt<'db>(stack: &mut Vec<Step<'db>>, stmt: StmtId<'db>) {
    stack.push(Step::EvalStmt(stmt));
}

/// Schedule `child` for evaluation with `expected` pushed for the whole of its
/// subtree. Push order is arranged so that, once these steps are popped,
/// `expected` is pushed, the child's subtree runs, then `expected` is popped.
pub fn sched_child_with_expected<'db>(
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
pub fn push_post<'db>(stack: &mut Vec<Step<'db>>, post: PostStep<'db>) {
    stack.push(Step::Post(post));
}
