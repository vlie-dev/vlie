// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::branch::{enter, entered_expression, exit};
use vlie_hir_queries::flow::{FlowControl, FlowEdgeKind as Edge, FlowPoint};
use vlie_hir_queries::{CatchClause, ExprId, HirNode};

use super::{
    CfgBuilder, FinallyFrame, Jump, LabeledBlockFrame, LoopFrame, NormalFinally, SwitchBreakFrame,
    SwitchJoinFrame, Task,
};
use crate::{BasicBlockId, Terminator};

pub(super) struct FinallyRoute<'db> {
    jump: BasicBlockId<'db>,
    target: Terminator<'db>,
    target_depth: usize,
    /// The jump that leaves the lambda for a graph around it.
    external: Option<ExprId<'db>>,
    suspended: SuspendedFrames<'db>,
}

/// Frames hidden while a route lowers its finally copies, innermost first.
#[derive(Default)]
struct SuspendedFrames<'db> {
    finallys: Vec<FinallyFrame<'db>>,
    handlers: Vec<BasicBlockId<'db>>,
    loops: Vec<LoopFrame<'db>>,
    switch_breaks: Vec<SwitchBreakFrame<'db>>,
    labeled_blocks: Vec<LabeledBlockFrame<'db>>,
    switch_joins: Vec<SwitchJoinFrame<'db>>,
}

impl<'db> SuspendedFrames<'db> {
    fn hide(&mut self, builder: &mut CfgBuilder<'_, 'db>, frame: FinallyFrame<'db>) {
        self.handlers
            .extend(builder.handler_stack.drain(frame.handler_depth..).rev());
        self.loops
            .extend(builder.loop_stack.drain(frame.loop_depth..).rev());
        self.switch_breaks.extend(
            builder
                .switch_break_stack
                .drain(frame.switch_break_depth..)
                .rev(),
        );
        self.labeled_blocks.extend(
            builder
                .labeled_block_stack
                .drain(frame.labeled_block_depth..)
                .rev(),
        );
        self.switch_joins.extend(
            builder
                .switch_join_stack
                .drain(frame.switch_join_depth..)
                .rev(),
        );
        self.finallys.push(frame);
    }

    fn restore(self, builder: &mut CfgBuilder<'_, 'db>) {
        builder
            .finally_stack
            .extend(self.finallys.into_iter().rev());
        builder
            .handler_stack
            .extend(self.handlers.into_iter().rev());
        builder.loop_stack.extend(self.loops.into_iter().rev());
        builder
            .switch_break_stack
            .extend(self.switch_breaks.into_iter().rev());
        builder
            .labeled_block_stack
            .extend(self.labeled_blocks.into_iter().rev());
        builder
            .switch_join_stack
            .extend(self.switch_joins.into_iter().rev());
    }
}

#[derive(Clone, Copy)]
struct FinallyCopies<'db> {
    expr: ExprId<'db>,
    normal: BasicBlockId<'db>,
    exceptional: BasicBlockId<'db>,
}

pub(super) struct TryState<'a, 'db> {
    outer: ExprId<'db>,
    body: ExprId<'db>,
    catches: &'a [CatchClause<'db>],
    catch_points: Vec<ExprId<'db>>,
    catch_blocks: Vec<BasicBlockId<'db>>,
    next_catch: usize,
    finally: Option<FinallyCopies<'db>>,
    try_entry: BasicBlockId<'db>,
    outer_handler: BasicBlockId<'db>,
    closes_resource: bool,
    conts: Vec<Option<BasicBlockId<'db>>>,
}

/// A malformed jump has no materialized destination.
fn jump_to<'db>(target: Option<BasicBlockId<'db>>) -> Terminator<'db> {
    target.map_or(Terminator::Unreachable, Terminator::Goto)
}

