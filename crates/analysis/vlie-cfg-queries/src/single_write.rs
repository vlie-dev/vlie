// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Single-write flow analysis for Java and Kotlin bodies.
//!
//! Identifies locals, parameters, and fields assigned exactly once on every
//! normal-completion path (`val`/`final` candidates), accounting for branches,
//! loops, `try`/`finally`, lambdas, and inner/anonymous classes.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::Language;
use vlie_hir_queries::{
    BindingId, Body, CompoundAssignOperator, DefKind, Expr, ExprId, FunctionLoc, InferenceResult,
    InnerClass, MemberId, WalkStep, function_body, inner_class_bodies, walk_body,
};
use vlie_salsa::Db;

use crate::effective_finality::inner_class_uses;
use crate::flow::unannotated;
use vlie_cfg_model::bitset::BitSet;
use vlie_cfg_model::cfg::{BasicBlock, Cfg, CfgOp};
use vlie_cfg_model::dataflow::{Analysis, Direction, solve};
use vlie_cfg_model::definite_assignment::graphs_with_lambdas;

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
    let Some(sf) = db.lookup_file(func.file(db)) else {
        return Arc::default();
    };
    let is_kotlin = match sf.language(db) {
        Language::Java => false,
        Language::Kotlin | Language::KotlinScript => true,
        _ => return Arc::default(),
    };
    let bwsm = function_body(db, func);
    if bwsm.body.body_expr.is_none() {
        return Arc::default();
    }
    let Some(graph) = crate::body_flow_graph(db, func) else {
        return Arc::default();
    };
    let infer = vlie_inference_bodies::inference(db, func);

    let mut disqualified_locals = FxHashSet::default();
    if !is_kotlin {
        for captured in inner_class_uses(db, func, &bwsm) {
            if captured.is_write {
                disqualified_locals.insert(captured.binding);
            }
        }
    }

    let single_write_locals = analyze_locals(&graph, &mut disqualified_locals);
    let single_write_fields = analyze_fields(db, func, &graph, &bwsm.body, &infer, is_kotlin);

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
                    // A vacuous branch (such as Java `if (false)`) satisfies
                    // definite initialization along the unreachable-at-runtime
                    // edge, but must preserve `possibly_written` so a write
                    // inside it still disqualifies an already-written local.
                    state.uninitialized = BitSet::new_empty(cfg.num_locals());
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

    // Map each tracked local to the graph index that declares it (as a
    // parameter or via `CfgOp::Declare`) in a single linear pass, avoiding an
    // O(L^2 * B) per-lambda walk. Any write inside a nested lambda to a local
    // owned by an enclosing graph disqualifies that local: a lambda may run
    // zero or multiple times.
    let mut owner_graph: Vec<Option<usize>> = vec![None; root.num_locals()];
    for (graph_idx, graph) in graphs.iter().enumerate() {
        for &p in graph.params.iter() {
            if let Some(slot) = owner_graph.get_mut(p) {
                *slot = Some(graph_idx);
            }
        }
        for (_, block) in graph.blocks.iter() {
            for op in &block.ops {
                if let CfgOp::Declare(b) = op
                    && let Some(i) = graph.local_idx(*b)
                    && let Some(slot) = owner_graph.get_mut(i)
                {
                    *slot = Some(graph_idx);
                }
            }
        }
    }
    for (graph_idx, graph) in graphs.iter().enumerate().skip(1) {
        for (_, block) in graph.blocks.iter() {
            for op in &block.ops {
                if let CfgOp::Write(b, _) = op
                    && graph
                        .local_idx(*b)
                        .and_then(|i| owner_graph.get(i).copied().flatten())
                        != Some(graph_idx)
                {
                    disqualified.insert(*b);
                }
            }
        }
    }

    let mut result = FxHashSet::default();
    for graph in graphs {
        let analysis = LocalSingleWrite::new(graph);
        let solved = solve(&analysis, graph);

        let normal_preds = graph.normal_exits(&solved.traversal.reachable);
        if normal_preds.is_empty() {
            continue;
        }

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
        for pred in normal_preds {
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
                    // Keep `possibly_written` intact so a store inside a
                    // vacuous branch (such as `if (false)`) still disqualifies
                    // a field written before it.
                    state.definitely_written = BitSet::new_full(self.num_fields);
                }
                _ => {}
            }
        }
    }
}

