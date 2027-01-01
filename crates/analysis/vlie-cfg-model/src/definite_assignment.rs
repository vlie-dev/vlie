// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Definite assignment (Java) — a forward, intersection dataflow analysis.
//!
//! A local must be assigned on *every* path reaching a use (JLS Chapter 16).
//! The lattice is the set of definitely-assigned locals; `merge` is
//! intersection (assigned only if assigned on all incoming edges) and `bottom`
//! is the full set (the intersection identity). Because the CFG branches `&&` /
//! `||` and duplicates `finally`, the JLS's boolean-short-circuit and try-finally
//! rules fall out of the graph structure.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::bitset::BitSet;
use crate::cfg::{BasicBlock, BasicBlockId, Cfg, CfgOp, Terminator};
use crate::dataflow::{Analysis, AnalysisResults, Direction, solve};
use vlie_hir_queries::{BindingId, ExprId};

/// Definite-assignment transfer summary for an invoked nested callback graph.
///
/// Every op in [`DefiniteAssignment`] acts independently on each local bit as
/// `x -> (x & preserve) | gen` with `gen <= preserve`, and path intersection
/// distributes over that form. Because callers combine callback effects with
/// `state.union_with(&exit_state)`, Boolean absorption gives
/// `state | ((state & preserve) | gen) == state | gen`, so solving each
/// invoked callback once bottom-up from the empty seed produces the exact bits
/// it definitely assigns on normal completion and on each non-local jump.
#[derive(Clone)]
struct CallbackDefiniteSummary {
    /// Locals definitely assigned on every reachable normal completion, or
    /// `None` when the callback cannot complete normally.
    normal: Option<BitSet>,
    /// For each non-local jump (`ExprId` raw index) with at least one reachable
    /// exit block, the locals definitely assigned across all its reachable exit
    /// blocks.
    jumps: FxHashMap<u32, BitSet>,
}

/// Precomputed callback summaries for a root CFG and all its nested graphs,
/// keyed by graph pointer address.
#[derive(Default)]
struct CallbackSummaries {
    by_graph: FxHashMap<usize, Arc<[Option<CallbackDefiniteSummary>]>>,
}

impl CallbackSummaries {
    fn compute(root: &Cfg<'_>) -> Self {
        let graphs = graphs_with_lambdas(root);
        let mut needs_summary: FxHashSet<usize> = FxHashSet::default();
        for graph in &graphs {
            for nested in graph.nested.iter() {
                if nested.invoked_in_place || !nested.graph.nonlocal_exits.is_empty() {
                    needs_summary.insert(std::ptr::from_ref(&nested.graph) as usize);
                }
            }
        }
        if needs_summary.is_empty() {
            return Self::default();
        }
        let mut node_summaries: FxHashMap<usize, CallbackDefiniteSummary> = FxHashMap::default();
        let mut by_graph: FxHashMap<usize, Arc<[Option<CallbackDefiniteSummary>]>> =
            FxHashMap::default();
        // `graphs_with_lambdas` is breadth-first (parent before children), so
        // walking in reverse visits every child before its parent.
        for graph in graphs.into_iter().rev() {
            let has_summarized_child = graph
                .nested
                .iter()
                .any(|n| needs_summary.contains(&(std::ptr::from_ref(&n.graph) as usize)));
            let callbacks: Arc<[Option<CallbackDefiniteSummary>]> = if has_summarized_child {
                let list: Arc<[Option<CallbackDefiniteSummary>]> = graph
                    .nested
                    .iter()
                    .map(|n| {
                        node_summaries
                            .get(&(std::ptr::from_ref(&n.graph) as usize))
                            .cloned()
                    })
                    .collect();
                by_graph.insert(std::ptr::from_ref(graph) as usize, Arc::clone(&list));
                list
            } else {
                Arc::from([])
            };
            let ptr = std::ptr::from_ref(graph) as usize;
            if !needs_summary.contains(&ptr) {
                continue;
            }
            let analysis = DefiniteAssignment::with_callbacks(
                graph,
                Some(BitSet::new_empty(graph.num_locals())),
                callbacks,
            );
            let results = solve(&analysis, graph);
            let mut normal: Option<BitSet> = None;
            for exit in graph.normal_exits(&results.traversal.reachable) {
                if let Some(state) = results.block_exit.get(exit) {
                    if let Some(common) = &mut normal {
                        common.intersect_with(state);
                    } else {
                        normal = Some(state.clone());
                    }
                }
            }
            let mut jumps: FxHashMap<u32, BitSet> = FxHashMap::default();
            for &(jump, block) in &graph.nonlocal_exits {
                if results.traversal.is_reachable(block)
                    && let Some(exit) = results.block_exit.get(block)
                {
                    let key = jump.into_raw().into_u32();
                    if let Some(common) = jumps.get_mut(&key) {
                        common.intersect_with(exit);
                    } else {
                        jumps.insert(key, exit.clone());
                    }
                }
            }
            node_summaries.insert(ptr, CallbackDefiniteSummary { normal, jumps });
        }
        Self { by_graph }
    }

    fn for_graph(&self, graph: &Cfg<'_>) -> Arc<[Option<CallbackDefiniteSummary>]> {
        self.by_graph
            .get(&(std::ptr::from_ref(graph) as usize))
            .cloned()
            .unwrap_or_else(|| Arc::from([]))
    }
}

/// Forward intersection analysis tracking definitely-assigned locals.
pub struct DefiniteAssignment {
    num_locals: usize,
    params: Box<[usize]>,
    /// The state the graph starts from besides its parameters: the enclosing
    /// state where a lambda appears, for a lambda body's graph.
    seed: Option<BitSet>,
    /// Precomputed summaries for `cfg.nested[i]`, indexed by `i`.
    callbacks: Arc<[Option<CallbackDefiniteSummary>]>,
}

impl DefiniteAssignment {
    pub fn new(cfg: &Cfg<'_>) -> Self {
        let summaries = CallbackSummaries::compute(cfg);
        Self::with_callbacks(cfg, None, summaries.for_graph(cfg))
    }

    fn with_callbacks(
        cfg: &Cfg<'_>,
        seed: Option<BitSet>,
        callbacks: Arc<[Option<CallbackDefiniteSummary>]>,
    ) -> Self {
        Self {
            num_locals: cfg.num_locals(),
            params: cfg.params.clone(),
            seed,
            callbacks,
        }
    }

