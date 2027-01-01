// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Nullability flow analysis for Java and Kotlin bodies.
//!
//! Tracks whether each local variable can hold `null` at each use site across
//! branches, null checks (`== null`, `!= null`), type checks (`instanceof`,
//! `is`, `!is`), safe calls (`?.`), elvis expressions (`?:`), `!!` assertions,
//! loops, `try`/`finally`, lambdas, in-place callbacks, and `vlie-inference-bodies`
//! smart-cast narrowings.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::Language;
use vlie_hir_queries::{
    BinaryOp, BindingId, Body, BodyScopes, DefKind, Expr, ExprId, FunctionLoc, InferenceResult,
    LiteralKind, function_body,
};
use vlie_item_tree::TypeRef;
use vlie_salsa::Db;
use vlie_type_model::{Nullability, Type, TypeKind};

use crate::flow::unannotated;
use crate::single_write::{SingleWriteResult, single_write_analysis};
use vlie_cfg_model::bitset::BitSet;
use vlie_cfg_model::cfg::{BasicBlock, BasicBlockId, Cfg, CfgOp, Terminator};
use vlie_cfg_model::dataflow::{Analysis, Direction, solve};
use vlie_cfg_model::definite_assignment::graphs_with_lambdas;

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
    if !matches!(
        sf.language(db),
        Language::Java | Language::Kotlin | Language::KotlinScript
    ) {
        return Arc::default();
    }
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
    let infer = vlie_inference_bodies::inference(db, func);

    let null_branch_tested = collect_null_branch_tested(&bwsm.body);
    let lambda_summaries =
        build_lambda_summaries(&graph, |binding| binding_nullability(db, &infer, binding));
    let mut result = NullabilityFlowResult::default();
    let mut single_write: Option<Arc<SingleWriteResult<'db>>> = None;

    let ctx = NullabilityCtx {
        db,
        func,
        body: &bwsm.body,
        scopes: &bwsm.scopes,
        infer: &infer,
        null_branch_tested: &null_branch_tested,
        lambda_summaries: &lambda_summaries,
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
            let mut state = solved.block_entry[block_id].normal.clone();
            for op in &cfg.blocks[block_id].ops {
                match op {
                    CfgOp::Read(binding, use_expr) => {
                        if let Some(i) = cfg.local_idx(*binding) {
                            let mut nullability = state[i];
                            if nullability == FlowNullability::Bottom {
                                nullability = ctx.binding_nullability(*binding);
                            }
                            if infer
                                .smart_casts()
                                .binary_search_by_key(&use_expr.into_raw(), |e| e.into_raw())
                                .is_ok()
                                && infer
                                    .expr_types
                                    .get(*use_expr)
                                    .is_some_and(|ty| ty.nullability(db) == Nullability::NotNull)
                            {
                                nullability = FlowNullability::NotNull;
                            }
                            result
                                .use_nullability
                                .entry(*use_expr)
                                .and_modify(|prev| *prev = prev.join(nullability))
                                .or_insert(nullability);
                            result.use_bindings.insert(*use_expr, *binding);
                        }
                    }
                    CfgOp::Nested(idx) => {
                        if let Some(nested) = cfg.nested.get(*idx as usize) {
                            let mut lambda_seed = state.clone();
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
                ctx.step(op, &mut state, cfg);
            }
        }
    }

    Arc::new(result)
}

pub(crate) fn set_lru_capacity(db: &mut dyn Db, cap: usize) {
    nullability_flow::set_lru_capacity(db, cap);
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

fn type_nullability<'db>(db: &'db dyn Db, ty: Type<'db>) -> FlowNullability {
    match ty.kind(db) {
        TypeKind::Error => FlowNullability::Unknown,
        TypeKind::Never if ty.nullability(db) == Nullability::Nullable => {
            FlowNullability::AlwaysNull
        }
        TypeKind::Primitive(_) | TypeKind::Unit => FlowNullability::NotNull,
        _ => match ty.nullability(db) {
            Nullability::NotNull => FlowNullability::NotNull,
            Nullability::Nullable => FlowNullability::Nullable,
            Nullability::Unknown => FlowNullability::Unknown,
        },
    }
}

fn binding_nullability<'db>(
    db: &'db dyn Db,
    infer: &InferenceResult<'db>,
    binding: BindingId<'db>,
) -> FlowNullability {
    infer
        .binding_types
        .get(binding)
        .map_or(FlowNullability::Unknown, |ty| type_nullability(db, *ty))
}

