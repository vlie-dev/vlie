// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Facts on the normal exits and back edges of Kotlin loops, and on the jumps
//! out of Java's labeled blocks and switches.

use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use vlie_hir_queries::{ExprId, HirNode, LoopJump, NonLocalLoopJump, SparseMap, flow::FlowControl};

use super::{FlowNodeId, InferenceFlow, NarrowTarget};

struct LoopExit<'db> {
    source: ExprId<'db>,
    layer: FlowNodeId,
    /// A jump out of a try body or catch must pass through its finally.
    try_depth: usize,
    through_finally: bool,
    /// A jump crossing lambda bodies is valid only when their calls resolve
    /// to inline-transparent parameters.
    crossed: SmallVec<[ExprId<'db>; 2]>,
}

impl<'db> LoopExit<'db> {
    /// Whether the jump leaves only inline lambdas on its way.
    fn takes_place(&self, transparent: &FxHashSet<ExprId<'db>>) -> bool {
        self.crossed
            .iter()
            .all(|lambda| transparent.contains(lambda))
    }
}

/// Active jump target and its pending exits, including jumps from inline
/// arguments.
pub(crate) struct PendingLoopEdges<'db> {
    id: ExprId<'db>,
    lambda_depth: usize,
    entry: FlowNodeId,
    breaks: Vec<LoopExit<'db>>,
    continues: Vec<LoopExit<'db>>,
}

impl<'db> InferenceFlow<'db> {
    /// Collect the jumps to `id`: a Kotlin loop, whose cleared entry is saved
    /// for recovery, or a Java labeled block or `switch`.
    pub fn begin_loop(&mut self, id: ExprId<'db>, lambda_depth: usize) {
        let entry = self.freeze_point();
        self.graph.loop_regions.push(PendingLoopEdges {
            id,
            lambda_depth,
            entry,
            breaks: Vec::new(),
            continues: Vec::new(),
        });
    }

    /// Begin a Java switch's dispatch. Only a switch that can miss every arm
    /// has a normal exit before its arms are attributed. A structural
    /// default covers the dispatch without a type-dependent decision.
    pub fn begin_switch(
        &mut self,
        id: ExprId<'db>,
        lambda_depth: usize,
        requires_exhaustiveness: bool,
    ) {
        self.begin_loop(id, lambda_depth);
        let has_default = matches!(
            self.graph.skeleton.control(HirNode::Expr(id)),
            Some(FlowControl::Match { default: true, .. })
        );
        if has_default || requires_exhaustiveness {
            self.hold_unreached_join();
        } else {
            self.defer_continuation();
        }
    }

    /// Finish a Java switch after its last arm is folded into the saved
    /// common exit. The current point is the dispatch of the preceding
    /// arm, not an additional exit. Join the breaks and yields separately.
    pub fn finish_switch(&mut self, id: ExprId<'db>) {
        self.follow_continuation();
        self.finish_block(id);
    }

    /// Whether the walk collects the jumps to an enclosing statement, possibly
    /// outside a lambda.
    pub fn has_active_loop(&self) -> bool {
        !self.graph.loop_regions.is_empty()
    }

    /// The target of a jump and the number of enclosing callable frames it
    /// shares with the jump. A labeled jump selects the matching HIR label.
    pub fn loop_target(&self, jump: ExprId<'db>) -> Option<(usize, usize)> {
        let owner = self.jump_owner(jump)?;
        self.graph
            .loop_regions
            .iter()
            .enumerate()
            .rev()
            .find(|(_, frame)| frame.id == owner)
            .map(|(index, frame)| (index, frame.lambda_depth))
    }