    /// One op's effect on the definitely-assigned state.
    fn step<'db>(&self, op: &CfgOp<'db>, state: &mut BitSet, cfg: &Cfg<'db>) {
        match op {
            CfgOp::Write(b, _) => {
                if let Some(i) = cfg.local_idx(*b) {
                    state.insert(i);
                }
            }
            // The edge a constant condition can't take: every local is
            // definitely assigned along it (JLS 16.1.1).
            CfgOp::Vacuous => *state = BitSet::new_full(cfg.num_locals()),
            CfgOp::Declare(b) | CfgOp::Unassign(b) => {
                if let Some(i) = cfg.local_idx(*b) {
                    state.remove(i);
                }
            }
            // A lambda the call runs in place assigns, before the call
            // completes, what its body assigns on every normal completion.
            CfgOp::Nested(index) => {
                let idx = *index as usize;
                if let Some(nested) = cfg.nested.get(idx)
                    && nested.invoked_in_place
                    && let Some(summary) = self.callbacks.get(idx).and_then(Option::as_ref)
                    && let Some(normal) = &summary.normal
                {
                    state.union_with(normal);
                }
            }
            CfgOp::NestedExit(index, source) => {
                if let Some(summary) = self.callbacks.get(*index as usize).and_then(Option::as_ref)
                    && let Some(assigned) = summary.jumps.get(&source.into_raw().into_u32())
                {
                    state.union_with(assigned);
                }
            }
            _ => {}
        }
    }
}

impl<'db> Analysis<'db> for DefiniteAssignment {
    type State = BitSet;
    const DIRECTION: Direction = Direction::Forward;

    fn initial_state(&self, _cfg: &Cfg<'db>) -> BitSet {
        // Parameters are definitely assigned on entry.
        let mut s = self
            .seed
            .clone()
            .unwrap_or_else(|| BitSet::new_empty(self.num_locals));
        for &p in self.params.iter() {
            s.insert(p);
        }
        s
    }

    fn bottom(&self, _cfg: &Cfg<'db>) -> BitSet {
        // Intersection identity: assume everything assigned, let merges remove.
        BitSet::new_full(self.num_locals)
    }

    fn merge(&self, a: &BitSet, b: &BitSet) -> BitSet {
        let mut out = a.clone();
        out.intersect_with(b);
        out
    }

    fn shares(&self, a: &BitSet, b: &BitSet) -> bool {
        a.shares(b)
    }

    /// Kotlin's dead code starts from the locals the jump before it left
    /// assigned. A Java graph has no dead edge.
    fn follows_dead_edges(&self) -> bool {
        true
    }

    fn transfer(
        &self,
        block: &BasicBlock<'db>,
        state: &mut BitSet,
        _handler: Option<&BitSet>,
        cfg: &Cfg<'db>,
    ) {
        for op in &block.ops {
            self.step(op, state, cfg);
        }
    }
}

/// A read of a local that is not definitely assigned on all paths to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UseBeforeAssignment<'db> {
    pub binding: BindingId<'db>,
    pub use_expr: ExprId<'db>,
}

/// Result of the definite-assignment check.
#[derive(Debug, Clone, Default)]
pub struct DefiniteAssignmentResult<'db> {
    pub errors: Vec<UseBeforeAssignment<'db>>,
}

/// Collect use-before-assignment errors, including reads in dead regions.
/// Java starts those regions with earlier locals vacuously assigned (JLS 16).
/// A Kotlin graph starts the code after a jump from the locals the jump
/// leaves assigned, along its dead edges. To check nested bodies too, use
/// [`definite_assignment_with_lambdas`].
pub fn definite_assignment<'db>(cfg: &Cfg<'db>) -> DefiniteAssignmentResult<'db> {
    DefiniteAssignmentResult {
        errors: collect_reads(cfg, false, false)
            .errors_with_graph
            .into_iter()
            .map(|(e, _)| e)
            .collect(),
    }
}

/// The locals definitely assigned just before `expr` is evaluated across every
/// reachable copy of `expr` in `cfg`, or `None` when `cfg` never lowered it or
/// every copy lies in an unreachable block.
fn assigned_before_in_graph<'db>(
    cfg: &Cfg<'db>,
    analysis: &DefiniteAssignment,
    results: &AnalysisResults<'db, BitSet>,
    expr: ExprId<'db>,
) -> Option<BitSet> {
    let primary = *cfg.expr_block_map.get(&expr)?;
    let copies = cfg
        .expr_copy_blocks
        .get(&expr)
        .into_iter()
        .flat_map(|list| list.iter().copied());
    let mut common: Option<BitSet> = None;
    for block in std::iter::once(primary).chain(copies) {
        if !results.traversal.is_reachable(block) {
            continue;
        }
        let mut state = results.block_entry[block].clone();
        for op in &cfg.blocks[block].ops {
            if matches!(op, CfgOp::Expr(e) if *e == expr) {
                break;
            }
            analysis.step(op, &mut state, cfg);
        }
        if let Some(acc) = &mut common {
            acc.intersect_with(&state);
        } else {
            common = Some(state);
        }
    }
    common
}

/// The locals definitely assigned just before the expression `expr` is
/// evaluated, or `None` when the graph never lowered it or every copy lies in
/// an unreachable block.
pub fn definitely_assigned_before<'db>(cfg: &Cfg<'db>, expr: ExprId<'db>) -> Option<BitSet> {
    if !cfg.expr_block_map.contains_key(&expr) {
        return None;
    }
    let analysis = DefiniteAssignment::new(cfg);
    let results = solve(&analysis, cfg);
    assigned_before_in_graph(cfg, &analysis, &results, expr)
}

/// [`definite_assignment`] over the graph and every lambda body in it, each
/// lambda's graph starting from the state where the lambda appears (JLS
/// 16.1.10), so a lambda reading an enclosing local that isn't assigned yet,
/// or its own unassigned local, is reported.
pub fn definite_assignment_with_lambdas<'db>(cfg: &Cfg<'db>) -> DefiniteAssignmentResult<'db> {
    DefiniteAssignmentResult {
        errors: collect_reads(cfg, true, false)
            .errors_with_graph
            .into_iter()
            .map(|(e, _)| e)
            .collect(),
    }
}

/// Solved definite-assignment results across a body's graph and every nested
/// lambda graph, allowing callers to inspect both use-before-assignment errors
/// and pre-expression states without solving twice.
pub struct SolvedDefiniteAssignment<'a, 'db> {
    /// Use-before-assignment errors tagged with the pointer to the graph in
    /// which each read occurred.
    pub errors_with_graph: Vec<(UseBeforeAssignment<'db>, *const Cfg<'db>)>,
    graphs: Vec<(
        &'a Cfg<'db>,
        DefiniteAssignment,
        AnalysisResults<'db, BitSet>,
    )>,
}

