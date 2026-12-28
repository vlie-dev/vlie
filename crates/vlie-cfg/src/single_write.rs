// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Single-write flow analysis for Java and Kotlin bodies.
//!
//! Identifies locals, parameters, and fields assigned exactly once on every
//! normal-completion path (`val`/`final` candidates), accounting for branches,
//! loops, `try`/`finally`, lambdas, and Java inner/anonymous classes.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_hir::{
    BindingId, Body, CompoundAssignOperator, DefKind, Expr, ExprId, FunctionLoc, InferenceResult,
    MemberId, WalkStep, walk_body,
};
use vlie_salsa::Db;

use crate::bitset::BitSet;
use crate::cfg::{BasicBlock, Cfg, CfgOp, Terminator};
use crate::dataflow::{Analysis, Direction, solve};
use crate::definite_assignment::{declared_in, graphs_with_lambdas};
use crate::effective_finality::inner_class_uses;
use crate::flow_body::FlowBody;

/// Result of single-write analysis for a function or initializer body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SingleWriteResult<'db> {
    /// Locals and parameters of the body (including those declared inside
    /// nested lambdas) that are assigned exactly once on every normal-completion
    /// path where they are in scope (`val`/`final` candidates).
    pub single_write_locals: FxHashSet<BindingId<'db>>,
    /// Fields and properties written in the body that are assigned exactly once
    /// on every normal-completion path of the body (`val`/`final` field
    /// candidates).
    pub single_write_fields: FxHashSet<MemberId<'db>>,
}

/// Which locals and fields of the Java or Kotlin body `func` are assigned
/// exactly once on every path (`val`/`final` candidates).
///
/// Empty for a declaration without a body or a file in another language.
// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blockers are `BindingId`
// (`la_arena::Idx<T>`, a `u32` plus `PhantomData`) and `MemberId` (`TypeId`
// interned handle plus `u32`), neither of which carries a database-lifetime
// borrow.
#[salsa::tracked(returns(clone), lru = 128, unsafe(non_salsa_values))]
pub fn single_write_analysis<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<SingleWriteResult<'db>> {
    let Some(flow_body) = FlowBody::prepare(db, func) else {
        return Arc::default();
    };
    let graph = flow_body.graph();
    let bwsm = flow_body.bwsm();
    let infer = flow_body.infer();
    let is_kotlin = flow_body.is_kotlin();

    let mut disqualified_locals = FxHashSet::default();
    if !is_kotlin {
        for captured in inner_class_uses(db, func, bwsm) {
            if captured.is_write {
                disqualified_locals.insert(captured.binding);
            }
        }
    }

    let single_write_locals = analyze_locals(&graph, &mut disqualified_locals);
    let single_write_fields = analyze_fields(&graph, &bwsm.body, infer, is_kotlin);

    Arc::new(SingleWriteResult {
        single_write_locals,
        single_write_fields,
    })
}

pub(crate) fn set_lru_capacity(db: &mut dyn Db, cap: usize) {
    single_write_analysis::set_lru_capacity(db, cap);
}

#[derive(Clone, PartialEq, Eq)]
struct LocalWriteState {
    /// Declared (or unassigned) on some incoming path without a subsequent write.
    uninitialized: BitSet,
    /// Written on at least one incoming path since its declaration (or entry for
    /// parameters).
    possibly_written: BitSet,
    /// Written at a point where `possibly_written` was already true.
    possibly_written_twice: BitSet,
}

impl LocalWriteState {
    fn empty(width: usize) -> Self {
        Self {
            uninitialized: BitSet::new_empty(width),
            possibly_written: BitSet::new_empty(width),
            possibly_written_twice: BitSet::new_empty(width),
        }
    }
}

struct LocalSingleWrite {
    num_locals: usize,
    params: Box<[usize]>,
}

impl LocalSingleWrite {
    fn new(cfg: &Cfg<'_>) -> Self {
        Self {
            num_locals: cfg.num_locals(),
            params: cfg.params.clone(),
        }
    }
}

impl<'db> Analysis<'db> for LocalSingleWrite {
    type State = LocalWriteState;
    const DIRECTION: Direction = Direction::Forward;

    fn initial_state(&self, _cfg: &Cfg<'db>) -> LocalWriteState {
        let mut state = LocalWriteState::empty(self.num_locals);
        for &p in self.params.iter() {
            state.possibly_written.insert(p);
        }
        state
    }