fn analyze_fields<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    root: &Cfg<'db>,
    body: &Body<'db>,
    infer: &InferenceResult<'db>,
    is_kotlin: bool,
) -> FxHashSet<MemberId<'db>> {
    let mut fields: Vec<MemberId<'db>> = Vec::new();
    let mut field_index: FxHashMap<MemberId<'db>, usize> = FxHashMap::default();
    let mut store_writes: FxHashMap<ExprId<'db>, (usize, FieldWriteKind)> = FxHashMap::default();

    for (expr_id, expr) in body.exprs.iter() {
        // A call of an assignment operator writes nothing.
        if is_kotlin
            && infer.compound_assign_operator(expr_id) == Some(CompoundAssignOperator::Assign)
        {
            continue;
        }
        let (target, kind) = match expr {
            Expr::Assign { target, .. } => (*target, FieldWriteKind::Assign),
            Expr::CompoundAssign { target, .. } => (*target, FieldWriteKind::ReadModifyWrite),
            Expr::PreIncrement { target }
            | Expr::PreDecrement { target }
            | Expr::PostIncrement { target }
            | Expr::PostDecrement { target } => (*target, FieldWriteKind::ReadModifyWrite),
            _ => continue,
        };
        let Some(member) = resolve_field_member(body, infer, target) else {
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

    let in_loop_exprs = collect_loop_body_exprs(body);

    // Any field written inside a nested lambda, an inner/anonymous class, or
    // any loop construct (even a single-iteration `do { ... } while (false)`
    // or `break`-exiting loop) cannot qualify as single-write.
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
    if !body.anonymous_classes.is_empty() || !body.local_classes.is_empty() {
        let anon_classes = (0..body.anonymous_classes.len() as u32).map(InnerClass::Anonymous);
        let local_classes = (0..body.local_classes.len() as u32).map(InnerClass::Local);
        for class in anon_classes.chain(local_classes) {
            for method in inner_class_bodies(db, func, class) {
                let method_bwsm = function_body(db, method);
                if method_bwsm.body.body_expr.is_none() {
                    continue;
                }
                let method_infer = vlie_inference_bodies::inference(db, method);
                for (expr_id, expr) in method_bwsm.body.exprs.iter() {
                    if is_kotlin
                        && method_infer.compound_assign_operator(expr_id)
                            == Some(CompoundAssignOperator::Assign)
                    {
                        continue;
                    }
                    let target = match expr {
                        Expr::Assign { target, .. }
                        | Expr::CompoundAssign { target, .. }
                        | Expr::PreIncrement { target }
                        | Expr::PreDecrement { target }
                        | Expr::PostIncrement { target }
                        | Expr::PostDecrement { target } => *target,
                        _ => continue,
                    };
                    if let Some(member) =
                        resolve_field_member(&method_bwsm.body, &method_infer, target)
                        && let Some(&idx) = field_index.get(&member)
                    {
                        disqualified.insert(idx);
                    }
                }
            }
        }
    }

    let analysis = FieldSingleWrite {
        num_fields: fields.len(),
        store_writes: &store_writes,
    };
    let solved = solve(&analysis, root);

    let normal_preds = root.normal_exits(&solved.traversal.reachable);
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
    body: &Body<'db>,
    infer: &InferenceResult<'db>,
    target: ExprId<'db>,
) -> Option<MemberId<'db>> {
    let target = unannotated(body, target);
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