impl<'db> SolvedDefiniteAssignment<'_, 'db> {
    /// The locals definitely assigned just before `expr` is evaluated across
    /// every reachable copy in the body and its lambdas, or `None` when no
    /// reachable copy exists.
    pub fn definitely_assigned_before(&self, expr: ExprId<'db>) -> Option<BitSet> {
        let mut common: Option<BitSet> = None;
        for (cfg, analysis, results) in &self.graphs {
            let Some(state) = assigned_before_in_graph(cfg, analysis, results, expr) else {
                continue;
            };
            if let Some(acc) = &mut common {
                acc.intersect_with(&state);
            } else {
                common = Some(state);
            }
        }
        common
    }
}

/// Solve definite assignment across `cfg` and its nested lambdas once,
/// retaining solved per-block states for follow-up queries.
pub fn solve_definite_assignment_with_lambdas<'a, 'db>(
    cfg: &'a Cfg<'db>,
) -> SolvedDefiniteAssignment<'a, 'db> {
    collect_reads(cfg, true, true)
}

/// Like [`definite_assignment_with_lambdas`], tagging each error with the
/// pointer to the graph (root or nested lambda) in which the read occurred.
pub fn definite_assignment_with_lambdas_by_graph<'db>(
    cfg: &Cfg<'db>,
) -> Vec<(UseBeforeAssignment<'db>, *const Cfg<'db>)> {
    collect_reads(cfg, true, false).errors_with_graph
}

enum ReadTask<'a, 'db> {
    Graph(&'a Cfg<'db>, DefiniteAssignment),
    Error((UseBeforeAssignment<'db>, *const Cfg<'db>)),
}

fn collect_reads<'a, 'db>(
    cfg: &'a Cfg<'db>,
    lambdas: bool,
    retain_graphs: bool,
) -> SolvedDefiniteAssignment<'a, 'db> {
    let summaries = CallbackSummaries::compute(cfg);
    let mut errors_with_graph = Vec::new();
    let mut graphs = Vec::new();
    let mut tasks = vec![ReadTask::Graph(
        cfg,
        DefiniteAssignment::with_callbacks(cfg, None, summaries.for_graph(cfg)),
    )];
    while let Some(task) = tasks.pop() {
        let (cfg, analysis) = match task {
            ReadTask::Graph(cfg, analysis) => (cfg, analysis),
            ReadTask::Error(error) => {
                errors_with_graph.push(error);
                continue;
            }
        };
        let start = tasks.len();
        let results = solve(&analysis, cfg);
        let graph_ptr = std::ptr::from_ref(cfg);
        for block in results.traversal.reverse_postorder() {
            let mut state = results.block_entry[block].clone();
            for op in &cfg.blocks[block].ops {
                match op {
                    CfgOp::Read(b, use_expr) => {
                        if let Some(i) = cfg.local_idx(*b)
                            && !state.contains(i)
                        {
                            tasks.push(ReadTask::Error((
                                UseBeforeAssignment {
                                    binding: *b,
                                    use_expr: *use_expr,
                                },
                                graph_ptr,
                            )));
                        }
                    }
                    CfgOp::Nested(index) if lambdas => {
                        if let Some(nested) = cfg.nested.get(*index as usize) {
                            let nested = &nested.graph;
                            let seeded = DefiniteAssignment::with_callbacks(
                                nested,
                                Some(state.clone()),
                                summaries.for_graph(nested),
                            );
                            tasks.push(ReadTask::Graph(nested, seeded));
                        }
                    }
                    _ => {}
                }
                analysis.step(op, &mut state, cfg);
            }
        }
        if retain_graphs {
            graphs.push((cfg, analysis, results));
        }
        // Keep each nested graph's reads at the position of its Nested op,
        // between the enclosing graph's preceding and following reads.
        tasks[start..].reverse();
    }
    SolvedDefiniteAssignment {
        errors_with_graph,
        graphs,
    }
}

/// The bindings among `candidates` that are **not** definitely assigned on every
/// path to the CFG's exit block (Cap 5).
///
/// Run over a class's constructor-init body, with `candidates` the properties
/// that require backing-field initialization, this is the `MustBeInitialized`
/// fact: a property left in the result is uninitialized on some path through the
/// constructor and `init` blocks. Parameters are assigned on entry, and a
/// property with an initializer or an `init`-block assignment on every path is
/// assigned; only genuinely-unassigned bindings remain. A candidate that is not a
/// tracked local of the CFG (e.g. it has no backing field) is treated as
/// unassigned and returned, so callers should pass only real init candidates.
pub fn unassigned_at_exit<'db>(
    cfg: &Cfg<'db>,
    candidates: &[BindingId<'db>],
) -> Vec<BindingId<'db>> {
    if candidates.is_empty() {
        return Vec::new();
    }
    let assigned = definitely_assigned_at_exit(cfg);
    candidates
        .iter()
        .copied()
        .filter(|b| {
            cfg.local_idx(*b)
                .map(|i| !assigned.contains(i))
                .unwrap_or(true)
        })
        .collect()
}

/// The bindings among `candidates` that aren't definitely assigned where the
/// body completes normally: falling off its end or a `return` (JLS 16). A
/// path ending in a `throw` completes abruptly and needs nothing assigned, so
/// a body that never completes normally leaves nothing unassigned.
pub fn unassigned_at_normal_completion<'db>(
    cfg: &Cfg<'db>,
    candidates: &[BindingId<'db>],
) -> Vec<BindingId<'db>> {
    if candidates.is_empty() {
        return Vec::new();
    }
    let assigned = assigned_at_normal_completion(cfg, &DefiniteAssignment::new(cfg));
    candidates
        .iter()
        .copied()
        .filter(|b| cfg.local_idx(*b).is_some_and(|i| !assigned.contains(i)))
        .collect()
}

/// The bindings among `candidates` that are assigned on some path to a normal
/// completion of the body and not on every one.
pub fn partly_assigned_at_normal_completion<'db>(
    cfg: &Cfg<'db>,
    candidates: &[BindingId<'db>],
) -> Vec<BindingId<'db>> {
    if candidates.is_empty() {
        return Vec::new();
    }
    let mut possibly = BitSet::new_empty(cfg.num_locals());
    let callbacks = callback_writes(cfg);
    let analysis = PossiblyAssigned::new(cfg, &callbacks, None);
    for_each_normal_completion(cfg, &analysis, |state| {
        possibly.union_with(state);
    });
    let mut partly = unassigned_at_normal_completion(cfg, candidates);
    partly.retain(|b| cfg.local_idx(*b).is_some_and(|i| possibly.contains(i)));
    partly
}

