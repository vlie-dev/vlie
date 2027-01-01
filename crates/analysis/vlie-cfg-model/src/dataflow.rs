// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generic forward/backward worklist dataflow framework.
//!
//! An [`Analysis`] supplies a lattice element ([`Analysis::State`]), a
//! `transfer` function per block, and a `merge` (meet/join) operator. [`solve`]
//! iterates to a fixed point and returns per-block entry/exit states. Definite
//! assignment ([`DefiniteAssignment`](crate::DefiniteAssignment)), possible
//! assignment and [liveness](crate::Liveness) are built on it; reachability is
//! a plain graph walk.
//!
//! Every block is analyzed, dead code included, so a finding after a
//! diverging statement still surfaces. A dead region starts from the
//! lattice's [`Analysis::bottom`], the vacuous state of JLS 16, unless the
//! analysis [follows dead edges](Analysis::follows_dead_edges): then the dead
//! code after a jump in a Kotlin graph starts from the state that jump
//! leaves. A live block meets only its live predecessors, so dead code never
//! changes a live join.

use la_arena::ArenaMap;

use crate::cfg::{BasicBlock, BasicBlockId, Cfg, Traversal};

/// Direction of propagation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Entry → exit; merge over predecessors.
    Forward,
    /// Exit → entry; merge over successors.
    Backward,
}

/// A monotone dataflow analysis over a [`Cfg`].
pub trait Analysis<'db> {
    /// The lattice element tracked at each program point.
    type State: Clone + PartialEq;

    /// Propagation direction.
    const DIRECTION: Direction;

    /// The boundary value: the entry state (forward) or exit state (backward).
    fn initial_state(&self, cfg: &Cfg<'db>) -> Self::State;

    /// The lattice identity for `merge` — the starting value of every interior
    /// program point (`⊤` for intersection analyses, `⊥`/`∅` for union), and
    /// the state a block the entry doesn't reach starts from.
    fn bottom(&self, cfg: &Cfg<'db>) -> Self::State;

    /// Combine two incoming states. Merging a state a second time changes
    /// nothing.
    fn merge(&self, a: &Self::State, b: &Self::State) -> Self::State;

    /// Whether two states are known to be equal without comparing them, so
    /// that [`solve`] merges a run of predecessors that leave one state
    /// once: every statement a handler or the exit covers reaches it.
    fn shares(&self, _a: &Self::State, _b: &Self::State) -> bool {
        false
    }

    /// Whether a forward analysis meets, at a block a
    /// [dead edge](crate::BasicBlock::dead_successor) ends at, the end
    /// states of its dead predecessors: the state each jump before the dead
    /// code leaves. Kotlin's assignment analyses do, as kotlinc does. Any
    /// other analysis starts dead code from [`Analysis::bottom`], and a
    /// backward analysis never reads a dead edge.
    fn follows_dead_edges(&self) -> bool {
        false
    }

    /// Whether a forward analysis refines states per outgoing edge via
    /// [`Analysis::edge_transfer`]. Default is `false` so analyses without
    /// edge-sensitive narrowing keep the fast shared-state merge path.
    fn has_edge_transfer(&self) -> bool {
        false
    }

    /// Refine `state` along the control-flow edge `from -> to` in a forward
    /// analysis, after `from`'s [`Analysis::transfer`] has run and before
    /// merging into `to`. Called only when [`Analysis::has_edge_transfer`]
    /// returns `true`.
    fn edge_transfer(
        &self,
        _from: BasicBlockId<'db>,
        _to: BasicBlockId<'db>,
        _state: &mut Self::State,
        _cfg: &Cfg<'db>,
    ) {
    }

    /// Apply `block`'s effect to `state` in place. For backward analyses the
    /// implementation should process the block's operations in reverse.
    ///
    /// `handler` is, in a backward analysis, the state on entry to the
    /// handler an exception raised in the block reaches, which holds at
    /// every point of the block an exception can leave from. It is `None`
    /// outside every `try`, and always in a forward analysis, where the
    /// exception edge carries the block's end state.
    fn transfer(
        &self,
        block: &BasicBlock<'db>,
        state: &mut Self::State,
        handler: Option<&Self::State>,
        cfg: &Cfg<'db>,
    );
}

/// Per-block entry/exit states produced by [`solve`].
#[derive(Debug, Clone)]
pub struct AnalysisResults<'db, S> {
    /// State on entry to each block (in program order).
    pub block_entry: ArenaMap<BasicBlockId<'db>, S>,
    /// State on exit from each block (in program order).
    pub block_exit: ArenaMap<BasicBlockId<'db>, S>,
    /// The order the blocks were visited in, with the blocks the entry
    /// reaches.
    pub traversal: Traversal<'db>,
}