struct NullabilityCtx<'a, 'db> {
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    body: &'a Body<'db>,
    scopes: &'a BodyScopes<'db>,
    infer: &'a InferenceResult<'db>,
    null_branch_tested: &'a FxHashSet<ExprId<'db>>,
    lambda_summaries: &'a FxHashMap<*const Cfg<'db>, LambdaSummary>,
}

impl<'db> NullabilityCtx<'_, 'db> {
    fn type_nullability(&self, ty: Type<'db>) -> FlowNullability {
        type_nullability(self.db, ty)
    }

    fn binding_nullability(&self, binding: BindingId<'db>) -> FlowNullability {
        binding_nullability(self.db, self.infer, binding)
    }

    fn resolve_local(&self, mut expr: ExprId<'db>) -> Option<BindingId<'db>> {
        loop {
            match &self.body.exprs[expr] {
                Expr::Annotated { expr: inner, .. } => expr = *inner,
                Expr::LocalRef(b) => return Some(*b),
                Expr::Path(path) => {
                    if let Some(def) = self.infer.path_resolutions.get(expr) {
                        return match def.kind {
                            DefKind::Local {
                                body_owner,
                                binding,
                            } if body_owner == self.func => Some(binding),
                            _ => None,
                        };
                    }
                    if path.segments.len() == 1 {
                        return self.scopes.local_named(expr, &path.segments[0]);
                    }
                    return None;
                }
                _ => return None,
            }
        }
    }

    /// Iteratively evaluate expression nullability, walking Elvis (`?:`)
    /// fallback chains without recursion (`REQ-9889`).
    fn expr_nullability(
        &self,
        mut expr: ExprId<'db>,
        state: &[FlowNullability],
        cfg: &Cfg<'db>,
    ) -> FlowNullability {
        loop {
            expr = unannotated(self.body, expr);
            match &self.body.exprs[expr] {
                Expr::Literal(lit) => {
                    return match lit.kind {
                        LiteralKind::Null => FlowNullability::AlwaysNull,
                        _ => FlowNullability::NotNull,
                    };
                }
                Expr::New { .. }
                | Expr::NewAnonymous { .. }
                | Expr::ArrayNew { .. }
                | Expr::ArrayInit { .. }
                | Expr::This { .. }
                | Expr::Super { .. }
                | Expr::Lambda { .. }
                | Expr::MethodRef { .. }
                | Expr::ClassLiteral(_)
                | Expr::ClassRef(_)
                | Expr::StringConcat(_)
                | Expr::NotNullAssert(_) => return FlowNullability::NotNull,
                Expr::LocalRef(_) | Expr::Path(_) => {
                    // Return `state[i]` directly — including `Bottom` — so
                    // `transfer` stays strictly monotone over the lattice.
                    if let Some(binding) = self.resolve_local(expr)
                        && let Some(i) = cfg.local_idx(binding)
                    {
                        return state[i];
                    }
                    return self
                        .infer
                        .expr_types
                        .get(expr)
                        .map_or(FlowNullability::Unknown, |ty| self.type_nullability(ty));
                }
                Expr::Elvis { fallback, .. } => {
                    if let Some(ty) = self.infer.expr_types.get(expr)
                        && self.type_nullability(ty) == FlowNullability::NotNull
                    {
                        return FlowNullability::NotNull;
                    }
                    expr = *fallback;
                }
                _ => {
                    return self
                        .infer
                        .expr_types
                        .get(expr)
                        .map_or(FlowNullability::Unknown, |ty| self.type_nullability(ty));
                }
            }
        }
    }

    fn write_nullability(
        &self,
        binding: BindingId<'db>,
        write_expr: ExprId<'db>,
        state: &[FlowNullability],
        cfg: &Cfg<'db>,
    ) -> FlowNullability {
        match &self.body.exprs[write_expr] {
            Expr::Assign { value, .. } => self.expr_nullability(*value, state, cfg),
            Expr::CompoundAssign { .. }
            | Expr::PreIncrement { .. }
            | Expr::PreDecrement { .. }
            | Expr::PostIncrement { .. }
            | Expr::PostDecrement { .. } => self
                .infer
                .expr_types
                .get(write_expr)
                .map_or(FlowNullability::NotNull, |ty| self.type_nullability(ty)),
            Expr::TypeCheck { .. } | Expr::Try { .. } => FlowNullability::NotNull,
            _ => {
                let rhs = self.expr_nullability(write_expr, state, cfg);
                match rhs {
                    FlowNullability::Bottom => FlowNullability::Bottom,
                    FlowNullability::Unknown => rhs.join(self.binding_nullability(binding)),
                    _ => rhs,
                }
            }
        }
    }

    fn step(&self, op: &CfgOp<'db>, state: &mut [FlowNullability], cfg: &Cfg<'db>) {
        match op {
            CfgOp::Declare(b) | CfgOp::Unassign(b) => {
                if let Some(i) = cfg.local_idx(*b) {
                    state[i] = FlowNullability::Bottom;
                }
            }
            CfgOp::Write(b, write_expr) => {
                if let Some(i) = cfg.local_idx(*b) {
                    state[i] = self.write_nullability(*b, *write_expr, state, cfg);
                }
            }
            CfgOp::Expr(expr_id) => {
                if let Expr::NotNullAssert(inner) = &self.body.exprs[*expr_id]
                    && let Some(b) = self.resolve_local(*inner)
                    && let Some(i) = cfg.local_idx(b)
                {
                    state[i] = FlowNullability::NotNull;
                }
            }
            CfgOp::Vacuous => {
                state.fill(FlowNullability::Bottom);
            }
            CfgOp::Nested(index) => {
                let Some(nested) = cfg.nested.get(*index as usize) else {
                    return;
                };
                let summary = self
                    .lambda_summaries
                    .get(&std::ptr::from_ref(&nested.graph));
                if nested.called_in_place {
                    let analysis = NullabilityAnalysis {
                        ctx: self,
                        seed: Some(state.to_vec()),
                    };
                    let solved = solve(&analysis, &nested.graph);
                    let normal_preds = nested.graph.normal_exits(&solved.traversal.reachable);
                    if !normal_preds.is_empty() {
                        let mut merged = vec![FlowNullability::Bottom; state.len()];
                        for pred in normal_preds {
                            let exit = &solved.block_exit[pred].normal;
                            for (dst, &src) in merged.iter_mut().zip(exit.iter()) {
                                *dst = dst.join(src);
                            }
                        }
                        for (i, &val) in merged.iter().enumerate() {
                            if summary.is_none_or(|s| !s.declared.contains(i))
                                && val != FlowNullability::Bottom
                            {
                                state[i] = val;
                            }
                        }
                    }
                } else if let Some(summary) = summary {
                    // A non-in-place lambda may run later or synchronously via
                    // an uncontracted helper; conservatively widen any enclosing
                    // local it writes to its declared nullability.
                    for &(i, declared_nullability) in summary.written_captures.iter() {
                        if let Some(slot) = state.get_mut(i) {
                            *slot = slot.join(declared_nullability);
                        }
                    }
                }
            }
            CfgOp::NestedExit(index, source) => {
                let Some(nested) = cfg.nested.get(*index as usize) else {
                    return;
                };
                let graph = &nested.graph;
                let analysis = NullabilityAnalysis {
                    ctx: self,
                    seed: Some(state.to_vec()),
                };
                let solved = solve(&analysis, graph);
                let summary = self.lambda_summaries.get(&std::ptr::from_ref(graph));
                let mut merged: Option<Vec<FlowNullability>> = None;
                for &(jump, block) in &graph.nonlocal_exits {
                    if jump == *source
                        && solved.traversal.is_reachable(block)
                        && let Some(exit) = solved.block_exit.get(block)
                    {
                        match &mut merged {
                            Some(acc) => {
                                for (dst, &src) in acc.iter_mut().zip(exit.normal.iter()) {
                                    *dst = dst.join(src);
                                }
                            }
                            None => merged = Some(exit.normal.clone()),
                        }
                    }
                }
                if let Some(merged) = merged {
                    for (i, &val) in merged.iter().enumerate() {
                        if summary.is_none_or(|s| !s.declared.contains(i))
                            && val != FlowNullability::Bottom
                        {
                            state[i] = val;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn refine_branch(
        &self,
        condition: ExprId<'db>,
        is_then: bool,
        state: &mut [FlowNullability],
        cfg: &Cfg<'db>,
    ) {
        let expr = unannotated(self.body, condition);
        match &self.body.exprs[expr] {
            Expr::BinaryOp { lhs, rhs, op }
                if matches!(
                    op,
                    BinaryOp::Eq | BinaryOp::Ne | BinaryOp::RefEq | BinaryOp::RefNe
                ) =>
            {
                let target = if self.is_null_literal(*lhs) {
                    self.resolve_local(*rhs)
                } else if self.is_null_literal(*rhs) {
                    self.resolve_local(*lhs)
                } else {
                    None
                };
                if let Some(binding) = target
                    && let Some(i) = cfg.local_idx(binding)
                {
                    let equals_null = matches!(op, BinaryOp::Eq | BinaryOp::RefEq);
                    let null_on_edge = if is_then { equals_null } else { !equals_null };
                    state[i] = if null_on_edge {
                        FlowNullability::AlwaysNull
                    } else {
                        FlowNullability::NotNull
                    };
                }
            }
            Expr::TypeCheck {
                expr: inner,
                target_type,
                negated,
                ..
            } => {
                if !type_ref_is_nullable(target_type)
                    && let Some(binding) = self.resolve_local(*inner)
                    && let Some(i) = cfg.local_idx(binding)
                {
                    let proves_type = if *negated { !is_then } else { is_then };
                    if proves_type {
                        state[i] = FlowNullability::NotNull;
                    }
                }
            }
            _ => {
                if self.null_branch_tested.contains(&expr)
                    && let Some(binding) = self.resolve_local(expr)
                    && let Some(i) = cfg.local_idx(binding)
                {
                    state[i] = if is_then {
                        FlowNullability::NotNull
                    } else {
                        FlowNullability::AlwaysNull
                    };
                }
            }
        }
    }

    fn is_null_literal(&self, expr: ExprId<'db>) -> bool {
        let expr = unannotated(self.body, expr);
        matches!(
            &self.body.exprs[expr],
            Expr::Literal(lit) if lit.kind == LiteralKind::Null
        )
    }
}

#[derive(Clone, PartialEq, Eq)]
struct NullabilityState {
    normal: Vec<FlowNullability>,
    /// Joined intermediate states across every operation of a block that has
    /// an exception handler (`block.exception.is_some()`), so a mid-block
    /// write followed by a throwing operation and a later overwrite still
    /// propagates to the handler. Always `None` on block entry and outside
    /// `try` blocks.
    exception: Option<Vec<FlowNullability>>,
}

struct NullabilityAnalysis<'a, 'db> {
    ctx: &'a NullabilityCtx<'a, 'db>,
    seed: Option<Vec<FlowNullability>>,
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
        NullabilityState {
            normal,
            exception: None,
        }
    }

    fn bottom(&self, cfg: &Cfg<'db>) -> NullabilityState {
        NullabilityState {
            normal: vec![FlowNullability::Bottom; cfg.num_locals()],
            exception: None,
        }
    }

    fn merge(&self, a: &NullabilityState, b: &NullabilityState) -> NullabilityState {
        NullabilityState {
            normal: a
                .normal
                .iter()
                .zip(b.normal.iter())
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
                for (dst, &src) in state.normal.iter_mut().zip(exc.iter()) {
                    *dst = dst.join(src);
                }
            }
            return;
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
    }

    fn transfer(
        &self,
        block: &BasicBlock<'db>,
        state: &mut NullabilityState,
        _handler: Option<&NullabilityState>,
        cfg: &Cfg<'db>,
    ) {
        state.exception = None;
        if block.exception.is_some() && !block.ops.is_empty() {
            let mut exc = state.normal.clone();
            for op in &block.ops {
                self.ctx.step(op, &mut state.normal, cfg);
                for (dst, &src) in exc.iter_mut().zip(state.normal.iter()) {
                    *dst = dst.join(src);
                }
            }
            state.exception = Some(exc);
        } else {
            for op in &block.ops {
                self.ctx.step(op, &mut state.normal, cfg);
            }
        }
    }
}

fn type_ref_is_nullable(mut ty: &TypeRef) -> bool {
    loop {
        match ty {
            TypeRef::Named { nullable, .. }
            | TypeRef::Array { nullable, .. }
            | TypeRef::Function { nullable, .. } => return *nullable == Nullability::Nullable,
            TypeRef::TypeVariable { .. } => return true,
            TypeRef::Annotated { inner, .. } => ty = inner,
            _ => return false,
        }
    }
}

fn collect_null_branch_tested<'db>(body: &Body<'db>) -> FxHashSet<ExprId<'db>> {
    let mut tested = FxHashSet::default();
    for (_, expr) in body.exprs.iter() {
        match expr {
            Expr::SafeCall { receiver, .. } => {
                tested.insert(unannotated(body, *receiver));
            }
            Expr::Elvis { expr: inner, .. } => {
                tested.insert(unannotated(body, *inner));
            }
            _ => {}
        }
    }
    tested
}