/// The locals `analysis` finds definitely assigned on every normal completion
/// of the graph ([`Cfg::normal_exits`]). A graph that never completes
/// normally assigns every local.
fn assigned_at_normal_completion<'db>(cfg: &Cfg<'db>, analysis: &DefiniteAssignment) -> BitSet {
    let mut assigned = BitSet::new_full(cfg.num_locals());
    for_each_normal_completion(cfg, analysis, |state| {
        assigned.intersect_with(state);
    });
    assigned
}

/// Gives `visit` the state `analysis` finds at each normal completion of the
/// graph ([`Cfg::normal_exits`]).
fn for_each_normal_completion<'db>(
    cfg: &Cfg<'db>,
    analysis: &impl Analysis<'db, State = BitSet>,
    mut visit: impl FnMut(&BitSet),
) {
    let results = solve(analysis, cfg);
    // Dead code completes no body, normally or otherwise.
    for exit in cfg.normal_exits(&results.traversal.reachable) {
        if let Some(state) = results.block_exit.get(exit) {
            visit(state);
        }
    }
}

/// The set of local indices definitely assigned on every path reaching the CFG
/// exit block. Computed by solving [`DefiniteAssignment`] and applying the exit
/// block's own writes to its entry state.
fn definitely_assigned_at_exit<'db>(cfg: &Cfg<'db>) -> BitSet {
    let analysis = DefiniteAssignment::new(cfg);
    let results = solve(&analysis, cfg);
    let mut state = results.block_entry[cfg.exit].clone();
    for op in &cfg.blocks[cfg.exit].ops {
        if let CfgOp::Write(b, _) = op
            && let Some(i) = cfg.local_idx(*b)
        {
            state.insert(i);
        }
    }
    state
}

/// Forward *union* analysis tracking locals possibly assigned on some path — the
/// dual of [`DefiniteAssignment`]. A bit is set at a program point when at least
/// one incoming path has assigned the local.
struct PossiblyAssigned<'a, 'db> {
    num_locals: usize,
    params: Box<[usize]>,
    seed: Option<BitSet>,
    callbacks: &'a CallbackWritesByGraph<'db>,
    has_callbacks: bool,
}

/// Assignments a callback can leave on each kind of exit. The caller's
/// normal continuation sees only writes on completing paths; a handler
/// can see writes made before an exception interrupts the callback.
struct CallbackWrites<'db> {
    normal: Option<BitSet>,
    during_invocation: BitSet,
    jumps: rustc_hash::FxHashMap<ExprId<'db>, BitSet>,
}

type CallbackWritesByGraph<'db> = rustc_hash::FxHashMap<*const Cfg<'db>, CallbackWrites<'db>>;

impl<'a, 'db> PossiblyAssigned<'a, 'db> {
    fn new(
        cfg: &Cfg<'db>,
        callbacks: &'a CallbackWritesByGraph<'db>,
        seed: Option<BitSet>,
    ) -> Self {
        Self {
            num_locals: cfg.num_locals(),
            params: cfg.params.clone(),
            seed,
            callbacks,
            has_callbacks: cfg.nested.iter().any(|nested| nested.invoked_in_place),
        }
    }

    fn callback(&self, cfg: &Cfg<'db>, index: u32) -> Option<&CallbackWrites<'db>> {
        let nested = cfg.nested.get(index as usize)?;
        self.callbacks.get(&std::ptr::from_ref(&nested.graph))
    }

    fn step(&self, op: &CfgOp<'db>, state: &mut BitSet, cfg: &Cfg<'db>) {
        match op {
            CfgOp::Nested(index) => {
                if let Some(writes) = self.callback(cfg, *index) {
                    state.union_with(writes.normal.as_ref().unwrap_or(&writes.during_invocation));
                }
            }
            CfgOp::NestedExit(index, source) => {
                if let Some(writes) = self.callback(cfg, *index)
                    && let Some(exit) = writes.jumps.get(source)
                {
                    state.union_with(exit);
                }
            }
            _ => possibly_assigned_step(op, state, cfg),
        }
    }
}

/// Compute the effects of invoked subgraphs from the leaves upwards so each
/// is solved once. A stored lambda is never executed by its creation edge.
fn callback_writes<'db>(cfg: &Cfg<'db>) -> CallbackWritesByGraph<'db> {
    let graphs = graphs_with_lambdas(cfg);
    // Every invoked child comes after its invoking graph in this sequence.
    let invoked = graphs
        .iter()
        .flat_map(|graph| {
            graph
                .nested
                .iter()
                .filter(|nested| nested.invoked_in_place)
                .map(|nested| &nested.graph)
        })
        .collect::<Vec<_>>();
    let mut completed = CallbackWritesByGraph::default();
    for graph in invoked.into_iter().rev() {
        let analysis = PossiblyAssigned::new(
            graph,
            &completed,
            Some(BitSet::new_empty(graph.num_locals())),
        );
        let result = solve(&analysis, graph);
        let normal_exits = graph.normal_exits(&result.traversal.reachable);
        let normal = (!normal_exits.is_empty()).then(|| {
            let mut assigned = BitSet::new_empty(graph.num_locals());
            for exit in normal_exits {
                assigned.union_with(&result.block_exit[exit]);
            }
            assigned
        });
        let mut during_invocation = BitSet::new_empty(graph.num_locals());
        for &block in &result.traversal.reachable {
            during_invocation.union_with(&result.block_exit[block]);
            // A nested invocation can throw out of this graph even when it
            // has no lexical catch of its own to materialize the exception.
            for op in &graph.blocks[block].ops {
                if let CfgOp::Nested(index) = op
                    && let Some(writes) = analysis.callback(graph, *index)
                {
                    during_invocation.union_with(&writes.during_invocation);
                }
            }
        }
        let mut jumps: FxHashMap<_, BitSet> = FxHashMap::default();
        for &(source, block) in &graph.nonlocal_exits {
            if result.traversal.is_reachable(block) {
                jumps
                    .entry(source)
                    .or_insert_with(|| BitSet::new_empty(graph.num_locals()))
                    .union_with(&result.block_exit[block]);
            }
        }
        completed.insert(
            std::ptr::from_ref(graph),
            CallbackWrites {
                normal,
                during_invocation,
                jumps,
            },
        );
    }
    completed
}

impl<'db> Analysis<'db> for PossiblyAssigned<'_, 'db> {
    type State = BitSet;
    const DIRECTION: Direction = Direction::Forward;

