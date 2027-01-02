// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Nullability flow analysis for Java and Kotlin bodies.
//!
//! Tracks whether each local variable can hold `null` at each use site across
//! branches, null checks (`== null`, `!= null`), type checks (`instanceof`,
//! `is`, `!is`), safe calls (`?.`), elvis expressions (`?:`), `!!` assertions,
//! loops, `try`/`finally`, lambdas, in-place callbacks, and `vlie-inference-bodies`
//! smart-cast narrowings.

#[path = "nullability_flow/eval.rs"]
mod eval;

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::Language;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{BindingId, Body, Expr, ExprId, FunctionLoc, function_body};
use vlie_salsa::Db;

use crate::flow::unannotated;
use crate::single_write::{SingleWriteResult, single_write_analysis};
use vlie_cfg_model::bitset::BitSet;
use vlie_cfg_model::cfg::{BasicBlock, BasicBlockId, Cfg, CfgOp, Terminator};
use vlie_cfg_model::dataflow::{Analysis, Direction, solve};
use vlie_cfg_model::definite_assignment::graphs_with_lambdas;

use eval::{
    NullabilityCtx, ValuePlan, binding_nullability, build_value_plan, push_unique, type_nullability,
};

/// Nullability state of a local variable at a program point.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum FlowNullability {
    /// No incoming path has established a value (lattice bottom).
    Bottom,
    /// Proven non-null on every incoming path.
    NotNull,
    /// Proven `null` on every incoming path.
    AlwaysNull,
    /// Unannotated Java platform type: neither proven non-null nor explicitly
    /// nullable.
    Unknown,
    /// May hold `null` on at least one incoming path.
    Nullable,
}

impl FlowNullability {
    /// Whether the local can hold `null` at this program point.
    pub fn can_be_null(self) -> bool {
        matches!(self, Self::AlwaysNull | Self::Nullable | Self::Unknown)
    }

    /// Whether the local is proven non-null on every incoming path.
    pub fn is_not_null(self) -> bool {
        self == Self::NotNull
    }

    /// Whether the local is proven `null` on every incoming path.
    pub fn is_always_null(self) -> bool {
        self == Self::AlwaysNull
    }

    /// Join two lattice elements at a control-flow merge point.
    pub fn join(self, other: Self) -> Self {
        use FlowNullability::{AlwaysNull, Bottom, NotNull, Nullable, Unknown};
        match (self, other) {
            (Bottom, x) | (x, Bottom) => x,
            (NotNull, NotNull) => NotNull,
            (AlwaysNull, AlwaysNull) => AlwaysNull,
            (Unknown, Unknown) => Unknown,
            (NotNull, Unknown) | (Unknown, NotNull) => Unknown,
            (Nullable, _) | (_, Nullable) => Nullable,
            (AlwaysNull, NotNull | Unknown) | (NotNull | Unknown, AlwaysNull) => Nullable,
        }
    }
}

/// Result of nullability flow analysis for a function or initializer body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NullabilityFlowResult<'db> {
    /// Nullability state at each reachable local read expression (`ExprId`) in
    /// the body (including nested lambdas), keyed by the read expression.
    /// Reads inside duplicated `finally` blocks join all reachable copies.
    pub use_nullability: FxHashMap<ExprId<'db>, FlowNullability>,
    /// The binding read by each entry in [`Self::use_nullability`].
    pub use_bindings: FxHashMap<ExprId<'db>, BindingId<'db>>,
}

impl<'db> NullabilityFlowResult<'db> {
    /// The nullability of the local read at `use_expr`, if tracked.
    pub fn at_use(&self, use_expr: ExprId<'db>) -> Option<FlowNullability> {
        self.use_nullability.get(&use_expr).copied()
    }

    /// Whether the local read at `use_expr` can hold `null`.
    pub fn can_be_null_at(&self, use_expr: ExprId<'db>) -> bool {
        self.use_nullability
            .get(&use_expr)
            .is_some_and(|n| n.can_be_null())
    }
}

