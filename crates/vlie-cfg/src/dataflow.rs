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
//! diverging statement still surfaces. Java dead regions start from the
//! lattice's [`Analysis::bottom`], the vacuous state of JLS 16. Kotlin carries
//! assignment facts from a preceding jump into the dead region. A live block
//! meets only its live predecessors, so dead code never changes a live join.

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

    /// Combine two incoming states.
    fn merge(&self, a: &Self::State, b: &Self::State) -> Self::State;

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
const MAX_ITERATIONS: usize = 10_000;

/// Run `analysis` over every block of `cfg` to a fixed point.
///
/// For a lattice of height `h` and `b` blocks the worklist performs at most
/// `O(h · b)` block visits.
pub fn solve<'db, A: Analysis<'db>>(
    analysis: &A,
    cfg: &Cfg<'db>,
) -> AnalysisResults<'db, A::State> {
    let bottom = analysis.bottom(cfg);
    let boundary = analysis.initial_state(cfg);
    let traversal = cfg.traversal();

    let mut entry: ArenaMap<BasicBlockId<'db>, A::State> = ArenaMap::default();
    let mut exit: ArenaMap<BasicBlockId<'db>, A::State> = ArenaMap::default();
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

    let mut changed = true;
    let mut round = 0;
    while changed && round < MAX_ITERATIONS {
        round += 1;
        changed = false;
        for &block in &order {
            match A::DIRECTION {
                Direction::Forward => {
                    let live = traversal.is_reachable(block);
                    // in = merge of the predecessors' out, or the boundary at
                    // entry. A live block meets its live predecessors alone,
                    // and a dead one its predecessors, all dead, or the
                    // vacuous bottom where a dead region starts.
                    let mut in_state = if block == cfg.entry {
                        boundary.clone()
                    } else {
                        let mut acc: Option<A::State> = None;
                        // Kotlin checks the statements after a jump with
                        // the facts at that jump (AssignmentAcrossReturn.kt).
                        // These inputs never contribute to a reachable join.
                        let sources = if live {
                            cfg.predecessors(block)
                        } else {
                            cfg.recovery_sources
                                .get(&block)
                                .map_or_else(|| cfg.predecessors(block), Box::as_ref)
                        };
                        for &p in sources {
                            if live && !traversal.is_reachable(p) {
                                continue;
                            }
                            acc = Some(match acc {
                                None => exit[p].clone(),
                                Some(a) => analysis.merge(&a, &exit[p]),
                            });
                        }
                        acc.unwrap_or_else(|| bottom.clone())
                    };
                    entry.insert(block, in_state.clone());
                    analysis.transfer(&cfg.blocks[block], &mut in_state, None, cfg);
                    if exit[block] != in_state {
                        exit.insert(block, in_state);
                        changed = true;
                    }
                }
                Direction::Backward => {
                    // out = merge of successors' in, or the boundary at exit.
                    // Every successor of a live block is live, so dead code
                    // never reaches a live block's state this way either.
                    let succs = cfg.successors(block);
                    let mut out_state = if block == cfg.exit || succs.is_empty() {
                        boundary.clone()
                    } else {
                        let mut acc: Option<A::State> = None;
                        for s in succs.iter() {
                            acc = Some(match acc {
                                None => entry[*s].clone(),
                                Some(a) => analysis.merge(&a, &entry[*s]),
                            });
                        }
                        acc.unwrap_or_else(|| bottom.clone())
                    };
                    exit.insert(block, out_state.clone());
                    let handler = cfg.blocks[block].exception.map(|h| &entry[h]);
                    analysis.transfer(&cfg.blocks[block], &mut out_state, handler, cfg);
                    if entry[block] != out_state {
                        entry.insert(block, out_state);
                        changed = true;
                    }
                }
            }
        }
    }

    AnalysisResults {
        block_entry: entry,
        block_exit: exit,
        traversal,
    }
}