    fn initial_state(&self, cfg: &Cfg<'db>) -> BitSet {
        // Before a lambda body every local declared outside it is possibly
        // assigned; the body's own locals are reset where it declares them.
        if self.seed.is_none() && cfg.lambda_body {
            return BitSet::new_full(self.num_locals);
        }
        let mut s = self
            .seed
            .clone()
            .unwrap_or_else(|| BitSet::new_empty(self.num_locals));
        for &p in self.params.iter() {
            s.insert(p);
        }
        s
    }

    fn bottom(&self, _cfg: &Cfg<'db>) -> BitSet {
        // Union identity is the empty set.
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

    /// Kotlin's dead code starts from the locals the jump before it left
    /// possibly assigned, so a `val` assigned before it can't be assigned
    /// again. A Java graph has no dead edge.
    fn follows_dead_edges(&self) -> bool {
        true
    }

    fn has_edge_transfer(&self) -> bool {
        self.has_callbacks
    }

    fn edge_transfer(
        &self,
        from: BasicBlockId<'db>,
        to: BasicBlockId<'db>,
        state: &mut BitSet,
        cfg: &Cfg<'db>,
    ) {
        let block = &cfg.blocks[from];
        if block.exception == Some(to)
            || matches!(block.terminator, Terminator::Throw { target } if target == to)
        {
            for op in &block.ops {
                if let CfgOp::Nested(index) = op
                    && let Some(writes) = self.callback(cfg, *index)
                {
                    state.union_with(&writes.during_invocation);
                }
            }
        }
    }

    fn transfer(
        &self,
        block: &BasicBlock<'db>,
        state: &mut BitSet,
        _handler: Option<&BitSet>,
        cfg: &Cfg<'db>,
    ) {
        for op in &block.ops {
            self.step(op, state, cfg);
        }
    }
}

/// One op's effect on the possibly-assigned state.
fn possibly_assigned_step<'db>(op: &CfgOp<'db>, state: &mut BitSet, cfg: &Cfg<'db>) {
    match op {
        CfgOp::Write(b, _) => {
            if let Some(i) = cfg.local_idx(*b) {
                state.insert(i);
            }
        }
        // Along the edge a constant condition can't take every local is
        // definitely unassigned too (JLS 16.1.1), so none is possibly assigned.
        CfgOp::Vacuous => *state = BitSet::new_empty(cfg.num_locals()),
        // A declaration starts its local unassigned, on every loop iteration.
        CfgOp::Declare(b) | CfgOp::Unassign(b) => {
            if let Some(i) = cfg.local_idx(*b) {
                state.remove(i);
            }
        }
        _ => {}
    }
}

/// The possibly-assigned state entering each block on the first pass of every
/// loop: the union over forward edges only, a back edge being one whose target
/// comes no later than its source in reverse postorder. A local possibly
/// assigned here is possibly assigned before the loop's back edge is taken,
/// which javac reports as `var.might.already.be.assigned`; one possibly
/// assigned only with back edges is `var.might.be.assigned.in.loop`. Dead
/// code is visited as [`solve`] visits it: from the vacuous empty state, or
/// in a Kotlin graph from the state its jumps leave, and never into a live
/// block. The traversal orders blocks along dead edges too, and one runs from
/// a jump to the code after it, so it is never a back edge.
fn possibly_assigned_first_pass<'db>(
    cfg: &Cfg<'db>,
    traversal: &crate::Traversal<'db>,
    analysis: &PossiblyAssigned<'_, 'db>,
) -> la_arena::ArenaMap<crate::BasicBlockId<'db>, BitSet> {
    let rpo: Vec<_> = traversal.reverse_postorder().collect();
    let mut order: la_arena::ArenaMap<crate::BasicBlockId<'db>, usize> =
        la_arena::ArenaMap::with_capacity(cfg.blocks.len());
    for (i, &b) in rpo.iter().enumerate() {
        order.insert(b, i);
    }
    let edge_sensitive = analysis.has_edge_transfer();
    let mut entry = la_arena::ArenaMap::default();
    let mut exit: la_arena::ArenaMap<crate::BasicBlockId<'db>, BitSet> =
        la_arena::ArenaMap::default();
    for (i, &block) in rpo.iter().enumerate() {
        let live = traversal.is_reachable(block);
        let mut state = if block == cfg.entry {
            analysis.initial_state(cfg)
        } else {
            BitSet::new_empty(cfg.num_locals())
        };
        let preds = cfg
            .predecessors(block)
            .iter()
            .filter(|&&p| !live || traversal.is_reachable(p));
        let dead_preds = if live {
            &[]
        } else {
            cfg.dead_predecessors(block)
        };
        for pred in preds.chain(dead_preds) {
            if order.get(*pred).is_some_and(|&p| p < i)
                && let Some(s) = exit.get(*pred)
            {
                if edge_sensitive {
                    let mut incoming = s.clone();
                    analysis.edge_transfer(*pred, block, &mut incoming, cfg);
                    state.union_with(&incoming);
                } else {
                    state.union_with(s);
                }
            }
        }
        entry.insert(block, state.clone());
        for op in &cfg.blocks[block].ops {
            analysis.step(op, &mut state, cfg);
        }
        exit.insert(block, state);
    }
    entry
}

/// How a write to a single-assignment (`final`) local violates finality, as
/// javac's attribution and flow analysis tell the cases apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinalViolation {
    /// Assignment to a `final` *parameter*.
    Param,
    /// Assignment to a `final` local its declaration already assigned: an
    /// initializer, a catch parameter or a pattern binding.
    Initialized,
    /// Assignment to a blank `final` that is possibly assigned already
    /// without a loop's back edge.
    MightAlreadyBeAssigned,
    /// Assignment to a blank `final` that is possibly assigned already only
    /// through a loop's back edge.
    AssignedInLoop,
}

/// A finality-violating write to a `final` local or parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FinalWrite<'db> {
    pub binding: BindingId<'db>,
    pub write_expr: ExprId<'db>,
    pub violation: FinalViolation,
}

/// One write to a local after its declaration, with whether the local was
/// possibly assigned before it on the first pass of every loop and with the
/// loops' back edges.
struct Reassignment<'db> {
    binding: BindingId<'db>,
    local: usize,
    write_expr: ExprId<'db>,
    possibly_assigned_first_pass: bool,
    possibly_assigned: bool,
}

/// Every write other than a declaration's own assignment, including writes
/// in dead code, which in a Kotlin graph start from the state the jump
/// before them leaves.
fn reassignments<'db>(
    cfg: &Cfg<'db>,
    callbacks: &CallbackWritesByGraph<'db>,
    need_first_pass: bool,
) -> Vec<Reassignment<'db>> {
    let analysis = PossiblyAssigned::new(cfg, callbacks, None);
    reassignments_in_graph(cfg, &analysis, need_first_pass, |_, _| {})
}

