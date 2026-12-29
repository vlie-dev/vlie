// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir::{CatchClause, ExprId};

use super::{
    CfgBuilder, FinallyFrame, Jump, LabeledBlockFrame, LoopFrame, NormalFinally, SwitchBreakFrame,
    Task,
};
use crate::{BasicBlockId, Terminator};

pub(super) struct FinallyRoute<'db> {
    jump: BasicBlockId<'db>,
    target: Terminator<'db>,
    target_depth: usize,
    /// Whether the jump is a `return` out of the lambda's enclosing function.
    nonlocal: bool,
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
    switch_joins: Vec<(BasicBlockId<'db>, bool)>,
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
    catches: &'a [CatchClause<'db>],
    catch_blocks: Vec<BasicBlockId<'db>>,
    next_catch: usize,
    finally: Option<FinallyCopies<'db>>,
    try_entry: BasicBlockId<'db>,
    outer_handler: BasicBlockId<'db>,
    closes_resource: bool,
    conts: Vec<Option<BasicBlockId<'db>>>,
}

/// Where a `break` or `continue` to `frame` goes, and the `finally` depth
/// there. One with no frame, outside a loop or to a label nothing has, is an
/// error of its own and goes nowhere: the body doesn't complete through it.
fn jump_to<'db>(frame: Option<(BasicBlockId<'db>, usize)>) -> (Terminator<'db>, usize) {
    match frame {
        Some((target, depth)) => (Terminator::Goto(target), depth),
        None => (Terminator::Unreachable, 0),
    }
}

impl<'a, 'db> CfgBuilder<'a, 'db> {
    pub(super) fn lower_jump(&mut self, jump: Jump<'db>) {
        let Some(block) = self.current else {
            return;
        };
        let nonlocal = matches!(jump, Jump::Return { nonlocal: true });
        let external = match jump {
            Jump::External(source) => Some(source),
            _ => None,
        };
        let (target, target_depth) = match jump {
            Jump::Return { .. } => (Terminator::Return { exit: self.exit }, 0),
            Jump::External(_) => (Terminator::Goto(self.exit), 0),
            Jump::Throw => {
                self.throw_to_handler(block);
                self.current = self.after_jump(block);
                return;
            }
            Jump::Nowhere => jump_to(None),
            Jump::Break(label) => jump_to(self.break_frame(label)),
            Jump::Continue(label) => jump_to(
                self.loop_frame(label)
                    .map(|f| (f.continue_target, f.finally_depth)),
            ),
        };
        if self.finally_stack.len() > target_depth {
            self.route_through_finally(Box::new(FinallyRoute {
                jump: block,
                target,
                target_depth,
                nonlocal,
                external,
                suspended: SuspendedFrames::default(),
            }));
        } else {
            self.finish_jump(block, target, nonlocal, external);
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
                nonlocal,
                external,
                ..
            } = *route;
            suspended.restore(self);
            self.finish_jump(jump, target, nonlocal, external);
        }
    }

    fn finish_jump(
        &mut self,
        jump: BasicBlockId<'db>,
        target: Terminator<'db>,
        nonlocal: bool,
        external: Option<ExprId<'db>>,
    ) {
        if let Some(end) = self.current {
            self.set_terminator(end, target);
            if nonlocal {
                self.nonlocal_returns.push(end);
            }
            if let Some(source) = external {
                self.nonlocal_exits.push((source, end));
            }
        }
        self.current = self.after_jump(jump);
    }

    /// Kotlin continues from a jump through a dead edge carrying the facts
    /// at the original jump. Java has no continuation from a jump.
    fn after_jump(&mut self, jump: BasicBlockId<'db>) -> Option<BasicBlockId<'db>> {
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
        body: ExprId<'db>,
        catches: &'a [CatchClause<'db>],
        finally: Option<ExprId<'db>>,
        closes_resource: bool,
        current: BasicBlockId<'db>,
    ) {
        let finally = finally.map(|expr| FinallyCopies {
            expr,
            normal: self.new_block(),
            exceptional: self.new_block(),
        });

        // A dispatch block reaches every catch. Matching an exception's type
        // to an individual clause is outside this graph's model.
        let catch_blocks: Vec<_> = catches.iter().map(|_| self.new_block()).collect();
        let catch_dispatch = (!catch_blocks.is_empty()).then(|| {
            let dispatch = self.new_block();
            self.set_terminator(
                dispatch,
                Terminator::Switch {
                    scrutinee: body,
                    arms: catch_blocks.iter().map(|&block| (None, block)).collect(),
                    default: None,
                },
            );
            dispatch
        });
        let outer_handler = self.handler_stack.last().copied().unwrap_or(self.exit);
        let handler = catch_dispatch
            .or(finally.map(|copies| copies.exceptional))
            .unwrap_or(outer_handler);

        if let Some(copies) = finally {
            // Exits from both the body and its catches leave this finally.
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
            catches,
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
        self.connect_protected_end(&mut state);
        // An exception from a catch reaches the exceptional finally copy or
        // propagates to the enclosing handler (JLS 14.20.2).
        self.handler_stack
            .extend(state.finally.map(|copies| copies.exceptional));
        self.lower_next_catch(state);
    }

    fn connect_protected_end(&mut self, state: &mut TryState<'_, 'db>) {
        if let Some(end) = self.current {
            if let Some(copies) = state.finally {
                self.set_goto(end, copies.normal);
            } else {
                state.conts.push(Some(end));
            }
        }
    }

    fn lower_next_catch(&mut self, mut state: Box<TryState<'a, 'db>>) {
        if let Some(clause) = state.catches.get(state.next_catch) {
            let block = state.catch_blocks[state.next_catch];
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
            self.tasks.push(Task::ExprAt(Some(clause.body), start));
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
        self.connect_protected_end(&mut state);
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
