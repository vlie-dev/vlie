// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The exits of a `try`, its catches, and its `finally`.

use rustc_hash::FxHashSet;

use super::{FlowNodeId, InferenceFlow, NarrowTarget};

/// Per-`try` refinement state tracked across the non-recursive walk.
///
/// Separates normal completion (body joined with non-diverging catches) from
/// exceptional entry into catches (`entry \ writes(body)`) and into `finally`
/// (`entry \ writes(body) \ union(writes(catches))`).
#[derive(Clone, Copy)]
pub(crate) struct PendingTryEdges {
    normal_exit: Option<FlowNodeId>,
    catch_entry: FlowNodeId,
    finally_exceptional: FlowNodeId,
}

impl<'db> InferenceFlow<'db> {
    /// Current nesting depth of active `try` expressions.
    pub fn try_depth(&self) -> usize {
        self.graph.try_regions.len()
    }

    /// Start tracking a `try` expression from the current top layer.
    pub fn begin_try(&mut self) {
        let entry = self.freeze_point();
        self.graph.try_regions.push(PendingTryEdges {
            normal_exit: None,
            catch_entry: entry,
            finally_exceptional: entry,
        });
    }

    /// Record the `try` body's completion and switch to the exceptional entry
    /// (`entry \ body_writes`) for any `catch` handlers.
    pub fn finish_try_body(&mut self, body_writes: &FxHashSet<NarrowTarget<'db>>) {
        let body_exit = self.freeze_point();
        debug_assert!(
            !self.graph.try_regions.is_empty(),
            "finish_try_body pairs with begin_try"
        );
        let Some(mut state) = self.graph.try_regions.pop() else {
            return;
        };
        if self.graph.reaches(body_exit) {
            state.normal_exit = Some(body_exit);
        }
        state.catch_entry = self.graph.clear(state.catch_entry, body_writes);
        state.finally_exceptional = self.graph.clear(state.finally_exceptional, body_writes);
        self.follow_point(state.catch_entry);
        self.graph.try_regions.push(state);
    }

    /// Fold one `catch` handler's completion into the normal exit when it does
    /// not diverge, remove its writes from `finally`'s exceptional entry, and
    /// restore the handler entry for any remaining sibling catches.
    pub fn finish_try_catch(&mut self, catch_writes: &FxHashSet<NarrowTarget<'db>>) {
        let catch_exit = self.freeze_point();
        debug_assert!(
            !self.graph.try_regions.is_empty(),
            "finish_try_catch pairs with begin_try"
        );
        let Some(mut state) = self.graph.try_regions.pop() else {
            return;
        };
        if self.graph.reaches(catch_exit) {
            state.normal_exit = Some(match state.normal_exit {
                None => catch_exit,
                Some(previous) => self.join_nodes(previous, catch_exit),
            });
        }
        state.finally_exceptional = self.graph.clear(state.finally_exceptional, catch_writes);
        self.follow_point(state.catch_entry);
        self.graph.try_regions.push(state);
    }

    /// Enter `finally` with only the facts that hold across both normal
    /// completion and exceptional / early exits from the body and catches.
    pub fn begin_try_finally(&mut self) {
        self.begin_loop_finally();
        debug_assert!(
            !self.graph.try_regions.is_empty(),
            "begin_try_finally pairs with begin_try"
        );
        let Some(state) = self.graph.try_regions.last().copied() else {
            return;
        };
        let entry = match state.normal_exit {
            Some(normal) => self.join_nodes(normal, state.finally_exceptional),
            None => state.finally_exceptional,
        };
        self.follow_point(entry);
    }

    /// Finish `try` after `finally`: normal continuation keeps normal-exit
    /// facts not overwritten in `finally`, overlaid with facts proven in
    /// `finally`.
    pub fn finish_try_finally(&mut self, finally_writes: &FxHashSet<NarrowTarget<'db>>) {
        let finally_exit = self.freeze_point();
        let depth = self.try_depth();
        debug_assert!(
            !self.graph.try_regions.is_empty(),
            "finish_try_finally pairs with begin_try"
        );
        let Some(state) = self.graph.try_regions.pop() else {
            return;
        };
        self.finish_loop_try(depth, Some((finally_exit, finally_writes)));
        let exit = match state.normal_exit {
            Some(normal) => self
                .graph
                .finally_exit(self.db, normal, finally_exit, finally_writes),
            None => self.graph.dead_from(finally_exit),
        };
        self.follow_point(exit);
    }

    /// Carry a pending abrupt edge through a normally completing finally.
    pub fn through_finally(
        &mut self,
        entry: FlowNodeId,
        finally: FlowNodeId,
        writes: &FxHashSet<NarrowTarget<'db>>,
    ) -> FlowNodeId {
        self.graph.finally_exit(self.db, entry, finally, writes)
    }

    /// Finish `try` with no `finally` clause using the joined normal exits of
    /// the body and non-diverging catches.
    pub fn finish_try_without_finally(&mut self) {
        let depth = self.try_depth();
        debug_assert!(
            !self.graph.try_regions.is_empty(),
            "finish_try_without_finally pairs with begin_try"
        );
        let Some(state) = self.graph.try_regions.pop() else {
            return;
        };
        self.finish_loop_try(depth, None);
        let exit = state
            .normal_exit
            .unwrap_or_else(|| self.graph.dead_from(state.finally_exceptional));
        self.follow_point(exit);
    }
}