fn reassignments_in_graph<'a, 'db>(
    cfg: &'a Cfg<'db>,
    analysis: &PossiblyAssigned<'_, 'db>,
    need_first_pass: bool,
    mut invoke: impl FnMut(&'a Cfg<'db>, BitSet),
) -> Vec<Reassignment<'db>> {
    let full = solve(analysis, cfg);
    let first =
        need_first_pass.then(|| possibly_assigned_first_pass(cfg, &full.traversal, analysis));
    let mut out = Vec::new();
    // A declaration with a value is followed by its own write in the same
    // block, which assigns the local and reassigns nothing.
    let mut declaring: FxHashSet<BindingId<'db>> = FxHashSet::default();
    for block in full.traversal.reverse_postorder() {
        let mut full_state = full.block_entry[block].clone();
        let mut first_state = first.as_ref().map(|first| {
            first
                .get(block)
                .cloned()
                .unwrap_or_else(|| BitSet::new_empty(cfg.num_locals()))
        });
        declaring.clear();
        for op in &cfg.blocks[block].ops {
            match op {
                CfgOp::Declare(b) if cfg.declared_with_value.contains(b) => {
                    declaring.insert(*b);
                }
                CfgOp::Write(b, write_expr) if !declaring.remove(b) => {
                    if let Some(i) = cfg.local_idx(*b) {
                        out.push(Reassignment {
                            binding: *b,
                            local: i,
                            write_expr: *write_expr,
                            possibly_assigned_first_pass: first_state
                                .as_ref()
                                .is_some_and(|s| s.contains(i)),
                            possibly_assigned: full_state.contains(i),
                        });
                    }
                }
                _ => {}
            }
            if let CfgOp::Nested(index) = op
                && let Some(nested) = cfg.nested.get(*index as usize)
                && nested.invoked_in_place
            {
                invoke(&nested.graph, full_state.clone());
            }
            analysis.step(op, &mut full_state, cfg);
            if let Some(first_state) = &mut first_state {
                analysis.step(op, first_state, cfg);
            }
        }
    }
    out
}

/// Classify writes that violate the single-assignment rule for a `final` local
/// or parameter (`is_immutable`), as javac does.
///
/// A parameter write is [`FinalViolation::Param`] and a write to a local its
/// declaration assigned is [`FinalViolation::Initialized`], whatever the flow.
/// A blank `final` may be assigned only where it is definitely unassigned
/// (JLS 16): a write where it is possibly assigned without a loop's back edge
/// is [`FinalViolation::MightAlreadyBeAssigned`], and one possibly assigned
/// only through a back edge is [`FinalViolation::AssignedInLoop`].
pub fn final_write_violations<'db>(
    cfg: &Cfg<'db>,
    is_immutable: impl Fn(BindingId<'db>) -> bool,
) -> Vec<FinalWrite<'db>> {
    let callbacks = callback_writes(cfg);
    let param_bits: FxHashSet<usize> = cfg.params.iter().copied().collect();
    reassignments(cfg, &callbacks, true)
        .into_iter()
        .filter(|w| is_immutable(w.binding))
        .filter_map(|w| {
            let violation = if param_bits.contains(&w.local) {
                FinalViolation::Param
            } else if cfg.declared_with_value.contains(&w.binding) {
                FinalViolation::Initialized
            } else if w.possibly_assigned_first_pass {
                FinalViolation::MightAlreadyBeAssigned
            } else if w.possibly_assigned {
                FinalViolation::AssignedInLoop
            } else {
                return None;
            };
            Some(FinalWrite {
                binding: w.binding,
                write_expr: w.write_expr,
                violation,
            })
        })
        .collect()
}

/// Kotlin reassignments inside actual callback invocations use the possible
/// assignment state of the caller. A stored lambda starts its own region:
/// deferred captured values outside that region have separate diagnostics.
pub fn kotlin_reassignments<'db>(
    cfg: &Cfg<'db>,
    is_immutable: impl Fn(BindingId<'db>) -> bool,
) -> Vec<(BindingId<'db>, ExprId<'db>)> {
    let callbacks = callback_writes(cfg);
    let graphs = graphs_with_lambdas(cfg);
    let declared = declared_in_all(cfg);
    let regions = std::iter::once(cfg).chain(graphs.iter().flat_map(|graph| {
        graph
            .nested
            .iter()
            .filter(|nested| !nested.invoked_in_place)
            .map(|nested| &nested.graph)
    }));
    let mut violations = Vec::new();
    for region in regions {
        // The outermost graph checks every binding of the body, while a
        // stored literal owns only declarations made in its own region.
        let root_owned;
        let owned: &FxHashSet<BindingId<'db>> = if std::ptr::eq(region, cfg) {
            root_owned = cfg.locals.iter().copied().collect();
            &root_owned
        } else if let Some(own) = declared.get(&std::ptr::from_ref(region)) {
            own
        } else {
            continue;
        };
        let mut pending = vec![(region, None)];
        while let Some((graph, seed)) = pending.pop() {
            let analysis = PossiblyAssigned::new(graph, &callbacks, seed);
            let writes = reassignments_in_graph(graph, &analysis, false, |nested, seed| {
                pending.push((nested, Some(seed)));
            });
            let mut param_bits = BitSet::new_empty(graph.num_locals());
            for &p in graph.params.iter() {
                param_bits.insert(p);
            }
            violations.extend(writes.into_iter().filter_map(|write| {
                (owned.contains(&write.binding)
                    && is_immutable(write.binding)
                    && (write.possibly_assigned
                        || param_bits.contains(write.local)
                        || graph.declared_with_value.contains(&write.binding)))
                .then_some((write.binding, write.write_expr))
            }));
        }
    }
    violations
}