/// For each local read in the Java or Kotlin body `func`, whether the local
/// can hold `null` at that use.
///
/// Empty for a declaration without a body or a file in another language.
// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blockers are `ExprId` and
// `BindingId`, both `la_arena::Idx<T>` (`u32` plus `PhantomData`), which carry
// no database-lifetime borrow.
#[salsa::tracked(returns(clone), lru = 128, unsafe(non_salsa_values))]
pub fn nullability_flow<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<NullabilityFlowResult<'db>> {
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
    if graph.num_locals() == 0 {
        return Arc::default();
    }
    let view = ClassViewKey::of_file(db, func.file(db));
    let infer = vlie_inference_bodies::inference(db, func);

    let value_plan: ValuePlan<'db> = build_value_plan(&bwsm.body, is_kotlin);
    let cfg_plans: FxHashMap<*const Cfg<'db>, CfgPlan<'db>> =
        build_cfg_plans(&graph, &bwsm.body, &value_plan);
    let lambda_summaries = build_lambda_summaries(&graph, |binding| {
        binding_nullability(db, view, is_kotlin, &infer, binding)
    });
    let mut result = NullabilityFlowResult::default();
    let mut infeasible_reads: Vec<(ExprId<'db>, BindingId<'db>)> = Vec::new();
    let mut single_write: Option<Arc<SingleWriteResult<'db>>> = None;

    let ctx = NullabilityCtx {
        db,
        func,
        view,
        is_kotlin,
        body: &bwsm.body,
        scopes: &bwsm.scopes,
        infer: &infer,
        value_plan: &value_plan,
        cfg_plans: &cfg_plans,
        lambda_summaries: &lambda_summaries,
    };

    let apply_smart_cast = |use_expr: ExprId<'db>, nullability: FlowNullability| {
        if infer
            .smart_casts()
            .binary_search_by_key(&use_expr.into_raw(), |e| e.into_raw())
            .is_ok()
            && infer.expr_types.get(use_expr).is_some_and(|ty| {
                type_nullability(db, view, is_kotlin, ty) == FlowNullability::NotNull
            })
        {
            FlowNullability::NotNull
        } else {
            nullability
        }
    };

    let mut worklist: Vec<(&Cfg<'db>, Option<Vec<FlowNullability>>)> = vec![(&graph, None)];
    let mut visited: FxHashSet<*const Cfg<'db>> = FxHashSet::default();
    while let Some((cfg, seed)) = worklist.pop() {
        if !visited.insert(std::ptr::from_ref(cfg)) {
            continue;
        }
        let analysis = NullabilityAnalysis { ctx: &ctx, seed };
        let solved = solve(&analysis, cfg);

        for block_id in solved.traversal.reverse_postorder() {
            if !solved.traversal.is_reachable(block_id) {
                continue;
            }
            let mut state = solved.block_entry[block_id].clone();
            for op in &cfg.blocks[block_id].ops {
                match op {
                    CfgOp::Read(binding, use_expr) => {
                        if let Some(i) = cfg.local_idx(*binding) {
                            if state.unreachable {
                                infeasible_reads.push((*use_expr, *binding));
                            } else {
                                let mut nullability = state.normal[i];
                                if nullability == FlowNullability::Bottom {
                                    nullability = ctx.binding_nullability(*binding);
                                }
                                nullability = apply_smart_cast(*use_expr, nullability);
                                result
                                    .use_nullability
                                    .entry(*use_expr)
                                    .and_modify(|prev| *prev = prev.join(nullability))
                                    .or_insert(nullability);
                                result.use_bindings.insert(*use_expr, *binding);
                            }
                        }
                    }
                    CfgOp::Nested(idx) => {
                        if let Some(nested) = cfg.nested.get(*idx as usize) {
                            let mut lambda_seed = state.normal.clone();
                            if !nested.called_in_place {
                                let sw = single_write
                                    .get_or_insert_with(|| single_write_analysis(db, func));
                                for (i, binding) in nested.graph.locals.iter().enumerate() {
                                    if !sw.single_write_locals.contains(binding)
                                        && let Some(slot) = lambda_seed.get_mut(i)
                                    {
                                        *slot = ctx.binding_nullability(*binding);
                                    }
                                }
                            }
                            worklist.push((&nested.graph, Some(lambda_seed)));
                        }
                    }
                    _ => {}
                }
                if !state.unreachable {
                    ctx.step(op, &mut state, cfg);
                }
            }
        }
    }

    // Reads that only appear in CFG-reachable but flow-infeasible blocks (such
    // as a `CfgOp::Vacuous` branch or an untaken `NullBranch` arm) still get a
    // conservative fallback without polluting feasible copies of the same read.
    for (use_expr, binding) in infeasible_reads {
        if let std::collections::hash_map::Entry::Vacant(slot) =
            result.use_nullability.entry(use_expr)
        {
            let nullability = apply_smart_cast(use_expr, ctx.binding_nullability(binding));
            slot.insert(nullability);
            result.use_bindings.insert(use_expr, binding);
        }
    }

    Arc::new(result)
}

pub(crate) fn set_lru_capacity(db: &mut dyn Db, cap: usize) {
    nullability_flow::set_lru_capacity(db, cap);
}

