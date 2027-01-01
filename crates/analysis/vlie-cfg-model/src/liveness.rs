// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Liveness — a backward, union dataflow analysis, and the unused-local and
//! dead-store findings it drives.
//!
//! A local is *live* at a point if its current value may be read before the
//! next write. The lattice is the set of live locals; `merge` is union (live on
//! any successor path) and `bottom` is the empty set.
//!
//! [`liveness`] runs it over a body's graph and every lambda body's graph in
//! it, which share one set of locals, and reports two things about the locals
//! a caller names as candidates: a local no operation of any graph reads, and
//! a write whose value no read can observe. It errs toward reporting nothing:
//!
//! - A read anywhere counts, a dead block's and a lambda's included, so a local
//!   read only there is used.
//! - A local a lambda reads or writes may be read whenever the lambda runs, so
//!   none of its writes is dead; nor is a write of a local a dead block reads.
//!   A local nothing reads at all is unread with every reachable assignment
//!   to it, a lambda's included.
//! - Inside a `try` an exception can leave between any two operations,
//!   carrying the values its handler reads, so a write there kills a value
//!   only when the handler can't read it. A declaration always starts a
//!   fresh live range.
//! - A write is dead only when no reachable copy of it, a `finally` body being
//!   lowered once per way control leaves its `try`, is followed by a read.
//! - A local or write that only dead code declares or makes isn't reported.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_hir_queries::{BindingId, ExprId};

use crate::bitset::BitSet;
use crate::cfg::{BasicBlock, BasicBlockId, Cfg, CfgOp};
use crate::dataflow::{Analysis, Direction, solve};
use crate::definite_assignment::graphs_with_lambdas;
use crate::reachability::reachable_blocks;

/// Backward union analysis tracking live locals.
pub struct Liveness {
    num_locals: usize,
    /// For each lambda in the graph, by its index in [`Cfg::nested`], the
    /// locals declared outside it that it reads, its own lambdas' reads
    /// included: a lambda may run whenever it's called, so where it appears
    /// they are live.
    captured_reads: Box<[BitSet]>,
}

impl Liveness {
    /// The analysis over `cfg`, with each of its lambdas' reads of the
    /// locals declared outside them.
    pub fn new(cfg: &Cfg<'_>) -> Self {
        Self::analyses(cfg)
            .pop()
            .expect("invariant: the root graph is always last")
            .1
    }

    /// Build each summary once, from the innermost lambdas out. In breadth-first
    /// order, the last parent's children form the last group of graphs. Taking
    /// that group from the end preserves the indices used by `Nested`.
    fn analyses<'a, 'db>(cfg: &'a Cfg<'db>) -> Vec<(&'a Cfg<'db>, Self)> {
        let graphs = graphs_with_lambdas(cfg);
        let mut summaries = vec![BitSet::new_empty(0); graphs.len()];
        let mut analyses = Vec::with_capacity(graphs.len());
        for (index, graph) in graphs.into_iter().enumerate().rev() {
            let children = summaries.split_off(summaries.len() - graph.nested.len());
            let analysis = Self {
                num_locals: graph.num_locals(),
                captured_reads: children.into_boxed_slice(),
            };
            if index != 0 {
                summaries[index] = analysis.captures(graph);
            }
            analyses.push((graph, analysis));
        }
        analyses
    }

    /// Only reachable reads propagate to the enclosing graph. Dead reads
    /// still count separately when deciding whether to issue a warning.
    fn captures(&self, graph: &Cfg<'_>) -> BitSet {
        let mut reads = BitSet::new_empty(self.num_locals);
        let mut local = graph.params.to_vec();
        for id in graph.po() {
            for op in &graph.blocks[id].ops {
                match *op {
                    CfgOp::Declare(b) => local.extend(graph.local_idx(b)),
                    CfgOp::Read(..) | CfgOp::Nested(_) | CfgOp::NestedExit(..) => {
                        self.step(op, None, &mut reads, graph);
                    }
                    _ => {}
                }
            }
        }
        for i in local {
            reads.remove(i);
        }
        reads
    }

    /// One op's backward effect on the live set. A read gens (becomes live
    /// above); a write kills (the prior value is dead above), unless the
    /// block's exception `handler`, live on entry, can read the prior value
    /// an exception carries out of the block first.
    fn step<'db>(
        &self,
        op: &CfgOp<'db>,
        handler: Option<&BitSet>,
        state: &mut BitSet,
        cfg: &Cfg<'db>,
    ) {
        match op {
            CfgOp::Read(b, _) => {
                if let Some(i) = cfg.local_idx(*b) {
                    state.insert(i);
                }
            }
            CfgOp::Write(b, _) => {
                if let Some(i) = cfg.local_idx(*b)
                    && !handler.is_some_and(|live| live.contains(i))
                {
                    state.remove(i);
                }
            }
            CfgOp::Declare(b) | CfgOp::Unassign(b) => {
                if let Some(i) = cfg.local_idx(*b) {
                    state.remove(i);
                }
            }
            CfgOp::Nested(index) | CfgOp::NestedExit(index, _) => {
                if let Some(reads) = self.captured_reads.get(*index as usize) {
                    state.union_with(reads);
                }
            }
            _ => {}
        }
    }
}