/// The locals that aren't effectively final (JLS 4.12.4), decided by flow as
/// javac decides it: a parameter that is written, and a local written where
/// it is possibly assigned, a loop's back edge included. An increment or
/// compound assignment reads its local, so it needs it assigned and always
/// counts.
///
/// A local its declaration assigned is judged the same way, not by whether
/// any assignment to it exists. A local declared with a value in one `case`
/// of a switch block and assigned in a later `case` that the first never
/// falls into is definitely unassigned there (JLS 16.2.9), so javac keeps it
/// effectively final where the JLS's wording would not.
///
/// Every lambda body's graph is judged the same way for its own locals, and
/// a lambda that assigns a local declared outside it makes that local not
/// effectively final, an assignment no lambda may make (JLS 15.27.2).
pub fn not_effectively_final<'db>(cfg: &Cfg<'db>) -> FxHashSet<BindingId<'db>> {
    let callbacks = callback_writes(cfg);
    let graphs = graphs_with_lambdas(cfg);
    let declared = if cfg.nested.is_empty() && graphs.len() == 1 {
        FxHashMap::default()
    } else {
        declared_in_all(cfg)
    };
    let mut out = FxHashSet::default();
    for graph in graphs {
        let param_bits: FxHashSet<usize> = graph.params.iter().copied().collect();
        out.extend(
            reassignments(graph, &callbacks, false)
                .into_iter()
                .filter(|w| param_bits.contains(&w.local) || w.possibly_assigned)
                .map(|w| w.binding),
        );
        for nested in graph.nested.iter() {
            let Some(inside) = declared.get(&std::ptr::from_ref(&nested.graph)) else {
                continue;
            };
            for (_, block) in nested.graph.blocks.iter() {
                for op in &block.ops {
                    if let CfgOp::Write(b, _) = op
                        && !inside.contains(b)
                    {
                        out.insert(*b);
                    }
                }
            }
        }
    }
    out
}

/// For `root` and every nested graph inside it (keyed by graph pointer), the
/// locals declared in that graph or any graph nested inside it, computed
/// bottom-up in a single pass.
pub fn declared_in_all<'db>(
    root: &Cfg<'db>,
) -> FxHashMap<*const Cfg<'db>, FxHashSet<BindingId<'db>>> {
    let graphs = graphs_with_lambdas(root);
    let mut by_graph: FxHashMap<*const Cfg<'db>, FxHashSet<BindingId<'db>>> = FxHashMap::default();
    for graph in graphs.into_iter().rev() {
        let mut own = FxHashSet::default();
        own.extend(
            graph
                .params
                .iter()
                .filter_map(|&i| graph.locals.get(i).copied()),
        );
        for (_, block) in graph.blocks.iter() {
            for op in &block.ops {
                if let CfgOp::Declare(b) = op {
                    own.insert(*b);
                }
            }
        }
        for nested in graph.nested.iter() {
            if let Some(child) = by_graph.get(&std::ptr::from_ref(&nested.graph)) {
                own.extend(child.iter().copied());
            }
        }
        by_graph.insert(std::ptr::from_ref(graph), own);
    }
    by_graph
}

/// The locals a graph declares: its parameters, its declarations and those of
/// every lambda body inside it. A local outside the set is captured.
pub fn declared_in<'db>(cfg: &Cfg<'db>) -> FxHashSet<BindingId<'db>> {
    let mut out = FxHashSet::default();
    for graph in graphs_with_lambdas(cfg) {
        out.extend(
            graph
                .params
                .iter()
                .filter_map(|&i| graph.locals.get(i).copied()),
        );
        for (_, block) in graph.blocks.iter() {
            for op in &block.ops {
                if let CfgOp::Declare(b) = op {
                    out.insert(*b);
                }
            }
        }
    }
    out
}