/// A lowered `Elvis` or `SafeCall` branch site in a single [`Cfg`], handling
/// both [`Terminator::Branch`] and folded [`Terminator::Goto`] with
/// [`BasicBlock::dead_successor`](vlie_cfg_model::cfg::BasicBlock::dead_successor).
pub(super) struct NullBranchSite<'db> {
    pub(super) tested: ExprId<'db>,
    pub(super) non_null_block: BasicBlockId<'db>,
    pub(super) null_block: BasicBlockId<'db>,
    pub(super) is_elvis: bool,
    pub(super) slots: Vec<usize>,
}

/// Per-[`Cfg`] edge-transfer metadata derived from [`ValuePlan`].
pub(super) struct CfgPlan<'db> {
    pub(super) null_branches: FxHashMap<BasicBlockId<'db>, NullBranchSite<'db>>,
    pub(super) block_entry_writes: FxHashMap<BasicBlockId<'db>, Vec<usize>>,
}

fn expr_blocks<'db>(cfg: &Cfg<'db>, expr: ExprId<'db>) -> Vec<BasicBlockId<'db>> {
    let mut blocks = Vec::new();
    if let Some(&first) = cfg.expr_block_map.get(&expr) {
        blocks.push(first);
    }
    if let Some(copies) = cfg.expr_copy_blocks.get(&expr) {
        blocks.extend(copies.iter().copied());
    }
    blocks
}

fn build_cfg_plans<'db>(
    root: &Cfg<'db>,
    body: &Body<'db>,
    plan: &ValuePlan<'db>,
) -> FxHashMap<*const Cfg<'db>, CfgPlan<'db>> {
    let mut out = FxHashMap::default();
    for cfg in graphs_with_lambdas(root) {
        let mut null_branches = FxHashMap::default();
        let mut block_entry_writes: FxHashMap<BasicBlockId<'db>, Vec<usize>> = FxHashMap::default();

        for (expr_id, expr) in body.exprs.iter() {
            let (is_elvis, tested, branch_expr) = match expr {
                Expr::Elvis {
                    expr: lhs,
                    fallback,
                } => (true, unannotated(body, *lhs), *fallback),
                Expr::SafeCall { receiver, call } => (false, unannotated(body, *receiver), *call),
                _ => continue,
            };
            let slots = plan
                .null_branch_slots
                .get(&expr_id)
                .cloned()
                .unwrap_or_default();
            for run in expr_blocks(cfg, branch_expr) {
                let Some(pred) = cfg
                    .predecessors(run)
                    .iter()
                    .chain(cfg.dead_predecessors(run).iter())
                    .copied()
                    .next()
                else {
                    continue;
                };
                let block = &cfg.blocks[pred];
                let targets = match block.terminator {
                    Terminator::Branch {
                        then_block,
                        else_block,
                        ..
                    } if (is_elvis && else_block == run) || (!is_elvis && then_block == run) => {
                        Some((then_block, else_block))
                    }
                    Terminator::Goto(target) => block.dead_successor.and_then(|dead| {
                        let skip = if target == run {
                            dead
                        } else if dead == run {
                            target
                        } else {
                            return None;
                        };
                        Some(if is_elvis { (skip, run) } else { (run, skip) })
                    }),
                    _ => None,
                };
                if let Some((non_null_block, null_block)) = targets {
                    null_branches.insert(
                        pred,
                        NullBranchSite {
                            tested,
                            non_null_block,
                            null_block,
                            is_elvis,
                            slots: slots.clone(),
                        },
                    );
                }
            }
        }

        for (&expr_id, slots) in &plan.unit_or_bool_writes {
            for block in expr_blocks(cfg, expr_id) {
                let entry = block_entry_writes.entry(block).or_default();
                for &slot in slots {
                    push_unique(entry, slot);
                }
            }
        }

        out.insert(
            std::ptr::from_ref(cfg),
            CfgPlan {
                null_branches,
                block_entry_writes,
            },
        );
    }
    out
}

struct LambdaSummary {
    /// Local indices declared in this lambda or any lambda nested inside it.
    declared: BitSet,
    /// Enclosing local indices written by this lambda or any lambda nested
    /// inside it, paired with each local's declared nullability.
    written_captures: Box<[(usize, FlowNullability)]>,
}