impl<'a, 'db> CfgBuilder<'a, 'db> {
    pub(super) fn lower_jump(&mut self, jump: Jump<'db>, source: ExprId<'db>) {
        let Some(block) = self.current else {
            return;
        };
        let external = match jump {
            Jump::External(source) => Some(source),
            _ => None,
        };
        let target = match jump {
            Jump::Return => Terminator::Return { exit: self.exit },
            Jump::External(_) => Terminator::Goto(self.exit),
            Jump::Throw => {
                self.throw_to_handler(block);
                self.current = self.after_jump(block);
                return;
            }
            Jump::Nowhere => jump_to(None),
            Jump::Break(owner) => jump_to(self.break_frame(owner)),
            Jump::Continue(owner) => jump_to(self.loop_frame(owner).map(|f| f.continue_target)),
        };
        self.lower_transfer(block, target, source, external);
    }

    /// Materialize the finally route selected by the structural stage. A
    /// non-local exit can cross several callable graphs; each materializes the
    /// part of its route whose frames are active in that graph.
    pub(super) fn lower_transfer(
        &mut self,
        block: BasicBlockId<'db>,
        target: Terminator<'db>,
        source: ExprId<'db>,
        external: Option<ExprId<'db>>,
    ) {
        let mut target_depth = self.finally_stack.len();
        if let Some(FlowControl::Jump { transfer, .. }) =
            self.skeleton.control(HirNode::Expr(source))
        {
            for &clause in transfer.finally_clauses() {
                if target_depth > 0 && self.finally_stack[target_depth - 1].finally_expr == clause {
                    target_depth -= 1;
                }
            }
        }
        if self.finally_stack.len() > target_depth {
            self.route_through_finally(Box::new(FinallyRoute {
                jump: block,
                target,
                target_depth,
                external,
                suspended: SuspendedFrames::default(),
            }));
        } else {
            self.finish_jump(block, target, external);
        }
    }

    /// Run one pending finally copy at a time, with the handlers and jump
    /// targets visible at its source. A jump from the copy can override the
    /// pending exit and still run enclosing finally bodies (JLS 14.20.2).
    pub(super) fn route_through_finally(&mut self, mut route: Box<FinallyRoute<'db>>) {
        if let Some(from) = self.current
            && self.finally_stack.len() > route.target_depth
            && let Some(frame) = self.finally_stack.pop()
        {
            let finally = frame.finally_expr;
            route.suspended.hide(self, frame);
            let entry = self.new_block();
            self.set_goto(from, entry);
            self.tasks.push(Task::RouteFinally(route));
            self.tasks.push(Task::ExprAt(Some(finally), entry));
        } else {
            let FinallyRoute {
                suspended,
                jump,
                target,
                external,
                ..
            } = *route;
            suspended.restore(self);
            self.finish_jump(jump, target, external);
        }
    }

    fn finish_jump(
        &mut self,
        jump: BasicBlockId<'db>,
        target: Terminator<'db>,
        external: Option<ExprId<'db>>,
    ) {
        if let Some(end) = self.current {
            self.set_terminator(end, target);
            if let Some(source) = external {
                self.nonlocal_exits.push((source, end));
            }
        }
        self.current = self.after_jump(jump);
    }