    fn bottom(&self, _cfg: &Cfg<'db>) -> LocalWriteState {
        LocalWriteState::empty(self.num_locals)
    }

    fn merge(&self, a: &LocalWriteState, b: &LocalWriteState) -> LocalWriteState {
        let mut uninitialized = a.uninitialized.clone();
        uninitialized.union_with(&b.uninitialized);
        let mut possibly_written = a.possibly_written.clone();
        possibly_written.union_with(&b.possibly_written);
        let mut possibly_written_twice = a.possibly_written_twice.clone();
        possibly_written_twice.union_with(&b.possibly_written_twice);
        LocalWriteState {
            uninitialized,
            possibly_written,
            possibly_written_twice,
        }
    }

    fn shares(&self, a: &LocalWriteState, b: &LocalWriteState) -> bool {
        a.uninitialized.shares(&b.uninitialized)
            && a.possibly_written.shares(&b.possibly_written)
            && a.possibly_written_twice.shares(&b.possibly_written_twice)
    }

    fn transfer(
        &self,
        block: &BasicBlock<'db>,
        state: &mut LocalWriteState,
        _handler: Option<&LocalWriteState>,
        cfg: &Cfg<'db>,
    ) {
        for op in &block.ops {
            match op {
                CfgOp::Declare(b) | CfgOp::Unassign(b) => {
                    if let Some(i) = cfg.local_idx(*b) {
                        state.uninitialized.insert(i);
                        state.possibly_written.remove(i);
                    }
                }
                CfgOp::Write(b, _) => {
                    if let Some(i) = cfg.local_idx(*b) {
                        if state.possibly_written.contains(i) {
                            state.possibly_written_twice.insert(i);
                        }
                        state.possibly_written.insert(i);
                        state.uninitialized.remove(i);
                    }
                }
                CfgOp::Vacuous => {
                    state.uninitialized = BitSet::new_empty(cfg.num_locals());
                    state.possibly_written = BitSet::new_empty(cfg.num_locals());
                }
                _ => {}
            }
        }
    }
}

fn analyze_locals<'db>(
    root: &Cfg<'db>,
    disqualified: &mut FxHashSet<BindingId<'db>>,
) -> FxHashSet<BindingId<'db>> {
    let graphs = graphs_with_lambdas(root);

    // Any write inside a nested lambda to a binding declared outside that
    // lambda disqualifies the enclosing binding: a lambda may run zero or
    // multiple times.
    for graph in &graphs {
        for nested in graph.nested.iter() {
            let inside = declared_in(&nested.graph);
            for (_, block) in nested.graph.blocks.iter() {
                for op in &block.ops {
                    if let CfgOp::Write(b, _) = op
                        && !inside.contains(b)
                    {
                        disqualified.insert(*b);
                    }
                }
            }
        }
    }

    let mut result = FxHashSet::default();
    for graph in graphs {
        let analysis = LocalSingleWrite::new(graph);
        let solved = solve(&analysis, graph);

        // Candidates owned directly by this graph: its parameters and any
        // binding declared in a reachable block.
        let mut owned: FxHashSet<BindingId<'db>> =
            graph.params.iter().map(|&i| graph.locals[i]).collect();
        let mut ever_written = BitSet::new_empty(graph.num_locals());
        for &p in graph.params.iter() {
            ever_written.insert(p);
        }
        let mut written_twice = BitSet::new_empty(graph.num_locals());

        for block in solved.traversal.reverse_postorder() {
            if !solved.traversal.is_reachable(block) {
                continue;
            }
            for op in &graph.blocks[block].ops {
                if let CfgOp::Declare(b) = op {
                    owned.insert(*b);
                }
            }
            let exit = &solved.block_exit[block];
            ever_written.union_with(&exit.possibly_written);
            written_twice.union_with(&exit.possibly_written_twice);
        }

        // Union `uninitialized` across all reachable normal-completion
        // predecessors of `graph.exit`.
        let mut uninit_at_normal_exit = BitSet::new_empty(graph.num_locals());
        for pred in normal_exit_predecessors(graph, &solved.traversal) {
            uninit_at_normal_exit.union_with(&solved.block_exit[pred].uninitialized);
        }

        for binding in owned {
            if disqualified.contains(&binding) {
                continue;
            }
            let Some(i) = graph.local_idx(binding) else {
                continue;
            };
            if ever_written.contains(i)
                && !written_twice.contains(i)
                && !uninit_at_normal_exit.contains(i)
            {
                result.insert(binding);
            }
        }
    }
    result
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum FieldWriteKind {
    Assign,
    ReadModifyWrite,
}