fn build_lambda_summaries<'db>(
    root: &Cfg<'db>,
    binding_nullability_of: impl Fn(BindingId<'db>) -> FlowNullability,
) -> FxHashMap<*const Cfg<'db>, LambdaSummary> {
    let mut out = FxHashMap::default();
    if root.nested.is_empty() {
        return out;
    }
    let graphs = graphs_with_lambdas(root);
    let num_locals = root.num_locals();
    let mut written_by_ptr: FxHashMap<*const Cfg<'db>, BitSet> = FxHashMap::default();
    for (index, graph) in graphs.into_iter().enumerate().rev() {
        if index == 0 {
            continue;
        }
        let mut declared = BitSet::new_empty(num_locals);
        for &p in graph.params.iter() {
            declared.insert(p);
        }
        let mut written = BitSet::new_empty(num_locals);
        for (_, block) in graph.blocks.iter() {
            for op in &block.ops {
                match op {
                    CfgOp::Declare(b) => {
                        if let Some(i) = graph.local_idx(*b) {
                            declared.insert(i);
                        }
                    }
                    CfgOp::Write(b, _) => {
                        if let Some(i) = graph.local_idx(*b) {
                            written.insert(i);
                        }
                    }
                    _ => {}
                }
            }
        }
        for child in graph.nested.iter() {
            let child_ptr = std::ptr::from_ref(&child.graph);
            if let Some(child_summary) = out.get(&child_ptr) {
                declared.union_with(&child_summary.declared);
            }
            if let Some(child_written) = written_by_ptr.get(&child_ptr) {
                written.union_with(child_written);
            }
        }
        let written_captures: Box<[(usize, FlowNullability)]> = written
            .iter_set()
            .filter(|&i| !declared.contains(i))
            .filter_map(|i| {
                let &binding = graph.locals.get(i)?;
                Some((i, binding_nullability_of(binding)))
            })
            .collect();
        let ptr = std::ptr::from_ref(graph);
        written_by_ptr.insert(ptr, written);
        out.insert(
            ptr,
            LambdaSummary {
                declared,
                written_captures,
            },
        );
    }
    out
}

#[derive(Clone, PartialEq, Eq)]
struct ExceptionState {
    normal: Vec<FlowNullability>,
    values: Vec<FlowNullability>,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct NullabilityState {
    /// True iff no feasible path has reached this program point (lattice bottom).
    pub(super) unreachable: bool,
    pub(super) normal: Vec<FlowNullability>,
    /// Nullability values carried along CFG edges for slotted control-flow
    /// expressions (`Elvis`, `SafeCall`, `If`, `Block`, `Match`, `Try`, etc.).
    pub(super) values: Vec<FlowNullability>,
    /// Joined intermediate states across every operation of a block that has
    /// an exception handler (`block.exception.is_some()`). Always `None` on
    /// block entry and outside `try` blocks.
    exception: Option<ExceptionState>,
}

impl NullabilityState {
    pub(super) fn make_unreachable(&mut self) {
        self.unreachable = true;
        self.normal.fill(FlowNullability::Bottom);
        self.values.fill(FlowNullability::Bottom);
    }
}

fn join_into(dst: &mut [FlowNullability], src: &[FlowNullability]) {
    for (d, &s) in dst.iter_mut().zip(src.iter()) {
        *d = d.join(s);
    }
}

struct NullabilityAnalysis<'a, 'db> {
    ctx: &'a NullabilityCtx<'a, 'db>,
    seed: Option<Vec<FlowNullability>>,
}

impl<'db> NullabilityAnalysis<'_, 'db> {
    fn apply_entry_writes(
        &self,
        block: BasicBlockId<'db>,
        state: &mut NullabilityState,
        cfg: &Cfg<'db>,
    ) {
        if state.unreachable {
            return;
        }
        if let Some(plan) = self.ctx.cfg_plan(cfg)
            && let Some(slots) = plan.block_entry_writes.get(&block)
        {
            for &slot in slots {
                state.values[slot] = FlowNullability::NotNull;
            }
        }
    }
}

impl<'db> Analysis<'db> for NullabilityAnalysis<'_, 'db> {
    type State = NullabilityState;
    const DIRECTION: Direction = Direction::Forward;

    fn initial_state(&self, cfg: &Cfg<'db>) -> NullabilityState {
        let mut normal = self
            .seed
            .clone()
            .unwrap_or_else(|| vec![FlowNullability::Bottom; cfg.num_locals()]);
        for &p in cfg.params.iter() {
            if let Some(slot) = normal.get_mut(p)
                && let Some(&binding) = cfg.locals.get(p)
            {
                *slot = self.ctx.binding_nullability(binding);
            }
        }
        let mut state = NullabilityState {
            unreachable: false,
            normal,
            values: vec![FlowNullability::Bottom; self.ctx.value_plan.num_slots],
            exception: None,
        };
        self.apply_entry_writes(cfg.entry, &mut state, cfg);
        state
    }