/// Round backstop for the fixpoint loop — far beyond `O(h · b)` for any real
/// lattice height and block count. Guards against a non-monotone `merge`/
/// `transfer` implementation looping forever instead of the IDE hanging;
/// past the cap `solve` returns its best-effort (possibly not-yet-converged)
/// snapshot rather than continuing.
pub const MAX_ITERATIONS: usize = 10_000;

/// The merge of `states`, or `None` when there are none. A state that shares
/// the one before it is merged once.
fn merge_all<'a, 'db, A: Analysis<'db>>(
    analysis: &A,
    mut states: impl Iterator<Item = &'a A::State>,
) -> Option<A::State>
where
    A::State: 'a,
{
    let mut last = states.next()?;
    let mut merged = last.clone();
    for state in states {
        if !analysis.shares(last, state) && !analysis.shares(&merged, state) {
            merged = analysis.merge(&merged, state);
        }
        last = state;
    }
    Some(merged)
}

/// When [`solve`] last visited a block and when that last changed the state
/// it leaves, as counts of the visits made so far.
#[derive(Clone, Copy, Default)]
struct Stamps {
    visited: u64,
    changed: u64,
}

/// Run `analysis` over every block of `cfg` to a fixed point.
///
/// Each round goes through the blocks in order and visits those with an input
/// that changed since their last visit, so a graph without a loop is visited
/// once. For a lattice of height `h` and `b` blocks that is at most
/// `O(h · b)` block visits, counted as `flow_block_visits`. A visit costs what
/// its merge, transfer and comparison do to the states: over a
/// [`BitSet`](crate::BitSet), which shares what neighboring states hold
/// alike, that is the locals where they differ, never the width of the set.
pub fn solve<'db, A: Analysis<'db>>(
    analysis: &A,
    cfg: &Cfg<'db>,
) -> AnalysisResults<'db, A::State> {
    let bottom = analysis.bottom(cfg);
    let boundary = analysis.initial_state(cfg);
    let traversal = cfg.traversal();
    let follow_dead = A::DIRECTION == Direction::Forward && analysis.follows_dead_edges();
    let edge_sensitive = A::DIRECTION == Direction::Forward && analysis.has_edge_transfer();

    let block_count = cfg.blocks.len();
    let mut entry: ArenaMap<BasicBlockId<'db>, A::State> = ArenaMap::with_capacity(block_count);
    let mut exit: ArenaMap<BasicBlockId<'db>, A::State> = ArenaMap::with_capacity(block_count);
    for (id, _) in cfg.blocks.iter() {
        entry.insert(id, bottom.clone());
        exit.insert(id, bottom.clone());
    }

    // Iterate in the order natural for the direction; reverse postorder and
    // postorder keep the worklist short on reducible graphs.
    let order: Vec<BasicBlockId<'db>> = match A::DIRECTION {
        Direction::Forward => traversal.reverse_postorder().collect(),
        Direction::Backward => traversal.postorder.clone(),
    };

    // The visit that last computed each block's state, and the visit that
    // last changed it. No block has been visited at 0.
    let mut stamps: ArenaMap<BasicBlockId<'db>, Stamps> = ArenaMap::with_capacity(block_count);
    for (id, _) in cfg.blocks.iter() {
        stamps.insert(id, Stamps::default());
    }

    let mut changed = true;
    let mut round = 0;
    let mut visits = 0u64;
    while changed && round < MAX_ITERATIONS {
        round += 1;
        changed = false;
        for &block in &order {
            // A block's own state is an input of it in a loop of one block,
            // so a change made by its last visit counts.
            let visited = stamps[block].visited;
            let is_stale = |input: BasicBlockId<'db>| stamps[input].changed >= visited;
            match A::DIRECTION {
                Direction::Forward => {
                    let live = traversal.is_reachable(block);
                    // in = merge of the predecessors' out, or the boundary at
                    // entry. A live block meets its live predecessors alone.
                    // A dead one meets its predecessors, all dead, and, when
                    // the analysis follows them, its dead predecessors, the
                    // blocks whose jump it follows; with neither, it starts
                    // a dead region from the vacuous bottom.
                    let preds = cfg
                        .predecessors(block)
                        .iter()
                        .filter(|&&p| !live || traversal.is_reachable(p));
                    let dead_preds = if follow_dead && !live {
                        cfg.dead_predecessors(block)
                    } else {
                        &[]
                    };
                    let inputs = preds.chain(dead_preds).copied();
                    if visited > 0 && !inputs.clone().any(is_stale) {
                        continue;
                    }
                    visits += 1;
                    stamps[block].visited = visits;
                    let mut in_state = if block == cfg.entry {
                        boundary.clone()
                    } else if edge_sensitive {
                        let mut merged: Option<A::State> = None;
                        for pred in inputs {
                            let mut edge_state = exit[pred].clone();
                            analysis.edge_transfer(pred, block, &mut edge_state, cfg);
                            merged = Some(match merged {
                                Some(acc) => analysis.merge(&acc, &edge_state),
                                None => edge_state,
                            });
                        }
                        merged.unwrap_or_else(|| bottom.clone())
                    } else {
                        merge_all(analysis, inputs.map(|p| &exit[p]))
                            .unwrap_or_else(|| bottom.clone())
                    };
                    entry.insert(block, in_state.clone());
                    analysis.transfer(&cfg.blocks[block], &mut in_state, None, cfg);
                    if exit[block] != in_state {
                        exit.insert(block, in_state);
                        stamps[block].changed = visits;
                        changed = true;
                    }
                }
                Direction::Backward => {
                    // out = merge of successors' in, or the boundary at exit.
                    // Every successor of a live block is live, so dead code
                    // never reaches a live block's state this way either.
                    let bb = &cfg.blocks[block];
                    let handler = bb.exception;
                    if visited > 0 && !block_has_stale_successor(bb, is_stale) {
                        continue;
                    }
                    let succs = bb.successors();
                    visits += 1;
                    stamps[block].visited = visits;
                    let mut out_state = if block == cfg.exit || succs.is_empty() {
                        boundary.clone()
                    } else {
                        merge_all(analysis, succs.iter().map(|&s| &entry[s]))
                            .unwrap_or_else(|| bottom.clone())
                    };
                    exit.insert(block, out_state.clone());
                    let handler = handler.map(|h| &entry[h]);
                    analysis.transfer(bb, &mut out_state, handler, cfg);
                    if entry[block] != out_state {
                        entry.insert(block, out_state);
                        stamps[block].changed = visits;
                        changed = true;
                    }
                }
            }
        }
    }

    crate::counters::FLOW_BLOCK_VISITS.add(visits);
    crate::counters::flush_state_work();
    AnalysisResults {
        block_entry: entry,
        block_exit: exit,
        traversal,
    }
}

/// Check whether any terminator successor or exception handler of `block` is
/// stale without allocating a successor `SmallVec`.
fn block_has_stale_successor<'db>(
    block: &BasicBlock<'db>,
    is_stale: impl Fn(BasicBlockId<'db>) -> bool,
) -> bool {
    if block.exception.is_some_and(&is_stale) {
        return true;
    }
    match &block.terminator {
        crate::cfg::Terminator::Goto(b)
        | crate::cfg::Terminator::Return { exit: b }
        | crate::cfg::Terminator::Throw { target: b } => is_stale(*b),
        crate::cfg::Terminator::Branch {
            then_block,
            else_block,
            ..
        } => is_stale(*then_block) || is_stale(*else_block),
        crate::cfg::Terminator::Switch { arms, default, .. } => {
            arms.iter().any(|&(_, b)| is_stale(b)) || default.is_some_and(is_stale)
        }
        crate::cfg::Terminator::Unreachable => false,
    }
}