    /// Kotlin continues from a jump through a dead edge carrying the facts
    /// at the original jump. Java has no continuation from a jump.
    pub(super) fn after_jump(&mut self, jump: BasicBlockId<'db>) -> Option<BasicBlockId<'db>> {
        self.kotlin.as_ref()?;
        let dead = self.new_block();
        self.blocks[jump].dead_successor = Some(dead);
        Some(dead)
    }

    pub(super) fn throw_to_handler(&mut self, block: BasicBlockId<'db>) {
        let target = self.handler_stack.last().copied().unwrap_or(self.exit);
        self.set_terminator(block, Terminator::Throw { target });
    }

    pub(super) fn lower_try(
        &mut self,
        outer: ExprId<'db>,
        catches: &'a [CatchClause<'db>],
        closes_resource: bool,
        current: BasicBlockId<'db>,
    ) {
        let Some(body) = self.entered_successor(enter(outer)) else {
            return;
        };
        let finally = self
            .edge_by_kind(exit(body), Edge::Normal)
            .and_then(|edge| match edge.target {
                FlowPoint::FinallyEnter { clause, .. } => Some(clause),
                _ => None,
            })
            .map(|expr| FinallyCopies {
                expr,
                normal: self.new_block(),
                exceptional: self.new_block(),
            });
        // Catch entries come from the graph; only binding declarations
        // need HIR payloads. Runtime exception subtypes are outside DA.
        let dispatch_point = self
            .edge_by_kind(enter(body), Edge::Catch)
            .map(|edge| edge.target);
        let catch_points: Vec<_> = dispatch_point
            .into_iter()
            .flat_map(|point| {
                self.successors(point)
                    .into_iter()
                    .filter(|edge| edge.kind == Edge::Catch)
                    .filter_map(|edge| entered_expression(edge.target))
            })
            .collect();
        // An exception in a catch entry block must reach this try's
        // exceptional finally copy when present rather than bypassing it to
        // an enclosing handler (JLS 14.20.2).
        let catch_exc = finally
            .map(|copies| copies.exceptional)
            .or_else(|| self.handler_stack.last().copied());
        let catch_blocks: Vec<_> = catch_points
            .iter()
            .map(|_| self.blocks.alloc(crate::cfg::empty_block(catch_exc)))
            .collect();
        let outer_handler = self.handler_stack.last().copied().unwrap_or(self.exit);
        let exception_target = |point| match point {
            FlowPoint::FinallyEnter { clause, .. } => finally
                .filter(|copies| copies.expr == clause)
                .map_or(outer_handler, |copies| copies.exceptional),
            _ => outer_handler,
        };
        let unhandled = dispatch_point.and_then(|point| {
            self.edge_by_kind(point, Edge::Throw)
                .map(|edge| exception_target(edge.target))
        });
        let catch_dispatch = dispatch_point.map(|_| {
            let dispatch = self.new_block();
            // `catch_points` and `catch_blocks` are already in the dispatch
            // point's outgoing edge order.
            let arms = catch_blocks.iter().map(|&b| (None, b)).collect();
            self.set_terminator(
                dispatch,
                Terminator::Switch {
                    scrutinee: body,
                    arms,
                    default: None,
                },
            );
            // An unhandled exception follows the graph's exceptional route,
            // which may run this region's finally before propagating.
            self.blocks[dispatch].exception = unhandled;
            dispatch
        });
        let handler = match self.skeleton.exception_exit(body) {
            FlowPoint::CatchDispatch(owner) if owner == outer => {
                catch_dispatch.unwrap_or(outer_handler)
            }
            point => exception_target(point),
        };
        if let Some(copies) = finally {
            self.finally_stack.push(FinallyFrame {
                finally_expr: copies.expr,
                handler_depth: self.handler_stack.len(),
                loop_depth: self.loop_stack.len(),
                switch_break_depth: self.switch_break_stack.len(),
                labeled_block_depth: self.labeled_block_stack.len(),
                switch_join_depth: self.switch_join_stack.len(),
            });
        }
        // The empty entry block's exception edge carries the state before
        // the try, even when the body has no operations (JLS 16.2.15).
        self.handler_stack.push(handler);
        let try_entry = self.new_block();
        let body_start = self.new_block();
        self.set_goto(current, try_entry);
        self.set_goto(try_entry, body_start);
        self.tasks.push(Task::TryBodyDone(Box::new(TryState {
            outer,
            body,
            catches,
            catch_points,
            catch_blocks,
            next_catch: 0,
            finally,
            try_entry,
            outer_handler,
            closes_resource,
            conts: Vec::new(),
        })));
        self.tasks.push(Task::ExprAt(Some(body), body_start));
    }