    /// Capture a reachable jump. Non-local jumps are checked against the
    /// resolved calls when their target's paths are joined.
    pub fn record_loop_jump(
        &mut self,
        target: usize,
        source: ExprId<'db>,
        crossed: SmallVec<[ExprId<'db>; 2]>,
        jump: LoopJump,
    ) {
        let layer = self.freeze_point();
        if !self.graph.reaches(layer) {
            return;
        }
        let try_depth = self.try_depth();
        let Some(frame) = self.graph.loop_regions.get_mut(target) else {
            return;
        };
        let exit = LoopExit {
            source,
            layer,
            try_depth,
            through_finally: false,
            crossed,
        };
        match jump {
            LoopJump::Break => frame.breaks.push(exit),
            LoopJump::Continue => frame.continues.push(exit),
        }
    }

    /// The condition of a do-while is reached both by completing its body
    /// and by continuing to this loop. Join those paths before typing it.
    pub fn finish_loop_body(&mut self, id: ExprId<'db>, transparent: &FxHashSet<ExprId<'db>>) {
        let mut joined = self.freeze_point();
        if let Some(frame) = self.graph.loop_regions.last_mut() {
            debug_assert_eq!(frame.id, id, "an inner loop ends first");
            for exit in std::mem::take(&mut frame.continues) {
                if exit.takes_place(transparent) {
                    remember_jump(
                        &mut self.graph.nonlocal_loop_jumps,
                        &exit,
                        id,
                        LoopJump::Continue,
                    );
                    joined = self.join_nodes(joined, exit.layer);
                }
            }
        }
        self.follow_point(joined);
    }

    /// Kotlin's smart-cast data-flow loop rule joins all reachable exits.
    /// The lowered conditional break supplies the zero-iteration path for
    /// while/for, whereas a do-while tests only after its body or a continue.
    pub fn finish_loop(&mut self, id: ExprId<'db>, transparent: &FxHashSet<ExprId<'db>>) {
        let Some(frame) = self.graph.loop_regions.pop() else {
            return;
        };
        debug_assert_eq!(frame.id, id, "an inner loop ends first");
        let mut joined = self.graph.dead_from(frame.entry);
        for exit in frame.breaks {
            if exit.takes_place(transparent) {
                remember_jump(
                    &mut self.graph.nonlocal_loop_jumps,
                    &exit,
                    id,
                    LoopJump::Break,
                );
                joined = self.join_nodes(joined, exit.layer);
            }
        }
        for exit in frame.continues {
            if exit.takes_place(transparent) {
                remember_jump(
                    &mut self.graph.nonlocal_loop_jumps,
                    &exit,
                    id,
                    LoopJump::Continue,
                );
            }
        }
        self.follow_point(joined);
    }

    /// Join the normal end of a Java labeled block or `switch` with the jumps
    /// that leave it. No Java jump crosses a lambda.
    pub fn finish_block(&mut self, id: ExprId<'db>) {
        let Some(frame) = self.graph.loop_regions.pop() else {
            return;
        };
        debug_assert_eq!(frame.id, id, "an inner loop ends first");
        for exit in frame.breaks {
            self.graph.current = self.join_nodes(self.graph.current, exit.layer);
        }
    }

    /// Produce the resolved non-local exit facts for CFG construction.
    pub fn into_nonlocal_loop_jumps(self) -> SparseMap<ExprId<'db>, Box<[NonLocalLoopJump<'db>]>> {
        SparseMap::from_entries(
            self.graph
                .nonlocal_loop_jumps
                .into_iter()
                .map(|(lambda, jumps)| (lambda, jumps.into_boxed_slice()))
                .collect(),
        )
    }

    /// Mark pending jumps that must execute this finally. Jumps originating
    /// inside the finally itself do not run it again.
    pub(crate) fn begin_loop_finally(&mut self) {
        let depth = self.try_depth();
        for frame in &mut self.graph.loop_regions {
            for exit in frame.breaks.iter_mut().chain(&mut frame.continues) {
                if exit.try_depth == depth {
                    exit.through_finally = true;
                }
            }
        }
    }

    /// Move pending jumps past a completed try. Its finally may override a
    /// jump, change its stored facts, or establish new facts on normal exit.
    pub(crate) fn finish_loop_try(
        &mut self,
        depth: usize,
        finally: Option<(FlowNodeId, &FxHashSet<NarrowTarget<'db>>)>,
    ) {
        let mut regions = std::mem::take(&mut self.graph.loop_regions);
        for frame in &mut regions {
            for exits in [&mut frame.breaks, &mut frame.continues] {
                exits.retain_mut(|exit| {
                    if exit.try_depth != depth {
                        return true;
                    }
                    exit.try_depth -= 1;
                    if !exit.through_finally {
                        return true;
                    }
                    exit.through_finally = false;
                    if let Some((layer, writes)) = finally {
                        if !self.graph.reaches(layer) {
                            return false;
                        }
                        exit.layer = self.graph.finally_exit(self.db, exit.layer, layer, writes);
                    }
                    true
                });
            }
        }
        self.graph.loop_regions = regions;
    }
}

fn remember_jump<'db>(
    jumps: &mut rustc_hash::FxHashMap<ExprId<'db>, Vec<NonLocalLoopJump<'db>>>,
    exit: &LoopExit<'db>,
    target: ExprId<'db>,
    kind: LoopJump,
) {
    for &lambda in &exit.crossed {
        let jump = NonLocalLoopJump {
            source: exit.source,
            target,
            kind,
        };
        let targets = jumps.entry(lambda).or_default();
        if !targets.contains(&jump) {
            targets.push(jump);
        }
    }
}