#[derive(Clone, PartialEq, Eq)]
struct FieldWriteState {
    definitely_written: BitSet,
    possibly_written: BitSet,
    possibly_written_twice: BitSet,
}

struct FieldSingleWrite<'a, 'db> {
    num_fields: usize,
    store_writes: &'a FxHashMap<ExprId<'db>, (usize, FieldWriteKind)>,
}

impl<'db> Analysis<'db> for FieldSingleWrite<'_, 'db> {
    type State = FieldWriteState;
    const DIRECTION: Direction = Direction::Forward;

    fn initial_state(&self, _cfg: &Cfg<'db>) -> FieldWriteState {
        FieldWriteState {
            definitely_written: BitSet::new_empty(self.num_fields),
            possibly_written: BitSet::new_empty(self.num_fields),
            possibly_written_twice: BitSet::new_empty(self.num_fields),
        }
    }

    fn bottom(&self, _cfg: &Cfg<'db>) -> FieldWriteState {
        FieldWriteState {
            definitely_written: BitSet::new_full(self.num_fields),
            possibly_written: BitSet::new_empty(self.num_fields),
            possibly_written_twice: BitSet::new_empty(self.num_fields),
        }
    }

    fn merge(&self, a: &FieldWriteState, b: &FieldWriteState) -> FieldWriteState {
        let mut definitely_written = a.definitely_written.clone();
        definitely_written.intersect_with(&b.definitely_written);
        let mut possibly_written = a.possibly_written.clone();
        possibly_written.union_with(&b.possibly_written);
        let mut possibly_written_twice = a.possibly_written_twice.clone();
        possibly_written_twice.union_with(&b.possibly_written_twice);
        FieldWriteState {
            definitely_written,
            possibly_written,
            possibly_written_twice,
        }
    }

    fn shares(&self, a: &FieldWriteState, b: &FieldWriteState) -> bool {
        a.definitely_written.shares(&b.definitely_written)
            && a.possibly_written.shares(&b.possibly_written)
            && a.possibly_written_twice.shares(&b.possibly_written_twice)
    }

    fn transfer(
        &self,
        block: &BasicBlock<'db>,
        state: &mut FieldWriteState,
        _handler: Option<&FieldWriteState>,
        _cfg: &Cfg<'db>,
    ) {
        for op in &block.ops {
            match op {
                CfgOp::Store(expr) => {
                    if let Some(&(idx, kind)) = self.store_writes.get(expr) {
                        if kind == FieldWriteKind::ReadModifyWrite
                            || state.possibly_written.contains(idx)
                        {
                            state.possibly_written_twice.insert(idx);
                        }
                        state.definitely_written.insert(idx);
                        state.possibly_written.insert(idx);
                    }
                }
                CfgOp::Vacuous => {
                    state.definitely_written = BitSet::new_full(self.num_fields);
                    state.possibly_written = BitSet::new_empty(self.num_fields);
                }
                _ => {}
            }
        }
    }
}