    pub(super) fn finish_try_body(&mut self, mut state: Box<TryState<'a, 'db>>) {
        self.handler_stack.pop();
        let body = state.body;
        self.connect_protected_end(&mut state, body);
        // An exception from a catch reaches the exceptional finally copy or
        // propagates to the enclosing handler (JLS 14.20.2).
        self.handler_stack
            .extend(state.finally.map(|copies| copies.exceptional));
        self.lower_next_catch(state);
    }

    fn connect_protected_end(&mut self, state: &mut TryState<'_, 'db>, source: ExprId<'db>) {
        let Some(end) = self.current else { return };
        let Some(edge) = self.edge_by_kind(exit(source), Edge::Normal) else {
            unreachable!("protected region has no structural completion port");
        };
        match edge.target {
            FlowPoint::FinallyEnter { clause, .. } => {
                let Some(copies) = state.finally.filter(|copies| copies.expr == clause) else {
                    unreachable!("normal protected exit names another region's finally");
                };
                self.set_goto(end, copies.normal);
            }
            target if target == exit(state.outer) => state.conts.push(Some(end)),
            target => unreachable!("protected region exits to an unbound port: {target:?}"),
        }
    }

    fn lower_next_catch(&mut self, mut state: Box<TryState<'a, 'db>>) {
        if let Some(&body) = state.catch_points.get(state.next_catch) {
            let block = state.catch_blocks[state.next_catch];
            let Some(clause) = state.catches.iter().find(|clause| clause.body == body) else {
                unreachable!("catch edge has no binding declaration");
            };
            self.declare(block, clause.binding, Some(clause.body));
            let start = if state.finally.is_some() {
                let start = self.new_block();
                self.set_goto(block, start);
                start
            } else {
                block
            };
            state.next_catch += 1;
            self.tasks.push(Task::CatchDone(state));
            self.tasks.push(Task::ExprAt(Some(body), start));
        } else if let Some(copies) = state.finally {
            // Both normal and exceptional copies run outside their own try.
            self.handler_stack.pop();
            self.finally_stack.pop();
            self.tasks.push(Task::NormalFinallyDone(state));
            self.tasks
                .push(Task::ExprAt(Some(copies.expr), copies.normal));
        } else {
            self.current = self.join(&state.conts);
        }
    }

    pub(super) fn finish_catch(&mut self, mut state: Box<TryState<'a, 'db>>) {
        let body = state.catch_points[state.next_catch - 1];
        self.connect_protected_end(&mut state, body);
        self.lower_next_catch(state);
    }

    pub(super) fn finish_normal_finally(&mut self, mut state: Box<TryState<'a, 'db>>) {
        let Some(copies) = state.finally else {
            unreachable!("normal finally continuation belongs to a try with finally");
        };
        if let (Some(flow), Some(end)) = (&mut self.kotlin, self.current) {
            flow.finallys.push(NormalFinally {
                try_entry: state.try_entry,
                entry: copies.normal,
                end,
            });
        }
        state.conts.push(self.current);

        // A resource close suppresses its own exception when another one
        // is on its way (JLS 14.20.3.1). Both paths re-raise the original.
        let raise = state.closes_resource.then(|| self.new_block());
        if let Some(raise) = raise {
            self.blocks[copies.exceptional].exception = Some(raise);
        }
        self.handler_stack.extend(raise);
        self.tasks
            .push(Task::ExceptionalFinallyDone { state, raise });
        self.tasks
            .push(Task::ExprAt(Some(copies.expr), copies.exceptional));
    }

    pub(super) fn finish_exceptional_finally(
        &mut self,
        state: &TryState<'_, 'db>,
        raise: Option<BasicBlockId<'db>>,
    ) {
        if let Some(raise) = raise {
            self.handler_stack.pop();
            if let Some(end) = self.current {
                self.set_goto(end, raise);
            }
        }
        if let Some(from) = raise.or(self.current) {
            self.set_terminator(
                from,
                Terminator::Throw {
                    target: state.outer_handler,
                },
            );
        }
        self.current = self.join(&state.conts);
    }
}
