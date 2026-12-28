// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Nullability flow analysis for Java and Kotlin bodies.
//!
//! Tracks whether each local variable can hold `null` at each use site across
//! branches, null checks (`== null`, `!= null`), type checks (`instanceof`,
//! `is`, `!is`), safe calls (`?.`), elvis expressions (`?:`), `!!` assertions,
//! loops, `try`/`finally`, lambdas, in-place callbacks, and `vlie-infer`
//! smart-cast narrowings.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_def::TypeRef;
use vlie_hir::{
    BinaryOp, BindingId, Body, BodyScopes, DefKind, Expr, ExprId, FunctionLoc, InferenceResult,
    LiteralKind,
};
use vlie_salsa::Db;
use vlie_types::{Nullability, Type, TypeKind};

use crate::cfg::{BasicBlock, BasicBlockId, Cfg, CfgOp, Terminator};
use crate::dataflow::{Analysis, Direction, solve};
use crate::definite_assignment::{declared_in, graphs_with_lambdas};
use crate::flow_body::FlowBody;
use crate::single_write::{normal_exit_predecessors, single_write_analysis};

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
            (a, b) if a == b => a,
            (NotNull, Unknown) | (Unknown, NotNull) => Unknown,
            (Nullable, _) | (_, Nullable) => Nullable,
            (AlwaysNull, NotNull | Unknown) | (NotNull | Unknown, AlwaysNull) => Nullable,
            _ => Nullable,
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
    let Some(flow_body) = FlowBody::prepare(db, func) else {
        return Arc::default();
    };
    let graph = flow_body.graph();
    let bwsm = flow_body.bwsm();
    let infer = flow_body.infer();
    let scopes = flow_body.scopes();
    let single_write = single_write_analysis(db, func);

    let null_branch_tested = collect_null_branch_tested(&bwsm.body);
    let mut result = NullabilityFlowResult::default();

    let ctx = NullabilityCtx {
        db,
        body: &bwsm.body,
        scopes,
        infer,
        null_branch_tested: &null_branch_tested,
    };

    let mut worklist: Vec<(&Cfg<'db>, Option<Vec<FlowNullability>>)> = vec![(&graph, None)];
    while let Some((cfg, seed)) = worklist.pop() {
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
                        let nested = &cfg.nested[*idx as usize];
                        let mut lambda_seed = state.clone();
                        if !nested.called_in_place {
                            for (i, binding) in nested.graph.locals.iter().enumerate() {
                                if !single_write.single_write_locals.contains(binding) {
                                    lambda_seed[i] = ctx.binding_nullability(*binding);
                                }
                            }
                        }
                        worklist.push((&nested.graph, Some(lambda_seed)));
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

struct NullabilityCtx<'a, 'db> {
    db: &'db dyn Db,
    body: &'a Body<'db>,
    scopes: &'a BodyScopes<'db>,
    infer: &'a InferenceResult<'db>,
    null_branch_tested: &'a FxHashSet<ExprId<'db>>,
}

impl<'db> NullabilityCtx<'_, 'db> {
    fn type_nullability(&self, ty: Type<'db>) -> FlowNullability {
        match ty.kind(self.db) {
            TypeKind::Error => FlowNullability::Unknown,
            TypeKind::Never if ty.nullability(self.db) == Nullability::Nullable => {
                FlowNullability::AlwaysNull
            }
            TypeKind::Primitive(_) | TypeKind::Unit => FlowNullability::NotNull,
            _ => match ty.nullability(self.db) {
                Nullability::NotNull => FlowNullability::NotNull,
                Nullability::Nullable => FlowNullability::Nullable,
                Nullability::Unknown => FlowNullability::Unknown,
            },
        }
    }

    fn binding_nullability(&self, binding: BindingId<'db>) -> FlowNullability {
        self.infer
            .binding_types
            .get(binding)
            .map_or(FlowNullability::Unknown, |ty| self.type_nullability(*ty))
    }

    fn resolve_local(&self, mut expr: ExprId<'db>) -> Option<BindingId<'db>> {
        loop {
            match &self.body.exprs[expr] {
                Expr::Annotated { expr: inner, .. } => expr = *inner,
                Expr::LocalRef(b) => return Some(*b),
                Expr::Path(path) => {
                    if let Some(def) = self.infer.path_resolutions.get(expr) {
                        return match def.kind {
                            DefKind::Local { binding, .. } => Some(binding),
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
            while let Expr::Annotated { expr: inner, .. } = &self.body.exprs[expr] {
                expr = *inner;
            }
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
                    if let Some(binding) = self.resolve_local(expr)
                        && let Some(i) = cfg.local_idx(binding)
                        && state[i] != FlowNullability::Bottom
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
                if rhs == FlowNullability::Unknown {
                    self.binding_nullability(binding)
                } else {
                    rhs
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
                let nested = &cfg.nested[*index as usize];
                if nested.called_in_place {
                    let analysis = NullabilityAnalysis {
                        ctx: self,
                        seed: Some(state.to_vec()),
                    };
                    let solved = solve(&analysis, &nested.graph);
                    let normal_preds = normal_exit_predecessors(&nested.graph, &solved.traversal);
                    if !normal_preds.is_empty() {
                        let inside = declared_in(&nested.graph);
                        let mut merged = vec![FlowNullability::Bottom; state.len()];
                        for pred in normal_preds {
                            let exit = &solved.block_exit[pred];
                            for (dst, &src) in merged.iter_mut().zip(exit.iter()) {
                                *dst = dst.join(src);
                            }
                        }
                        for (i, binding) in cfg.locals.iter().enumerate() {
                            if !inside.contains(binding) && merged[i] != FlowNullability::Bottom {
                                state[i] = merged[i];
                            }
                        }
                    }
                } else {
                    // A non-in-place lambda may run later or synchronously via
                    // an uncontracted helper; conservatively widen any enclosing
                    // local it writes to its declared nullability.
                    let inside = declared_in(&nested.graph);
                    for sub in graphs_with_lambdas(&nested.graph) {
                        for (_, block) in sub.blocks.iter() {
                            for nested_op in &block.ops {
                                if let CfgOp::Write(b, _) = nested_op
                                    && !inside.contains(b)
                                    && let Some(i) = cfg.local_idx(*b)
                                {
                                    state[i] = state[i].join(self.binding_nullability(*b));
                                }
                            }
                        }
                    }
                }
            }
            CfgOp::NestedLoopExit(index, source) => {
                let graph = &cfg.nested[*index as usize].graph;
                let analysis = NullabilityAnalysis {
                    ctx: self,
                    seed: Some(state.to_vec()),
                };
                let solved = solve(&analysis, graph);
                let inside = declared_in(graph);
                let mut merged: Option<Vec<FlowNullability>> = None;
                for &(jump, block) in &graph.nonlocal_loop_exits {
                    if jump == *source
                        && solved.traversal.is_reachable(block)
                        && let Some(exit) = solved.block_exit.get(block)
                    {
                        match &mut merged {
                            Some(acc) => {
                                for (dst, &src) in acc.iter_mut().zip(exit.iter()) {
                                    *dst = dst.join(src);
                                }
                            }
                            None => merged = Some(exit.clone()),
                        }
                    }
                }
                if let Some(merged) = merged {
                    for (i, binding) in cfg.locals.iter().enumerate() {
                        if !inside.contains(binding) && merged[i] != FlowNullability::Bottom {
                            state[i] = merged[i];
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
        let mut expr = condition;
        while let Expr::Annotated { expr: inner, .. } = &self.body.exprs[expr] {
            expr = *inner;
        }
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

    fn is_null_literal(&self, mut expr: ExprId<'db>) -> bool {
        while let Expr::Annotated { expr: inner, .. } = &self.body.exprs[expr] {
            expr = *inner;
        }
        matches!(
            &self.body.exprs[expr],
            Expr::Literal(lit) if lit.kind == LiteralKind::Null
        )
    }
}

struct NullabilityAnalysis<'a, 'db> {
    ctx: &'a NullabilityCtx<'a, 'db>,
    seed: Option<Vec<FlowNullability>>,
}

impl<'db> Analysis<'db> for NullabilityAnalysis<'_, 'db> {
    type State = Vec<FlowNullability>;
    const DIRECTION: Direction = Direction::Forward;

    fn initial_state(&self, cfg: &Cfg<'db>) -> Vec<FlowNullability> {
        let mut state = self
            .seed
            .clone()
            .unwrap_or_else(|| vec![FlowNullability::Bottom; cfg.num_locals()]);
        for &p in cfg.params.iter() {
            state[p] = self.ctx.binding_nullability(cfg.locals[p]);
        }
        state
    }

    fn bottom(&self, cfg: &Cfg<'db>) -> Vec<FlowNullability> {
        vec![FlowNullability::Bottom; cfg.num_locals()]
    }

    fn merge(&self, a: &Vec<FlowNullability>, b: &Vec<FlowNullability>) -> Vec<FlowNullability> {
        a.iter().zip(b.iter()).map(|(x, y)| x.join(*y)).collect()
    }

    fn has_edge_transfer(&self) -> bool {
        true
    }

    fn edge_transfer(
        &self,
        from: BasicBlockId<'db>,
        to: BasicBlockId<'db>,
        state: &mut Vec<FlowNullability>,
        cfg: &Cfg<'db>,
    ) {
        if let Terminator::Branch {
            condition,
            then_block,
            else_block,
        } = cfg.blocks[from].terminator
            && then_block != else_block
        {
            if to == then_block {
                self.ctx.refine_branch(condition, true, state, cfg);
            } else if to == else_block {
                self.ctx.refine_branch(condition, false, state, cfg);
            }
        }
    }

    fn transfer(
        &self,
        block: &BasicBlock<'db>,
        state: &mut Vec<FlowNullability>,
        _handler: Option<&Vec<FlowNullability>>,
        cfg: &Cfg<'db>,
    ) {
        for op in &block.ops {
            self.ctx.step(op, state, cfg);
        }
    }
}

fn type_ref_is_nullable(mut ty: &TypeRef) -> bool {
    loop {
        match ty {
            TypeRef::Named { nullable, .. }
            | TypeRef::Array { nullable, .. }
            | TypeRef::Function { nullable, .. } => return *nullable == Nullability::Nullable,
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
                tested.insert(*receiver);
            }
            Expr::Elvis { expr: inner, .. } => {
                tested.insert(*inner);
            }
            _ => {}
        }
    }
    tested
}