/// This graph and every lambda body's graph inside it, outermost first.
pub fn graphs_with_lambdas<'a, 'db>(cfg: &'a Cfg<'db>) -> Vec<&'a Cfg<'db>> {
    let mut out = vec![cfg];
    let mut i = 0;
    while i < out.len() {
        let g = out[i];
        out.extend(g.nested.iter().map(|n| &n.graph));
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use la_arena::{Arena, Idx, RawIdx};
    use smallvec::SmallVec;

    use super::*;
    use crate::cfg::{NestedGraph, compute_predecessors};

    fn binding(n: u32) -> BindingId<'static> {
        Idx::from_raw(RawIdx::from_u32(n))
    }

    fn expr(n: u32) -> ExprId<'static> {
        Idx::from_raw(RawIdx::from_u32(n))
    }

    fn make_cfg(
        blocks: Arena<BasicBlock<'static>>,
        entry: BasicBlockId<'static>,
        exit: BasicBlockId<'static>,
        locals: Arc<[BindingId<'static>]>,
        params: Box<[usize]>,
        nested: Box<[NestedGraph<'static>]>,
        nonlocal_exits: Box<[(ExprId<'static>, BasicBlockId<'static>)]>,
    ) -> Cfg<'static> {
        let predecessors = compute_predecessors(&blocks);
        Cfg {
            blocks,
            entry,
            exit,
            predecessors,
            dead_predecessors: FxHashMap::default(),
            expr_block_map: FxHashMap::default(),
            expr_copy_blocks: FxHashMap::default(),
            locals,
            params,
            declared_with_value: Arc::default(),
            switch_arm_blocks: Box::new([]),
            switch_no_result: Box::new([]),
            nested,
            lambda_body: false,
            nonlocal_exits,
        }
    }

    #[test]
    fn out_of_range_nested_op_does_not_panic() {
        let locals: Arc<[BindingId<'static>]> = Arc::from([binding(0)]);
        let mut blocks = Arena::default();
        let exit = blocks.alloc(BasicBlock {
            ops: SmallVec::new(),
            terminator: Terminator::Unreachable,
            exception: None,
            dead_successor: None,
        });
        let entry = blocks.alloc(BasicBlock {
            ops: SmallVec::from_slice(&[
                CfgOp::Nested(99),
                CfgOp::NestedExit(99, expr(1)),
                CfgOp::Read(binding(0), expr(2)),
            ]),
            terminator: Terminator::Goto(exit),
            exception: None,
            dead_successor: None,
        });
        let cfg = make_cfg(
            blocks,
            entry,
            exit,
            locals,
            Box::new([99]),
            Box::new([]),
            Box::new([]),
        );

        assert_eq!(definite_assignment(&cfg).errors.len(), 1);
        assert_eq!(definite_assignment_with_lambdas(&cfg).errors.len(), 1);
        assert!(final_write_violations(&cfg, |_| true).is_empty());
        assert!(not_effectively_final(&cfg).is_empty());
        assert!(kotlin_reassignments(&cfg, |_| true).is_empty());
        assert!(declared_in(&cfg).is_empty());
    }

    /// Reference direct-seeded definite-assignment transfer for a leaf callback
    /// with no nested graphs, used to verify the precomputed bit-vector summary
    /// across all incoming seed states.
    struct DirectLeafDefiniteAssignment {
        num_locals: usize,
        params: Box<[usize]>,
        seed: BitSet,
    }

    impl<'db> Analysis<'db> for DirectLeafDefiniteAssignment {
        type State = BitSet;
        const DIRECTION: Direction = Direction::Forward;

        fn initial_state(&self, _cfg: &Cfg<'db>) -> BitSet {
            let mut s = self.seed.clone();
            for &p in self.params.iter() {
                s.insert(p);
            }
            s
        }

        fn bottom(&self, _cfg: &Cfg<'db>) -> BitSet {
            BitSet::new_full(self.num_locals)
        }

        fn merge(&self, a: &BitSet, b: &BitSet) -> BitSet {
            let mut out = a.clone();
            out.intersect_with(b);
            out
        }

        fn transfer(
            &self,
            block: &BasicBlock<'db>,
            state: &mut BitSet,
            _handler: Option<&BitSet>,
            cfg: &Cfg<'db>,
        ) {
            for op in &block.ops {
                match op {
                    CfgOp::Write(b, _) => {
                        if let Some(i) = cfg.local_idx(*b) {
                            state.insert(i);
                        }
                    }
                    CfgOp::Vacuous => *state = BitSet::new_full(cfg.num_locals()),
                    CfgOp::Declare(b) | CfgOp::Unassign(b) => {
                        if let Some(i) = cfg.local_idx(*b) {
                            state.remove(i);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn callback_summary_matches_direct_seeded_solve_for_all_seeds() {
        let locals: Arc<[BindingId<'static>]> =
            Arc::from([binding(0), binding(1), binding(2), binding(3)]);
        let jump_expr = expr(10);

        // Callback graph exercising:
        // - normal path A: Write(0), Declare(1)
        // - normal path B: Vacuous (assigns everything)
        // - non-local exit `jump_expr`: Write(2), Declare(3)
        let mut cb_blocks = Arena::default();
        let cb_exit = cb_blocks.alloc(BasicBlock {
            ops: SmallVec::new(),
            terminator: Terminator::Unreachable,
            exception: None,
            dead_successor: None,
        });
        let cb_then = cb_blocks.alloc(BasicBlock {
            ops: SmallVec::from_slice(&[
                CfgOp::Write(binding(0), expr(1)),
                CfgOp::Declare(binding(1)),
            ]),
            terminator: Terminator::Goto(cb_exit),
            exception: None,
            dead_successor: None,
        });
        let cb_vacuous = cb_blocks.alloc(BasicBlock {
            ops: SmallVec::from_slice(&[CfgOp::Vacuous]),
            terminator: Terminator::Goto(cb_exit),
            exception: None,
            dead_successor: None,
        });
        let cb_jump = cb_blocks.alloc(BasicBlock {
            ops: SmallVec::from_slice(&[
                CfgOp::Write(binding(2), expr(2)),
                CfgOp::Declare(binding(3)),
            ]),
            terminator: Terminator::Goto(cb_exit),
            exception: None,
            dead_successor: None,
        });
        let cb_entry = cb_blocks.alloc(BasicBlock {
            ops: SmallVec::new(),
            terminator: Terminator::Switch {
                scrutinee: expr(0),
                arms: Box::new([(None, cb_then), (None, cb_vacuous), (None, cb_jump)]),
                default: None,
            },
            exception: None,
            dead_successor: None,
        });
        let cb_cfg = make_cfg(
            cb_blocks,
            cb_entry,
            cb_exit,
            Arc::clone(&locals),
            Box::new([]),
            Box::new([]),
            Box::new([(jump_expr, cb_jump)]),
        );

        // Outer graph invoking callback normally on one branch and via
        // NestedExit on another, so we verify both summary paths against every
        // possible 4-bit incoming seed.
        for mask in 0u8..16 {
            let mut seed = BitSet::new_empty(4);
            let mut setup_ops: SmallVec<[CfgOp<'static>; 4]> = SmallVec::new();
            for bit in 0..4usize {
                if (mask & (1 << bit)) != 0 {
                    seed.insert(bit);
                    setup_ops.push(CfgOp::Write(binding(bit as u32), expr(100 + bit as u32)));
                }
            }

            // Reference direct seeded solve of the callback.
            let direct = DirectLeafDefiniteAssignment {
                num_locals: 4,
                params: Box::new([]),
                seed: seed.clone(),
            };
            let direct_res = solve(&direct, &cb_cfg);
            let mut expected_normal = seed.clone();
            let mut normal_common: Option<BitSet> = None;
            for exit in cb_cfg.normal_exits(&direct_res.traversal.reachable) {
                let s = &direct_res.block_exit[exit];
                if let Some(acc) = &mut normal_common {
                    acc.intersect_with(s);
                } else {
                    normal_common = Some(s.clone());
                }
            }
            if let Some(common) = normal_common {
                expected_normal.union_with(&common);
            }
            let mut expected_jump = seed;
            expected_jump.union_with(&direct_res.block_exit[cb_jump]);

            // Build outer CFG and run summarized DefiniteAssignment.
            let mut outer_blocks = Arena::default();
            let outer_exit = outer_blocks.alloc(BasicBlock {
                ops: SmallVec::new(),
                terminator: Terminator::Unreachable,
                exception: None,
                dead_successor: None,
            });
            let after_normal = outer_blocks.alloc(BasicBlock {
                ops: SmallVec::from_slice(&[CfgOp::Nested(0)]),
                terminator: Terminator::Goto(outer_exit),
                exception: None,
                dead_successor: None,
            });
            let after_jump = outer_blocks.alloc(BasicBlock {
                ops: SmallVec::from_slice(&[CfgOp::NestedExit(0, jump_expr)]),
                terminator: Terminator::Goto(outer_exit),
                exception: None,
                dead_successor: None,
            });
            let outer_entry = outer_blocks.alloc(BasicBlock {
                ops: setup_ops,
                terminator: Terminator::Branch {
                    condition: expr(99),
                    then_block: after_normal,
                    else_block: after_jump,
                },
                exception: None,
                dead_successor: None,
            });
            let outer_cfg = make_cfg(
                outer_blocks,
                outer_entry,
                outer_exit,
                Arc::clone(&locals),
                Box::new([]),
                Box::new([NestedGraph {
                    lambda: expr(50),
                    graph: cb_cfg.clone(),
                    invoked_in_place: true,
                    called_in_place: true,
                }]),
                Box::new([]),
            );
            let analysis = DefiniteAssignment::new(&outer_cfg);
            let solved = solve(&analysis, &outer_cfg);
            assert_eq!(
                solved.block_exit[after_normal], expected_normal,
                "normal callback mismatch for seed mask {mask:#06b}"
            );
            assert_eq!(
                solved.block_exit[after_jump], expected_jump,
                "non-local exit mismatch for seed mask {mask:#06b}"
            );
        }
    }
}
