// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Smart-cast facts on the normal exits and back edges of Kotlin loops.

use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use vlie_hir::{ExprId, LoopJump, NonLocalLoopJump, SparseMap};

use super::{FlowNodeId, NarrowTarget, TypeRefinementMap};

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

/// Active loop and its pending exits, including jumps from inline arguments.
pub(super) struct LoopState<'db> {
    id: ExprId<'db>,
    lambda_depth: usize,
    entry: FlowNodeId,
    breaks: Vec<LoopExit<'db>>,
    continues: Vec<LoopExit<'db>>,
}

impl<'db> TypeRefinementMap<'db> {
    /// Save a Kotlin loop's cleared entry for recovery and collect its exits.
    pub(crate) fn begin_loop(&mut self, id: ExprId<'db>, lambda_depth: usize) {
        let entry = self.snapshot_top();
        self.loop_frames.push(LoopState {
            id,
            lambda_depth,
            entry,
            breaks: Vec::new(),
            continues: Vec::new(),
        });
    }

    /// Whether the walk has an active Kotlin loop, possibly outside a lambda.
    pub(crate) fn has_active_loop(&self) -> bool {
        !self.loop_frames.is_empty()
    }

    /// The target of a jump and the number of enclosing callable frames it
    /// shares with the jump. A labeled jump selects the matching HIR label.
    pub(crate) fn loop_target(&self, jump: ExprId<'db>) -> Option<(usize, usize)> {
        let owner = self.jump_owner(jump)?;
        self.loop_frames
            .iter()
            .enumerate()
            .rev()
            .find(|(_, frame)| frame.id == owner)
            .map(|(index, frame)| (index, frame.lambda_depth))
    }

    /// Capture a reachable jump. Non-local jumps are checked against the
    /// resolved calls when their target's paths are joined.
    pub(crate) fn record_loop_jump(
        &mut self,
        target: usize,
        source: ExprId<'db>,
        crossed: SmallVec<[ExprId<'db>; 2]>,
        jump: LoopJump,
    ) {
        let layer = self.snapshot_top();
        if self.graph.facts(layer).unreachable {
            return;
        }
        let try_depth = self.try_depth();
        let Some(frame) = self.loop_frames.get_mut(target) else {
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
    pub(crate) fn finish_loop_body(
        &mut self,
        id: ExprId<'db>,
        transparent: &FxHashSet<ExprId<'db>>,
    ) {
        let mut joined = self.snapshot_top();
        if let Some(frame) = self.loop_frames.last_mut() {
            debug_assert_eq!(frame.id, id);
            for exit in std::mem::take(&mut frame.continues) {
                if exit
                    .crossed
                    .iter()
                    .all(|lambda| transparent.contains(lambda))
                {
                    remember_jump(&mut self.nonlocal_loop_jumps, &exit, id, LoopJump::Continue);
                    joined = self.join_nodes(joined, exit.layer);
                }
            }
        }
        self.replace_top(joined);
    }

    /// Kotlin's smart-cast data-flow loop rule joins all reachable exits.
    /// The lowered conditional break supplies the zero-iteration path for
    /// while/for, whereas a do-while tests only after its body or a continue.
    pub(crate) fn finish_loop(&mut self, id: ExprId<'db>, transparent: &FxHashSet<ExprId<'db>>) {
        let Some(frame) = self.loop_frames.pop() else {
            return;
        };
        debug_assert_eq!(frame.id, id);
        let mut joined = self
            .graph
            .derive(frame.entry, |facts| facts.unreachable = true);
        for exit in frame.breaks {
            if exit
                .crossed
                .iter()
                .all(|lambda| transparent.contains(lambda))
            {
                remember_jump(&mut self.nonlocal_loop_jumps, &exit, id, LoopJump::Break);
                joined = self.join_nodes(joined, exit.layer);
            }
        }
        for exit in frame.continues {
            if exit
                .crossed
                .iter()
                .all(|lambda| transparent.contains(lambda))
            {
                remember_jump(&mut self.nonlocal_loop_jumps, &exit, id, LoopJump::Continue);
            }
        }
        self.replace_top(joined);
    }

    /// Produce the resolved non-local exit facts for CFG construction.
    pub(crate) fn into_nonlocal_loop_jumps(
        self,
    ) -> SparseMap<ExprId<'db>, Box<[NonLocalLoopJump<'db>]>> {
        SparseMap::from_entries(
            self.nonlocal_loop_jumps
                .into_iter()
                .map(|(lambda, jumps)| (lambda, jumps.into_boxed_slice()))
                .collect(),
        )
    }

    /// Mark pending jumps that must execute this finally. Jumps originating
    /// inside the finally itself do not run it again.
    pub(super) fn begin_loop_finally(&mut self) {
        let depth = self.try_depth();
        for frame in &mut self.loop_frames {
            for exit in frame.breaks.iter_mut().chain(&mut frame.continues) {
                if exit.try_depth == depth {
                    exit.through_finally = true;
                }
            }
        }
    }

    /// Move pending jumps past a completed try. Its finally may override a
    /// jump, change its stored facts, or establish new facts on normal exit.
    pub(super) fn finish_loop_try(
        &mut self,
        depth: usize,
        finally: Option<(FlowNodeId, &FxHashSet<NarrowTarget<'db>>)>,
    ) {
        for frame in &mut self.loop_frames {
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
                        if self.graph.facts(layer).unreachable {
                            return false;
                        }
                        exit.layer = self.graph.finally_exit(exit.layer, layer, writes);
                    }
                    true
                });
            }
        }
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