fn analyze_fields<'db>(
    root: &Cfg<'db>,
    body: &Body<'db>,
    infer: &InferenceResult<'db>,
    is_kotlin: bool,
) -> FxHashSet<MemberId<'db>> {
    let mut fields: Vec<MemberId<'db>> = Vec::new();
    let mut field_index: FxHashMap<MemberId<'db>, usize> = FxHashMap::default();
    let mut store_writes: FxHashMap<ExprId<'db>, (usize, FieldWriteKind)> = FxHashMap::default();
    let in_loop_exprs = collect_loop_body_exprs(body);

    for (expr_id, expr) in body.exprs.iter() {
        let (target, kind) = match expr {
            Expr::Assign { target, .. } => (*target, FieldWriteKind::Assign),
            Expr::CompoundAssign { target, .. } => {
                if is_kotlin
                    && infer.compound_assign_operator(expr_id)
                        == Some(CompoundAssignOperator::Assign)
                {
                    continue;
                }
                (*target, FieldWriteKind::ReadModifyWrite)
            }
            Expr::PreIncrement { target }
            | Expr::PreDecrement { target }
            | Expr::PostIncrement { target }
            | Expr::PostDecrement { target } => (*target, FieldWriteKind::ReadModifyWrite),
            _ => continue,
        };
        let Some(member) = resolve_field_member(infer, target) else {
            continue;
        };
        let idx = *field_index.entry(member).or_insert_with(|| {
            let next = fields.len();
            fields.push(member);
            next
        });
        store_writes.insert(expr_id, (idx, kind));
    }

    if fields.is_empty() {
        return FxHashSet::default();
    }

    // Any field written inside a nested lambda or inside any loop construct
    // (even a single-iteration `do { ... } while (false)` or `break`-exiting
    // loop) cannot qualify as single-write.
    let mut disqualified = BitSet::new_empty(fields.len());
    for (&expr_id, &(idx, _)) in &store_writes {
        if in_loop_exprs.contains(&expr_id) {
            disqualified.insert(idx);
        }
    }
    for graph in graphs_with_lambdas(root).into_iter().skip(1) {
        for (_, block) in graph.blocks.iter() {
            for op in &block.ops {
                if let CfgOp::Store(expr) = op
                    && let Some(&(idx, _)) = store_writes.get(expr)
                {
                    disqualified.insert(idx);
                }
            }
        }
    }

    let analysis = FieldSingleWrite {
        num_fields: fields.len(),
        store_writes: &store_writes,
    };
    let solved = solve(&analysis, root);

    let normal_preds = normal_exit_predecessors(root, &solved.traversal);
    if normal_preds.is_empty() {
        return FxHashSet::default();
    }

    let mut written_twice = BitSet::new_empty(fields.len());
    for block in solved.traversal.reverse_postorder() {
        if solved.traversal.is_reachable(block) {
            written_twice.union_with(&solved.block_exit[block].possibly_written_twice);
        }
    }

    let mut definitely_written = BitSet::new_full(fields.len());
    for pred in normal_preds {
        definitely_written.intersect_with(&solved.block_exit[pred].definitely_written);
    }

    fields
        .into_iter()
        .enumerate()
        .filter(|&(idx, _)| {
            !disqualified.contains(idx)
                && !written_twice.contains(idx)
                && definitely_written.contains(idx)
        })
        .map(|(_, member)| member)
        .collect()
}

fn resolve_field_member<'db>(
    infer: &InferenceResult<'db>,
    target: ExprId<'db>,
) -> Option<MemberId<'db>> {
    let def = infer
        .field_resolutions
        .get(target)
        .or_else(|| infer.path_resolutions.get(target))?;
    match def.kind {
        DefKind::Field(member) | DefKind::Property(member) => Some(member),
        _ => None,
    }
}

/// Collect every expression that lies lexically inside an `Expr::Loop` in
/// `body` using the explicit-worklist `walk_body` traversal.
fn collect_loop_body_exprs<'db>(body: &Body<'db>) -> FxHashSet<ExprId<'db>> {
    let mut in_loop = FxHashSet::default();
    let mut loop_depth = 0usize;
    walk_body(body, |step| match step {
        WalkStep::Enter(node) => {
            if let Some(expr_id) = node.as_expr() {
                if matches!(body.exprs[expr_id], Expr::Loop { .. }) {
                    loop_depth += 1;
                } else if loop_depth > 0 {
                    in_loop.insert(expr_id);
                }
            }
        }
        WalkStep::Exit(node) => {
            if let Some(expr_id) = node.as_expr()
                && matches!(body.exprs[expr_id], Expr::Loop { .. })
            {
                loop_depth = loop_depth.saturating_sub(1);
            }
        }
    });
    in_loop
}

pub(crate) fn normal_exit_predecessors<'db>(
    cfg: &Cfg<'db>,
    traversal: &crate::Traversal<'db>,
) -> Vec<crate::BasicBlockId<'db>> {
    let nonlocal: FxHashSet<_> = cfg.nonlocal_returns.iter().copied().collect();
    cfg.predecessors(cfg.exit)
        .iter()
        .copied()
        .filter(|&pred| {
            if !traversal.is_reachable(pred) {
                return false;
            }
            let normal = match cfg.blocks[pred].terminator {
                Terminator::Goto(t) => t == cfg.exit,
                Terminator::Return { .. } => !nonlocal.contains(&pred),
                _ => false,
            };
            normal
                && !cfg
                    .nonlocal_loop_exits
                    .iter()
                    .any(|(_, block)| *block == pred)
        })
        .collect()
}
