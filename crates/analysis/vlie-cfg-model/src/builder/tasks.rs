// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::{CfgBuilder, FinallyRoute, MatchState, TryState, WhenTest};
use crate::{BasicBlockId, Cfg, CfgOp, NestedGraph, Terminator};
use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use std::sync::Arc;
use vlie_hir_queries::{
    BindingId, ExprId, PatId, StmtId,
    flow::{FlowEdgeKind, FlowPoint},
};

/// A step of the depth-first walk. A task may schedule children and a
/// continuation, in reverse execution order. Children with their own entry
/// block set it explicitly; expression lists thread the previous result.
pub(super) enum Task<'a, 'db> {
    Expr(ExprId<'db>),
    ExprAt(Option<ExprId<'db>>, BasicBlockId<'db>),
    /// The selector of a safe call, which runs in `block` when `receiver`,
    /// which has been evaluated, isn't null.
    SelectorAt {
        receiver: ExprId<'db>,
        selector: ExprId<'db>,
        block: BasicBlockId<'db>,
    },
    /// An expression whose operands have been evaluated.
    Evaluated(ExprId<'db>),
    Exprs(&'a [ExprId<'db>]),
    Block {
        stmts: &'a [StmtId<'db>],
        tail: Option<ExprId<'db>>,
    },
    Stmt(StmtId<'db>),
    EnsureBlock,
    SetCurrent(BasicBlockId<'db>),
    Emit(CfgOp<'db>),
    Goto(BasicBlockId<'db>),
    ParamDefault(ExprId<'db>),
    InvokeCallLambdas(ExprId<'db>),
    InvokeNested(PendingCallback<'db>),
    FinishLambda {
        parent: Box<CfgBuilder<'a, 'db>>,
        lambda: ExprId<'db>,
        block: BasicBlockId<'db>,
    },
    TypeCheck {
        expr: ExprId<'db>,
        binding: Option<BindingId<'db>>,
        pattern: Option<PatId<'db>>,
    },
    Declare {
        pat: PatId<'db>,
        value: Option<ExprId<'db>>,
        loop_variable: bool,
    },
    CompoundWrite {
        expr: ExprId<'db>,
        target: ExprId<'db>,
    },
    Yield(ExprId<'db>),
    Jump {
        jump: Jump<'db>,
        source: ExprId<'db>,
    },
    RouteFinally(Box<FinallyRoute<'db>>),
    Condition {
        current: BasicBlockId<'db>,
        expr: ExprId<'db>,
        targets: ConditionTargets<'db>,
    },
    Branch {
        expr: ExprId<'db>,
        targets: ConditionTargets<'db>,
        constant: Option<bool>,
    },
    IfElse {
        else_expr: Option<ExprId<'db>>,
        else_block: BasicBlockId<'db>,
    },
    Join(Option<BasicBlockId<'db>>),
    NullBranch(ExprId<'db>),
    FinishLabel(BasicBlockId<'db>),
    FinishLoop(BasicBlockId<'db>),
    FinishAssert(BasicBlockId<'db>),
    Match(ExprId<'db>),
    Pattern(SmallVec<[PatId<'db>; 4]>),
    StartWhenTest(WhenTest<'a, 'db>),
    FinishWhenTest {
        test: WhenTest<'a, 'db>,
        part: PatId<'db>,
    },
    MatchPatternDone(Box<MatchState<'a, 'db>>),
    MatchArmDone(Box<MatchState<'a, 'db>>),
    TryBodyDone(Box<TryState<'a, 'db>>),
    CatchDone(Box<TryState<'a, 'db>>),
    NormalFinallyDone(Box<TryState<'a, 'db>>),
    ExceptionalFinallyDone {
        state: Box<TryState<'a, 'db>>,
        raise: Option<BasicBlockId<'db>>,
    },
}

const _: () = assert!(size_of::<Task<'static, 'static>>() <= 64);

/// A literal's nested graph has been created at its argument position.
/// Its in-place execution and non-local exits belong to the owning call,
/// after evaluation of the other arguments.
pub(super) struct PendingCallback<'db> {
    lambda: ExprId<'db>,
    index: u32,
    jumps: Vec<(ExprId<'db>, Jump<'db>)>,
}

#[derive(Clone, Copy)]
pub(super) enum Jump<'db> {
    /// A `return` from the body the graph is of.
    Return,
    Throw,
    Break(ExprId<'db>),
    Continue(ExprId<'db>),
    /// An inline lambda jumps to a loop in a graph around it or returns from
    /// a lambda or the function around it ([`Cfg::nonlocal_exits`]).
    External(ExprId<'db>),
    /// A `break` or `continue` to a label nothing around it has.
    Nowhere,
}

#[derive(Clone, Copy)]
pub(super) struct ConditionTargets<'db> {
    pub(super) then_block: BasicBlockId<'db>,
    pub(super) else_block: BasicBlockId<'db>,
    /// An entire loop test can fold to its taken edge (JLS 14.22).
    /// A source `if` keeps both edges for conditional compilation.
    pub(super) fold: bool,
}

impl<'a, 'db> CfgBuilder<'a, 'db> {
    /// The graph, with the locals the body's declarations assign, which the
    /// caller gives every graph of the body ([`CfgBuilder::finish`]).
    pub(super) fn build(mut self) -> (Cfg<'db>, FxHashSet<BindingId<'db>>) {
        self.schedule_root();
        while let Some(task) = self.tasks.pop() {
            self.run(task);
        }
        self.finish(Arc::default())
    }

    fn schedule_root(&mut self) {
        let defaults = match self.enclosing_lambda {
            Some(lambda) => match self
                .skeleton
                .control(vlie_hir_queries::HirNode::Expr(lambda))
            {
                Some(vlie_hir_queries::flow::FlowControl::Lambda { defaults, .. }) => {
                    defaults.as_slice()
                }
                _ => &[],
            },
            None => self.skeleton.root_defaults(),
        };
        self.current = Some(self.entry);
        self.tasks.push(Task::Goto(self.exit));
        self.tasks.extend(self.root.map(Task::Expr));
        self.tasks
            .extend(defaults.iter().rev().copied().map(Task::ParamDefault));
    }

    fn run(&mut self, task: Task<'a, 'db>) {
        match task {
            Task::Expr(expr) => {
                if let Some(block) = self.current {
                    self.lower_expr(expr, block);
                }
            }
            Task::ExprAt(expr, block) => {
                self.current = Some(block);
                self.tasks.extend(expr.map(Task::Expr));
            }
            Task::SelectorAt {
                receiver,
                selector,
                block,
            } => {
                self.current = Some(block);
                self.lower_selector(receiver, selector, block);
            }
            Task::Evaluated(expr) => {
                if let Some(block) = self.current {
                    self.record_block(expr, block);
                    self.emit(block, CfgOp::Expr(expr));
                }
            }
            Task::Exprs(exprs) => {
                if self.current.is_some()
                    && let Some((&expr, rest)) = exprs.split_first()
                {
                    if !rest.is_empty() {
                        self.tasks.push(Task::Exprs(rest));
                    }
                    self.tasks.push(Task::Expr(expr));
                }
            }
            Task::Block { stmts, tail } => self.lower_block(stmts, tail),
            Task::Stmt(stmt) => self.lower_stmt(stmt),
            Task::EnsureBlock => {
                if self.current.is_none() {
                    self.current = Some(self.new_block());
                }
            }
            Task::SetCurrent(block) => self.current = Some(block),
            Task::Emit(op) => {
                if let Some(block) = self.current {
                    self.emit(block, op);
                }
            }
            Task::Goto(target) => {
                if let Some(block) = self.current {
                    self.set_goto(block, target);
                }
            }
            Task::ParamDefault(default) => self.lower_param_default(default),
            Task::FinishLambda {
                parent,
                lambda,
                block,
            } => self.finish_lambda(*parent, lambda, block),
            Task::TypeCheck {
                expr,
                binding,
                pattern,
            } => self.finish_type_check(expr, binding, pattern),
            Task::Declare {
                pat,
                value,
                loop_variable,
            } => self.finish_declaration(pat, value, loop_variable),
            Task::CompoundWrite { expr, target } => self.finish_compound_write(expr, target),
            Task::Yield(expr) => self.finish_yield(expr),
            Task::Jump { jump, source } => self.lower_jump(jump, source),
            Task::InvokeCallLambdas(call) => {
                for &lambda in self.skeleton.call_lambdas(call).iter().rev() {
                    if let Some(callback) = self.pending_callbacks.remove(&(call, lambda)) {
                        self.tasks.push(Task::InvokeNested(callback));
                    }
                }
            }
            Task::InvokeNested(callback) => {
                if let Some(block) = self.current {
                    self.schedule_nested_exits(
                        callback.lambda,
                        callback.index,
                        block,
                        callback.jumps,
                    );
                }
            }
            Task::RouteFinally(route) => self.route_through_finally(route),
            Task::Condition {
                current,
                expr,
                targets,
            } => self.lower_condition(current, expr, targets),
            Task::Branch {
                expr,
                targets,
                constant,
            } => self.finish_condition(expr, targets, constant),
            Task::IfElse {
                else_expr,
                else_block,
            } => {
                self.tasks.push(Task::Join(self.current));
                self.tasks.push(Task::ExprAt(else_expr, else_block));
            }
            Task::Join(first) => self.current = self.join(&[first, self.current]),
            Task::NullBranch(outer) => self.lower_null_branch(outer),
            Task::FinishLabel(target) => {
                self.labeled_block_stack.pop();
                if let Some(end) = self.current {
                    self.set_goto(end, target);
                }
                self.current = Some(target);
            }
            Task::FinishLoop(target) => {
                self.loop_stack.pop();
                self.current = Some(target);
            }
            Task::FinishAssert(after) => {
                if let Some(end) = self.current {
                    self.throw_to_handler(end);
                }
                self.current = Some(after);
            }
            Task::Match(expr) => {
                if let Some(block) = self.current {
                    self.lower_match(expr, block);
                }
            }
            Task::Pattern(pending) => self.lower_pattern_exprs(pending),
            Task::StartWhenTest(test) => self.start_when_test(test),
            Task::FinishWhenTest { test, part } => self.finish_when_test(test, part),
            Task::MatchPatternDone(state) => self.lower_match_arm_body(state),
            Task::MatchArmDone(state) => self.finish_match_arm(state),
            Task::TryBodyDone(state) => self.finish_try_body(state),
            Task::CatchDone(state) => self.finish_catch(state),
            Task::NormalFinallyDone(state) => self.finish_normal_finally(state),
            Task::ExceptionalFinallyDone { state, raise } => {
                self.finish_exceptional_finally(&state, raise);
            }
        }
    }

    /// The omitted-argument path evaluates the default, then rejoins the path
    /// taken by a call that supplies the argument.
    fn lower_param_default(&mut self, default: ExprId<'db>) {
        let Some(from) = self.current else {
            return;
        };
        let omitted = self.new_block();
        let join = self.new_block();
        let evaluated = FlowPoint::Enter(vlie_hir_queries::HirNode::Expr(default));
        let successors = self.successors(FlowPoint::DefaultArgument(default));
        let arms = successors
            .iter()
            .filter_map(|edge| {
                (edge.target == evaluated && edge.kind == FlowEdgeKind::Branch)
                    .then_some((None, omitted))
            })
            .collect();
        let supplied = successors
            .iter()
            .any(|edge| edge.target != evaluated && edge.kind == FlowEdgeKind::Branch);
        self.set_terminator(
            from,
            crate::Terminator::Switch {
                scrutinee: default,
                arms,
                default: supplied.then_some(join),
            },
        );
        self.tasks.push(Task::SetCurrent(join));
        self.tasks.push(Task::Goto(join));
        self.tasks.push(Task::ExprAt(Some(default), omitted));
    }

    pub(super) fn start_lambda(
        &mut self,
        lambda: ExprId<'db>,
        body: ExprId<'db>,
        params: &'a [PatId<'db>],
        block: BasicBlockId<'db>,
    ) {
        self.emit(block, CfgOp::Expr(lambda));
        let mut inner = CfgBuilder::new(
            self.body,
            self.scopes,
            self.constants,
            self.uncovered_groups,
            self.locals.clone(),
            self.typed_flow,
        );
        inner.root = Some(body);
        inner.params = params;
        inner.lambda_body = true;
        inner.enclosing_lambda = Some(lambda);
        inner.kotlin = self.kotlin.as_mut().map(|flow| super::KotlinFlow {
            finallys: Vec::new(),
            assignment_rebinds: flow.assignment_rebinds,
            value_callees: flow.value_callees,
            source: flow.source,
        });
        // A local declared outside the lambda keeps how its declaration
        // assigned it, so assignment in the lambda can distinguish that case.
        inner.declared_with_value = std::mem::take(&mut self.declared_with_value);

        // Suspend the enclosing graph on the same task stack. Its builder has
        // an empty worklist while the lambda builds with fresh flow frames.
        let mut parent = std::mem::replace(self, inner);
        self.tasks = std::mem::take(&mut parent.tasks);
        self.tasks.push(Task::FinishLambda {
            parent: Box::new(parent),
            lambda,
            block,
        });
        self.schedule_root();
    }

    fn finish_lambda(
        &mut self,
        parent: CfgBuilder<'a, 'db>,
        lambda: ExprId<'db>,
        block: BasicBlockId<'db>,
    ) {
        let mut inner = std::mem::replace(self, parent);
        self.tasks = std::mem::take(&mut inner.tasks);
        let returns = std::mem::take(&mut inner.outer_returns);
        // The body's graph hands every graph the finished set.
        let (graph, declared) = inner.finish(Arc::default());
        self.declared_with_value = declared;
        let invocation = self.skeleton.lambda_invocation_point(lambda);
        let successors = self.successors(invocation);
        let invoked = successors
            .iter()
            .any(|edge| edge.kind == FlowEdgeKind::LambdaEntry);
        let bypass = successors
            .iter()
            .any(|edge| edge.kind == FlowEdgeKind::Normal);
        let index = self.nested.len() as u32;
        let mut jumps = Vec::new();
        if invoked {
            jumps = self.jumps_out_of(lambda);
            jumps.extend(self.returns_out_of(&graph, returns));
        }
        self.nested.push(NestedGraph {
            lambda,
            graph,
            invoked_in_place: invoked,
            called_in_place: invoked && !bypass,
        });
        if !invoked {
            self.emit(block, CfgOp::Nested(index));
            self.current = Some(block);
        } else if let Some(call) = self.skeleton.lambda_call(lambda) {
            self.pending_callbacks.insert(
                (call, lambda),
                PendingCallback {
                    lambda,
                    index,
                    jumps,
                },
            );
            self.current = Some(block);
        } else {
            self.schedule_nested_exits(lambda, index, block, jumps);
        }
    }

    /// Where each `break` and `continue` of `lambda` that leaves its graph
    /// goes in this one.
    fn jumps_out_of(&self, lambda: ExprId<'db>) -> Vec<(ExprId<'db>, Jump<'db>)> {
        self.typed_flow
            .nonlocal_loop_jumps(lambda)
            .iter()
            .map(|jump| {
                let route = self
                    .loop_stack
                    .iter()
                    .rev()
                    .find(|frame| frame.expr == jump.target)
                    .map_or(Jump::External(jump.source), |_| match jump.kind {
                        vlie_hir_queries::LoopJump::Break => Jump::Break(jump.target),
                        vlie_hir_queries::LoopJump::Continue => Jump::Continue(jump.target),
                    });
                (jump.source, route)
            })
            .collect()
    }

    /// Where each of `returns`, the `return` expressions of the nested `graph`
    /// that leave it for one around it, goes in this one: out of the lambda
    /// or function whose graph this is, or further out. A `return` in dead
    /// code goes nowhere.
    fn returns_out_of(
        &mut self,
        graph: &Cfg<'db>,
        returns: Vec<(ExprId<'db>, Option<ExprId<'db>>)>,
    ) -> Vec<(ExprId<'db>, Jump<'db>)> {
        if returns.is_empty() {
            return Vec::new();
        }
        let reachable = crate::reachable_blocks(graph);
        let reached_jumps: rustc_hash::FxHashSet<ExprId<'db>> = graph
            .nonlocal_exits
            .iter()
            .filter(|&&(_, block)| reachable.contains(&block))
            .map(|&(jump, _)| jump)
            .collect();
        let mut seen = rustc_hash::FxHashSet::default();
        let mut routes: Vec<(ExprId<'db>, Jump<'db>)> = Vec::with_capacity(returns.len());
        for (ret, left) in returns {
            // Each copy of a `finally` has the `return` expressions in it.
            if !reached_jumps.contains(&ret) || !seen.insert(ret) {
                continue;
            }
            let route = self.route_return(ret, left);
            routes.push((ret, route));
        }
        routes
    }

    /// Split the callback's normal completion from each of `jumps`, the
    /// jumps out of it with where each goes in this graph, through its
    /// `finally` blocks. A jump to a further enclosing graph keeps its
    /// identity. A lambda that the call must run and that never completes
    /// normally ends the path, as a call of type `Nothing` does: the code
    /// after it is dead and starts from the facts before the lambda.
    fn schedule_nested_exits(
        &mut self,
        lambda: ExprId<'db>,
        index: u32,
        block: BasicBlockId<'db>,
        jumps: Vec<(ExprId<'db>, Jump<'db>)>,
    ) {
        let bypass = !self.nested[index as usize].called_in_place;
        let successors = self.successors(FlowPoint::LambdaReturn(lambda));
        let returns = successors
            .iter()
            .any(|edge| edge.kind == FlowEdgeKind::LambdaExit);
        let repeats = successors
            .iter()
            .any(|edge| edge.kind == FlowEdgeKind::Back);
        if returns && !bypass && !repeats && jumps.is_empty() {
            self.emit(block, CfgOp::Nested(index));
            self.current = Some(block);
            return;
        }
        let dispatch = if bypass || repeats {
            self.new_block()
        } else {
            block
        };
        let ran = self.new_block();
        self.emit(ran, CfgOp::Nested(index));
        let next = if bypass || repeats {
            Some(self.new_block())
        } else if returns {
            Some(ran)
        } else {
            // Dead lexical code starts from the invoked callback's exit,
            // after its assignments, not from its invocation dispatch.
            self.after_jump(ran)
        };
        if bypass {
            self.set_terminator(
                block,
                Terminator::Switch {
                    scrutinee: lambda,
                    arms: Box::new([(None, dispatch)]),
                    default: next,
                },
            );
        } else if dispatch != block {
            self.set_goto(block, dispatch);
        }
        if !returns {
            self.throw_to_handler(ran);
        } else if repeats {
            self.set_terminator(
                ran,
                Terminator::Switch {
                    scrutinee: lambda,
                    arms: Box::new([(None, dispatch)]),
                    default: next,
                },
            );
        } else if let Some(next) = next
            && next != ran
        {
            self.set_goto(ran, next);
        }
        self.tasks.extend(next.map(Task::SetCurrent));
        if jumps.is_empty() {
            self.set_goto(dispatch, ran);
            return;
        }
        let mut arms = Vec::new();
        for (source, route) in jumps {
            let target = self.new_block();
            self.emit(target, CfgOp::NestedExit(index, source));
            arms.push((None, target));
            self.tasks.push(Task::Jump {
                jump: route,
                source,
            });
            self.tasks.push(Task::SetCurrent(target));
        }
        self.set_terminator(
            dispatch,
            Terminator::Switch {
                scrutinee: lambda,
                arms: arms.into_boxed_slice(),
                default: Some(ran),
            },
        );
    }
}