impl<'db> Analysis<'db> for Liveness {
    type State = BitSet;
    const DIRECTION: Direction = Direction::Backward;

    fn initial_state(&self, _cfg: &Cfg<'db>) -> BitSet {
        // Nothing is live on exit.
        BitSet::new_empty(self.num_locals)
    }

    fn bottom(&self, _cfg: &Cfg<'db>) -> BitSet {
        // Union identity.
        BitSet::new_empty(self.num_locals)
    }

    fn merge(&self, a: &BitSet, b: &BitSet) -> BitSet {
        let mut out = a.clone();
        out.union_with(b);
        out
    }

    fn shares(&self, a: &BitSet, b: &BitSet) -> bool {
        a.shares(b)
    }

    fn transfer(
        &self,
        block: &BasicBlock<'db>,
        state: &mut BitSet,
        handler: Option<&BitSet>,
        cfg: &Cfg<'db>,
    ) {
        for op in block.ops.iter().rev() {
            self.step(op, handler, state, cfg);
        }
    }
}

/// A write whose value no read can observe: it is overwritten, or its local
/// goes out of scope, first.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DeadStore<'db> {
    /// The local written.
    pub binding: BindingId<'db>,
    /// The expression that assigns: a declaration's initializer, an
    /// assignment, or an increment or compound assignment.
    pub write_expr: ExprId<'db>,
    /// Whether the write is the local's declaration's own assignment.
    pub initializer: bool,
}

/// A local no operation reads, with the assignments made to it after its
/// declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadLocal<'db> {
    /// The local nothing reads.
    pub binding: BindingId<'db>,
    /// The expressions of the reachable assignments to the local besides its
    /// declaration's own, in arena order.
    pub assignments: Vec<ExprId<'db>>,
}

/// Result of the liveness lints, each list in arena order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LivenessResult<'db> {
    /// Candidate locals that a reachable declaration declares and nothing
    /// reads.
    pub unread_locals: Vec<UnreadLocal<'db>>,
    /// Reachable writes of read candidate locals whose value is never read.
    pub dead_stores: Vec<DeadStore<'db>>,
}

/// What one walk over every graph records about each local.
#[derive(Default)]
struct Uses<'db> {
    /// The graph, by its index in [`reach_graphs`]' order, that declares
    /// each local in reachable code.
    declared: FxHashMap<BindingId<'db>, usize>,
    /// Every local some operation reads.
    read: FxHashSet<BindingId<'db>>,
    /// The locals whose writes may be observed where liveness can't see it:
    /// read in a dead block, or read or written in a graph that doesn't
    /// declare them.
    escaping: FxHashSet<BindingId<'db>>,
    /// The writes that are a declaration's own assignment.
    initializers: FxHashSet<(BindingId<'db>, ExprId<'db>)>,
    /// Every reachable write, by local, deduplicated.
    writes: FxHashMap<BindingId<'db>, FxHashSet<ExprId<'db>>>,
}