    fn bottom(&self, cfg: &Cfg<'db>) -> NullabilityState {
        NullabilityState {
            unreachable: true,
            normal: vec![FlowNullability::Bottom; cfg.num_locals()],
            values: vec![FlowNullability::Bottom; self.ctx.value_plan.num_slots],
            exception: None,
        }
    }

    fn merge(&self, a: &NullabilityState, b: &NullabilityState) -> NullabilityState {
        if a.unreachable {
            return NullabilityState {
                unreachable: b.unreachable,
                normal: b.normal.clone(),
                values: b.values.clone(),
                exception: None,
            };
        }
        if b.unreachable {
            return NullabilityState {
                unreachable: false,
                normal: a.normal.clone(),
                values: a.values.clone(),
                exception: None,
            };
        }
        NullabilityState {
            unreachable: false,
            normal: a
                .normal
                .iter()
                .zip(b.normal.iter())
                .map(|(x, y)| x.join(*y))
                .collect(),
            values: a
                .values
                .iter()
                .zip(b.values.iter())
                .map(|(x, y)| x.join(*y))
                .collect(),
            exception: None,
        }
    }

    fn has_edge_transfer(&self) -> bool {
        true
    }

    fn edge_transfer(
        &self,
        from: BasicBlockId<'db>,
        to: BasicBlockId<'db>,
        state: &mut NullabilityState,
        cfg: &Cfg<'db>,
    ) {
        let exc = state.exception.take();
        if cfg.blocks[from].exception == Some(to) {
            if let Some(exc) = exc {
                state.unreachable = false;
                state.normal = exc.normal;
                state.values = exc.values;
            }
            self.apply_entry_writes(to, state, cfg);
            return;
        }
        if state.unreachable {
            return;
        }
        if let Some(plan) = self.ctx.cfg_plan(cfg)
            && let Some(site) = plan.null_branches.get(&from)
        {
            let is_non_null = if to == site.non_null_block && to != site.null_block {
                Some(true)
            } else if to == site.null_block && to != site.non_null_block {
                Some(false)
            } else {
                None
            };
            if let Some(is_non_null) = is_non_null {
                let tested_val = self.ctx.eval_expr_in_state(site.tested, state, cfg);
                let feasible = if is_non_null {
                    !matches!(
                        tested_val,
                        FlowNullability::Bottom | FlowNullability::AlwaysNull
                    )
                } else {
                    !matches!(
                        tested_val,
                        FlowNullability::Bottom | FlowNullability::NotNull
                    )
                };
                if !feasible {
                    state.make_unreachable();
                    return;
                }
                if let Some(binding) = self.ctx.resolve_local(site.tested)
                    && let Some(i) = cfg.local_idx(binding)
                {
                    state.normal[i] = if is_non_null {
                        FlowNullability::NotNull
                    } else {
                        FlowNullability::AlwaysNull
                    };
                }
                if site.is_elvis && is_non_null {
                    for &slot in &site.slots {
                        state.values[slot] = FlowNullability::NotNull;
                    }
                } else if !site.is_elvis && !is_non_null {
                    for &slot in &site.slots {
                        state.values[slot] = FlowNullability::AlwaysNull;
                    }
                }
                self.apply_entry_writes(to, state, cfg);
                return;
            }
        }
        if let Terminator::Branch {
            condition,
            then_block,
            else_block,
        } = cfg.blocks[from].terminator
            && then_block != else_block
        {
            if to == then_block {
                self.ctx
                    .refine_branch(condition, true, &mut state.normal, cfg);
            } else if to == else_block {
                self.ctx
                    .refine_branch(condition, false, &mut state.normal, cfg);
            }
        }
        self.apply_entry_writes(to, state, cfg);
    }

    fn transfer(
        &self,
        block: &BasicBlock<'db>,
        state: &mut NullabilityState,
        _handler: Option<&NullabilityState>,
        cfg: &Cfg<'db>,
    ) {
        state.exception = None;
        if state.unreachable {
            return;
        }
        if block.exception.is_some() && !block.ops.is_empty() {
            let mut exc = ExceptionState {
                normal: state.normal.clone(),
                values: state.values.clone(),
            };
            for op in &block.ops {
                self.ctx.step(op, state, cfg);
                if state.unreachable {
                    break;
                }
                join_into(&mut exc.normal, &state.normal);
                join_into(&mut exc.values, &state.values);
            }
            state.exception = Some(exc);
        } else {
            for op in &block.ops {
                if state.unreachable {
                    break;
                }
                self.ctx.step(op, state, cfg);
            }
        }
    }
}
