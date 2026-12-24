// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir::{CatchClause, ExprId};

use super::{CfgBuilder, FinallyFrame, Jump, NormalFinally, Task};
use crate::{BasicBlockId, Terminator};

pub(super) struct FinallyRoute<'db> {
    jump: BasicBlockId<'db>,
    target: Terminator<'db>,
    target_depth: usize,
    /// Frames and handlers removed so far, in innermost-first order. Restore
    /// them even when a finally copy diverges.
    frames: Vec<FinallyFrame<'db>>,
    handlers: Vec<BasicBlockId<'db>>,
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

impl<'a, 'db> CfgBuilder<'a, 'db> {
    pub(super) fn lower_jump(&mut self, jump: Jump) {
        let Some(block) = self.current else {
            return;
        };
        let (target, target_depth) = match jump {
            Jump::Return => (Terminator::Return { exit: self.exit }, 0),
            Jump::Throw => {
                self.throw_to_handler(block);
                self.current = self.after_jump(block);
                return;
            }
            Jump::Break(label) => {
                let (target, depth) = self.break_frame(label).unwrap_or((self.exit, 0));
                (Terminator::Goto(target), depth)
            }
            Jump::Continue(label) => {
                let (target, depth) = self
                    .loop_frame(label)
                    .map(|f| (f.continue_target, f.finally_depth))
                    .unwrap_or((self.exit, 0));
                (Terminator::Goto(target), depth)
            }
        };
        self.route_through_finally(FinallyRoute {
            jump: block,
            target,
            target_depth,
            frames: Vec::new(),
            handlers: Vec::new(),
        });
    }

    /// Run one pending finally copy at a time. Its own try's frame and handlers
    /// are hidden while the copy runs. A new abrupt exit from the copy can
    /// still see the outer frames and route through them (JLS 14.20.2).
    pub(super) fn route_through_finally(&mut self, mut route: FinallyRoute<'db>) {
        if let Some(from) = self.current
            && self.finally_stack.len() > route.target_depth
            && let Some(frame) = self.finally_stack.pop()
        {
            route
                .handlers
                .extend(self.handler_stack.drain(frame.handler_depth..).rev());
            let entry = self.new_block();
            self.set_goto(from, entry);
            let finally = frame.finally_expr;
            route.frames.push(frame);
            self.tasks.push(Task::RouteFinally(route));
            self.tasks.push(Task::ExprAt(Some(finally), entry));
        } else {
            self.finally_stack.extend(route.frames.into_iter().rev());
            self.handler_stack.extend(route.handlers.into_iter().rev());
            if let Some(end) = self.current {
                self.set_terminator(end, route.target);
            }
            self.current = self.after_jump(route.jump);
        }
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
            });
        }

        // The empty entry block's exception edge carries the state before
        // the try, even when the body has no operations (JLS 16.2.15).
        self.handler_stack.push(handler);
        let try_entry = self.new_block();
        let body_start = self.new_block();
        self.set_goto(current, try_entry);
        self.set_goto(try_entry, body_start);
        self.tasks.push(Task::TryBodyDone(TryState {
            catches,
            catch_blocks,
            next_catch: 0,
            finally,
            try_entry,
            outer_handler,
            closes_resource,
            conts: Vec::new(),
        }));
        self.tasks.push(Task::ExprAt(Some(body), body_start));
    }

    pub(super) fn finish_try_body(&mut self, mut state: TryState<'a, 'db>) {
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

    fn lower_next_catch(&mut self, mut state: TryState<'a, 'db>) {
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

    pub(super) fn finish_catch(&mut self, mut state: TryState<'a, 'db>) {
        self.connect_protected_end(&mut state);
        self.lower_next_catch(state);
    }

    pub(super) fn finish_normal_finally(&mut self, mut state: TryState<'a, 'db>) {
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