/// Run liveness over `cfg` and its lambda bodies and collect the unread locals
/// and dead stores among the locals `candidate` accepts.
pub fn liveness<'db>(
    cfg: &Cfg<'db>,
    candidate: impl Fn(BindingId<'db>) -> bool,
) -> LivenessResult<'db> {
    let graphs = reach_graphs(cfg);

    let mut uses = Uses::default();
    let mut declaring: FxHashSet<BindingId<'db>> = FxHashSet::default();
    for (index, item) in graphs.iter().enumerate() {
        let graph = item.graph;
        let declares_here: FxHashSet<BindingId<'db>> = graph
            .blocks
            .iter()
            .flat_map(|(_, block)| block.ops.iter())
            .filter_map(|op| match op {
                CfgOp::Declare(b) => Some(*b),
                _ => None,
            })
            .collect();
        for (id, block) in graph.blocks.iter() {
            let live = item
                .reachable
                .as_ref()
                .is_some_and(|blocks| blocks.contains(&id));
            declaring.clear();
            for op in &block.ops {
                match op {
                    CfgOp::Declare(b) => {
                        if live {
                            uses.declared.entry(*b).or_insert(index);
                        }
                        if graph.declared_with_value.contains(b) {
                            declaring.insert(*b);
                        }
                    }
                    CfgOp::Read(b, _) => {
                        uses.read.insert(*b);
                        if !live || !declares_here.contains(b) {
                            uses.escaping.insert(*b);
                        }
                    }
                    CfgOp::Write(b, e) => {
                        if declaring.remove(b) {
                            uses.initializers.insert((*b, *e));
                        }
                        if !declares_here.contains(b) {
                            uses.escaping.insert(*b);
                        }
                        if live {
                            uses.writes.entry(*b).or_default().insert(*e);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    let mut candidates: Vec<(BindingId<'db>, usize)> = uses
        .declared
        .iter()
        .filter(|(b, _)| candidate(**b))
        .map(|(b, g)| (*b, *g))
        .collect();
    candidates.sort_by_key(|(b, _)| b.into_raw().into_u32());

    let mut out = LivenessResult::default();
    let mut dead_in: FxHashMap<usize, FxHashSet<BindingId<'db>>> = FxHashMap::default();
    for (binding, graph) in candidates {
        let writes = uses.writes.get(&binding);
        if !uses.read.contains(&binding) {
            let mut assignments: Vec<ExprId<'db>> = writes
                .into_iter()
                .flatten()
                .copied()
                .filter(|e| !uses.initializers.contains(&(binding, *e)))
                .collect();
            assignments.sort_by_key(|e| e.into_raw().into_u32());
            out.unread_locals.push(UnreadLocal {
                binding,
                assignments,
            });
        } else if !uses.escaping.contains(&binding) {
            dead_in.entry(graph).or_default().insert(binding);
        }
    }

    if dead_in.is_empty() {
        return out;
    }

    let mut analyses = Liveness::analyses(cfg);
    analyses.reverse();

    let mut graph_indices: Vec<usize> = dead_in.keys().copied().collect();
    graph_indices.sort_unstable();
    for index in graph_indices {
        let Some(&(graph, ref analysis)) = analyses.get(index) else {
            continue;
        };
        let result = solve(analysis, graph);
        let wanted = &dead_in[&index];
        // Whether each write is followed by a read on some reachable copy.
        // In `int y = x = 1` the assignment to x and the initializer of y
        // share an expression. Only copies of the same binding's write merge.
        let mut observed: FxHashMap<(BindingId<'db>, ExprId<'db>), bool> = FxHashMap::default();
        for block_id in result.traversal.postorder.iter().copied() {
            if !result.traversal.is_reachable(block_id) {
                continue;
            }
            let block = &graph.blocks[block_id];
            let handler = block.exception.map(|h| &result.block_entry[h]);
            let mut live = result.block_exit[block_id].clone();
            for op in block.ops.iter().rev() {
                if let CfgOp::Write(b, e) = op
                    && wanted.contains(b)
                    && let Some(i) = graph.local_idx(*b)
                {
                    *observed.entry((*b, *e)).or_default() |= live.contains(i);
                }
                analysis.step(op, handler, &mut live, graph);
            }
        }
        out.dead_stores
            .extend(observed.into_iter().filter(|(_, read)| !read).map(
                |((binding, write_expr), _)| DeadStore {
                    binding,
                    write_expr,
                    initializer: uses.initializers.contains(&(binding, write_expr)),
                },
            ));
    }
    out.dead_stores.sort_by_key(|d| (d.write_expr, d.binding));
    out
}

/// One graph with its reachable blocks when the graph itself can run.
struct GraphReach<'a, 'db> {
    graph: &'a Cfg<'db>,
    /// Reachable blocks of `graph`, or `None` when `graph` is an unreachable
    /// lambda body.
    reachable: Option<FxHashSet<BasicBlockId<'db>>>,
}

/// Walk graphs in breadth-first order so each parent marks the lambdas its
/// reachable blocks can reach without solving backward dataflow first.
fn reach_graphs<'a, 'db>(cfg: &'a Cfg<'db>) -> Vec<GraphReach<'a, 'db>> {
    let graphs = graphs_with_lambdas(cfg);
    let mut reachable_graph = vec![true];
    let mut out = Vec::with_capacity(graphs.len());
    for (idx, graph) in graphs.into_iter().enumerate() {
        let live = reachable_graph.get(idx).copied().unwrap_or(false);
        let first_child = reachable_graph.len();
        reachable_graph.resize(first_child + graph.nested.len(), false);
        let reachable = if live {
            let blocks = reachable_blocks(graph);
            if !graph.nested.is_empty() {
                for &id in &blocks {
                    for op in &graph.blocks[id].ops {
                        if let CfgOp::Nested(index) | CfgOp::NestedExit(index, _) = op
                            && let Some(slot) = first_child
                                .checked_add(*index as usize)
                                .and_then(|i| reachable_graph.get_mut(i))
                        {
                            *slot = true;
                        }
                    }
                }
            }
            Some(blocks)
        } else {
            None
        };
        out.push(GraphReach { graph, reachable });
    }
    out
}
