// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Expression nullability evaluation, value-slot planning, transfer operations,
//! and branch refinement for [`super::nullability_flow`].

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{
    BinaryOp, BindingId, Body, BodyScopes, DefKind, Expr, ExprId, FunctionLoc, InferenceResult,
    LiteralKind, Pat, PatId, Stmt, TypeRefSource,
};
use vlie_item_tree::TypeRef;
use vlie_salsa::Db;
use vlie_type_model::{Nullability, Type, TypeKind};

use super::{CfgPlan, FlowNullability, LambdaSummary, NullabilityAnalysis, NullabilityState};
use crate::flow::unannotated;
use vlie_cfg_model::cfg::{Cfg, CfgOp};
use vlie_cfg_model::dataflow::solve;

/// Classify a resolved type's static nullability, accounting for Kotlin
/// type-parameter upper bounds via [`vlie_inference_bodies::holds_null`].
pub(super) fn type_nullability<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    is_kotlin: bool,
    ty: Type<'db>,
) -> FlowNullability {
    match ty.kind(db) {
        TypeKind::Error => FlowNullability::Unknown,
        TypeKind::Never if ty.nullability(db) == Nullability::Nullable => {
            FlowNullability::AlwaysNull
        }
        TypeKind::Primitive(_) | TypeKind::Unit => FlowNullability::NotNull,
        _ => match ty.nullability(db) {
            Nullability::Nullable => FlowNullability::Nullable,
            Nullability::Unknown => FlowNullability::Unknown,
            Nullability::NotNull => {
                if is_kotlin && vlie_inference_bodies::holds_null(db, view, ty) {
                    FlowNullability::Nullable
                } else if !is_kotlin && matches!(ty.kind(db), TypeKind::TypeParam { .. }) {
                    FlowNullability::Unknown
                } else {
                    FlowNullability::NotNull
                }
            }
        },
    }
}

pub(super) fn binding_nullability<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    is_kotlin: bool,
    infer: &InferenceResult<'db>,
    binding: BindingId<'db>,
) -> FlowNullability {
    infer
        .binding_types
        .get(binding)
        .map_or(FlowNullability::Unknown, |ty| {
            type_nullability(db, view, is_kotlin, *ty)
        })
}

pub(super) fn push_unique(vec: &mut Vec<usize>, slot: usize) {
    if !vec.contains(&slot) {
        vec.push(slot);
    }
}

/// Body-wide value-slot plan for expressions whose values flow across CFG edges.
pub(super) struct ValuePlan<'db> {
    pub(super) num_slots: usize,
    pub(super) expr_slots: FxHashMap<ExprId<'db>, usize>,
    pub(super) op_writes: FxHashMap<ExprId<'db>, Vec<usize>>,
    pub(super) unit_or_bool_writes: FxHashMap<ExprId<'db>, Vec<usize>>,
    pub(super) null_branch_slots: FxHashMap<ExprId<'db>, Vec<usize>>,
    pub(super) catch_writes: FxHashSet<(BindingId<'db>, ExprId<'db>)>,
    pub(super) match_pat_writes: FxHashSet<(BindingId<'db>, ExprId<'db>)>,
}

fn is_control_valued(expr: &Expr<'_>, is_kotlin: bool) -> bool {
    match expr {
        Expr::Elvis { .. }
        | Expr::SafeCall { .. }
        | Expr::If {
            else_branch: Some(_),
            ..
        }
        | Expr::Block { .. }
        | Expr::Try { .. }
        | Expr::Synchronized { .. } => true,
        Expr::Match { is_expression, .. } => is_kotlin || *is_expression,
        _ => false,
    }
}

fn collect_pat_bindings<'db>(body: &Body<'db>, root: PatId<'db>, out: &mut Vec<BindingId<'db>>) {
    let mut stack = vec![root];
    while let Some(pat) = stack.pop() {
        match &body.pats[pat] {
            Pat::Bind {
                binding, subpat, ..
            } => {
                out.push(*binding);
                stack.extend(*subpat);
            }
            Pat::Or(parts) | Pat::Destructure { fields: parts, .. } => {
                stack.extend(parts.iter().copied());
            }
            _ => {}
        }
    }
}

fn collect_switch_yields<'db>(body: &Body<'db>, root: ExprId<'db>, out: &mut Vec<ExprId<'db>>) {
    let mut stack = vec![root];
    while let Some(expr_id) = stack.pop() {
        match &body.exprs[expr_id] {
            Expr::Yield { .. } => out.push(expr_id),
            // Nested switches and lambdas own their own `yield` targets.
            Expr::Match { .. } | Expr::Lambda { .. } => {}
            Expr::Block { stmts, tail, .. } => {
                stack.extend(*tail);
                for &stmt in stmts.iter() {
                    match body.stmts[stmt] {
                        Stmt::Expr(e) => stack.push(e),
                        Stmt::Let {
                            initializer,
                            delegate,
                            ..
                        } => stack.extend(initializer.or(delegate)),
                    }
                }
            }
            Expr::If {
                then_branch,
                else_branch,
                ..
            } => {
                stack.push(*then_branch);
                stack.extend(*else_branch);
            }
            Expr::Loop { body: b, step, .. } => {
                stack.push(*b);
                stack.extend(*step);
            }
            Expr::Try {
                body: b,
                catches,
                finally,
                ..
            } => {
                stack.push(*b);
                stack.extend(catches.iter().map(|c| c.body));
                stack.extend(*finally);
            }
            Expr::Synchronized { body: b, .. } | Expr::Annotated { expr: b, .. } => stack.push(*b),
            _ => {}
        }
    }
}

/// Iteratively plan value slots for all control-flow expressions whose results
/// feed a `Write` or a `NullBranch` (`Elvis`/`SafeCall`) test (`REQ-9889`).
pub(super) fn build_value_plan<'db>(body: &Body<'db>, is_kotlin: bool) -> ValuePlan<'db> {
    let mut num_slots = 0usize;
    let mut expr_slots: FxHashMap<ExprId<'db>, usize> = FxHashMap::default();
    let mut op_writes: FxHashMap<ExprId<'db>, Vec<usize>> = FxHashMap::default();
    let mut unit_or_bool_writes: FxHashMap<ExprId<'db>, Vec<usize>> = FxHashMap::default();
    let mut null_branch_slots: FxHashMap<ExprId<'db>, Vec<usize>> = FxHashMap::default();
    let mut catch_writes = FxHashSet::default();
    let mut match_pat_writes = FxHashSet::default();
    let mut pending: Vec<(ExprId<'db>, usize)> = Vec::new();

    let mut register_root = |raw: ExprId<'db>| {
        let expr = unannotated(body, raw);
        if is_control_valued(&body.exprs[expr], is_kotlin) && !expr_slots.contains_key(&expr) {
            let slot = num_slots;
            num_slots += 1;
            expr_slots.insert(expr, slot);
            pending.push((expr, slot));
        }
    };

    for (_, stmt) in body.stmts.iter() {
        if let Stmt::Let {
            initializer,
            delegate,
            ..
        } = stmt
            && let Some(val) = initializer.or(*delegate)
        {
            register_root(val);
        }
    }

    let mut pat_bindings = Vec::new();
    for (_, expr) in body.exprs.iter() {
        match expr {
            Expr::Assign { value, .. } | Expr::Yield { value } => register_root(*value),
            Expr::Elvis { expr: lhs, .. } => register_root(*lhs),
            Expr::SafeCall { receiver, .. } => register_root(*receiver),
            Expr::Try { catches, .. } => {
                for clause in catches.iter() {
                    catch_writes.insert((clause.binding, clause.body));
                }
            }
            Expr::Match { arms, .. } => {
                for arm in arms.iter() {
                    pat_bindings.clear();
                    collect_pat_bindings(body, arm.pat, &mut pat_bindings);
                    for &binding in &pat_bindings {
                        match_pat_writes.insert((binding, arm.body));
                    }
                }
            }
            _ => {}
        }
    }

    let mut yields = Vec::new();
    while let Some((raw, slot)) = pending.pop() {
        let expr = unannotated(body, raw);
        match &body.exprs[expr] {
            Expr::Block {
                tail: Some(tail), ..
            } => pending.push((*tail, slot)),
            Expr::Block { tail: None, .. }
            | Expr::Loop { .. }
            | Expr::Assert { .. }
            | Expr::If {
                else_branch: None, ..
            }
            | Expr::BinaryOp {
                op: BinaryOp::And | BinaryOp::Or,
                ..
            } => push_unique(unit_or_bool_writes.entry(expr).or_default(), slot),
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => {
                pending.push((*then_branch, slot));
                pending.push((*else_branch, slot));
            }
            Expr::Elvis { fallback, .. } => {
                push_unique(null_branch_slots.entry(expr).or_default(), slot);
                pending.push((*fallback, slot));
            }
            Expr::SafeCall { call, .. } => {
                push_unique(null_branch_slots.entry(expr).or_default(), slot);
                pending.push((*call, slot));
            }
            Expr::Try {
                body: try_body,
                catches,
                ..
            } => {
                pending.push((*try_body, slot));
                pending.extend(catches.iter().map(|c| (c.body, slot)));
            }
            Expr::Synchronized {
                body: sync_body, ..
            } => pending.push((*sync_body, slot)),
            Expr::Match { arms, .. } => {
                for arm in arms.iter() {
                    if is_kotlin
                        || !matches!(body.exprs[unannotated(body, arm.body)], Expr::Block { .. })
                    {
                        pending.push((arm.body, slot));
                    } else {
                        yields.clear();
                        collect_switch_yields(body, arm.body, &mut yields);
                        for &yield_expr in &yields {
                            push_unique(op_writes.entry(yield_expr).or_default(), slot);
                        }
                    }
                }
            }
            Expr::Return { .. } | Expr::Throw(_) | Expr::Break { .. } | Expr::Continue { .. } => {}
            _ => push_unique(op_writes.entry(expr).or_default(), slot),
        }
    }

    ValuePlan {
        num_slots,
        expr_slots,
        op_writes,
        unit_or_bool_writes,
        null_branch_slots,
        catch_writes,
        match_pat_writes,
    }
}

pub(super) struct NullabilityCtx<'a, 'db> {
    pub(super) db: &'db dyn Db,
    pub(super) func: FunctionLoc<'db>,
    pub(super) view: ClassViewKey<'db>,
    pub(super) is_kotlin: bool,
    pub(super) body: &'a Body<'db>,
    pub(super) scopes: &'a BodyScopes<'db>,
    pub(super) infer: &'a InferenceResult<'db>,
    pub(super) value_plan: &'a ValuePlan<'db>,
    pub(super) cfg_plans: &'a FxHashMap<*const Cfg<'db>, CfgPlan<'db>>,
    pub(super) lambda_summaries: &'a FxHashMap<*const Cfg<'db>, LambdaSummary>,
}

impl<'db> NullabilityCtx<'_, 'db> {
    pub(super) fn cfg_plan(&self, cfg: &Cfg<'db>) -> Option<&CfgPlan<'db>> {
        self.cfg_plans.get(&std::ptr::from_ref(cfg))
    }

    pub(super) fn type_nullability(&self, ty: Type<'db>) -> FlowNullability {
        type_nullability(self.db, self.view, self.is_kotlin, ty)
    }

    pub(super) fn binding_nullability(&self, binding: BindingId<'db>) -> FlowNullability {
        binding_nullability(self.db, self.view, self.is_kotlin, self.infer, binding)
    }

    pub(super) fn resolve_local(&self, mut expr: ExprId<'db>) -> Option<BindingId<'db>> {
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

    /// Evaluate `expr` in `state`, reading slotted control-flow expression
    /// values from `state.values` and leaf expressions directly.
    pub(super) fn eval_expr_in_state(
        &self,
        mut expr: ExprId<'db>,
        state: &NullabilityState,
        cfg: &Cfg<'db>,
    ) -> FlowNullability {
        loop {
            expr = unannotated(self.body, expr);
            if let Some(&slot) = self.value_plan.expr_slots.get(&expr) {
                return state.values[slot];
            }
            match &self.body.exprs[expr] {
                Expr::Yield { value } => expr = *value,
                Expr::Assign { value, .. } if !self.is_kotlin => expr = *value,
                Expr::Assign { .. } if self.is_kotlin => return FlowNullability::NotNull,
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
                    // Return `state.normal[i]` directly — including `Bottom` —
                    // so `transfer` stays strictly monotone over the lattice.
                    if let Some(binding) = self.resolve_local(expr)
                        && let Some(i) = cfg.local_idx(binding)
                    {
                        return state.normal[i];
                    }
                    return self
                        .infer
                        .expr_types
                        .get(expr)
                        .map_or(FlowNullability::Unknown, |ty| self.type_nullability(ty));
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

    fn record_op_value(&self, expr: ExprId<'db>, state: &mut NullabilityState, cfg: &Cfg<'db>) {
        let unwrapped = unannotated(self.body, expr);
        if let Some(slots) = self.value_plan.op_writes.get(&unwrapped) {
            let val = self.eval_expr_in_state(unwrapped, state, cfg);
            for &slot in slots {
                state.values[slot] = val;
            }
        }
    }

    fn write_nullability(
        &self,
        binding: BindingId<'db>,
        write_expr: ExprId<'db>,
        state: &NullabilityState,
        cfg: &Cfg<'db>,
    ) -> FlowNullability {
        if self
            .value_plan
            .catch_writes
            .contains(&(binding, write_expr))
        {
            return FlowNullability::NotNull;
        }
        if self
            .value_plan
            .match_pat_writes
            .contains(&(binding, write_expr))
        {
            return self.binding_nullability(binding);
        }
        let unwrapped = unannotated(self.body, write_expr);
        match &self.body.exprs[unwrapped] {
            Expr::Assign { value, .. } => self.eval_expr_in_state(*value, state, cfg),
            Expr::CompoundAssign { .. }
            | Expr::PreIncrement { .. }
            | Expr::PreDecrement { .. }
            | Expr::PostIncrement { .. }
            | Expr::PostDecrement { .. } => self
                .infer
                .expr_types
                .get(unwrapped)
                .map_or(FlowNullability::NotNull, |ty| self.type_nullability(ty)),
            Expr::TypeCheck { .. } => FlowNullability::NotNull,
            _ => {
                let rhs = self.eval_expr_in_state(unwrapped, state, cfg);
                match rhs {
                    FlowNullability::Bottom => FlowNullability::Bottom,
                    FlowNullability::Unknown => rhs.join(self.binding_nullability(binding)),
                    _ => rhs,
                }
            }
        }
    }

    pub(super) fn step(&self, op: &CfgOp<'db>, state: &mut NullabilityState, cfg: &Cfg<'db>) {
        if state.unreachable {
            return;
        }
        match op {
            CfgOp::Declare(b) | CfgOp::Unassign(b) => {
                if let Some(i) = cfg.local_idx(*b) {
                    state.normal[i] = FlowNullability::Bottom;
                }
            }
            CfgOp::Write(b, write_expr) => {
                if let Some(i) = cfg.local_idx(*b) {
                    state.normal[i] = self.write_nullability(*b, *write_expr, state, cfg);
                }
                self.record_op_value(*write_expr, state, cfg);
            }
            CfgOp::Read(_, read_expr) => {
                if matches!(
                    self.body.exprs[unannotated(self.body, *read_expr)],
                    Expr::LocalRef(_) | Expr::Path(_)
                ) {
                    self.record_op_value(*read_expr, state, cfg);
                }
            }
            CfgOp::Store(expr_id) => self.record_op_value(*expr_id, state, cfg),
            CfgOp::Expr(expr_id) => {
                if let Expr::NotNullAssert(inner) = &self.body.exprs[*expr_id]
                    && let Some(b) = self.resolve_local(*inner)
                    && let Some(i) = cfg.local_idx(b)
                {
                    state.normal[i] = FlowNullability::NotNull;
                }
                self.record_op_value(*expr_id, state, cfg);
            }
            CfgOp::Vacuous => state.make_unreachable(),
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
                        seed: Some(state.normal.clone()),
                    };
                    let solved = solve(&analysis, &nested.graph);
                    let normal_preds = nested.graph.normal_exits(&solved.traversal.reachable);
                    if !normal_preds.is_empty() {
                        let mut merged = vec![FlowNullability::Bottom; state.normal.len()];
                        let mut any_reachable = false;
                        for pred in normal_preds {
                            let exit = &solved.block_exit[pred];
                            if exit.unreachable {
                                continue;
                            }
                            any_reachable = true;
                            for (dst, &src) in merged.iter_mut().zip(exit.normal.iter()) {
                                *dst = dst.join(src);
                            }
                        }
                        if any_reachable {
                            for (i, &val) in merged.iter().enumerate() {
                                if summary.is_none_or(|s| !s.declared.contains(i))
                                    && val != FlowNullability::Bottom
                                {
                                    state.normal[i] = val;
                                }
                            }
                        } else {
                            state.make_unreachable();
                        }
                    }
                } else if let Some(summary) = summary {
                    // A non-in-place lambda may run later or synchronously via
                    // an uncontracted helper; conservatively widen any enclosing
                    // local it writes to its declared nullability.
                    for &(i, declared_nullability) in summary.written_captures.iter() {
                        if let Some(slot) = state.normal.get_mut(i) {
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
                    seed: Some(state.normal.clone()),
                };
                let solved = solve(&analysis, graph);
                let summary = self.lambda_summaries.get(&std::ptr::from_ref(graph));
                let mut merged: Option<Vec<FlowNullability>> = None;
                for &(jump, block) in &graph.nonlocal_exits {
                    if jump == *source
                        && solved.traversal.is_reachable(block)
                        && let Some(exit) = solved.block_exit.get(block)
                        && !exit.unreachable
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
                            state.normal[i] = val;
                        }
                    }
                }
            }
        }
    }

    pub(super) fn refine_branch(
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
                // In Java `null instanceof T` is always false (JLS 15.20.2).
                // In Kotlin `null is T` succeeds for nullable types and type
                // parameters whose upper bounds can hold `null`; poisoned error
                // resolution is insufficient evidence to prove `NotNull`.
                let target_may_be_null = self.is_kotlin
                    && (type_ref_has_nullable_syntax(target_type)
                        || match self
                            .infer
                            .type_ref_resolution(&TypeRefSource::TypeCheck { expr })
                        {
                            Some(resolved) => {
                                matches!(resolved.kind(self.db), TypeKind::Error)
                                    || resolved.nullability(self.db) == Nullability::Nullable
                                    || vlie_inference_bodies::holds_null(
                                        self.db, self.view, resolved,
                                    )
                            }
                            None => type_ref_is_nullable(target_type),
                        });
                if !target_may_be_null
                    && let Some(binding) = self.resolve_local(*inner)
                    && let Some(i) = cfg.local_idx(binding)
                {
                    let proves_type = if *negated { !is_then } else { is_then };
                    if proves_type {
                        state[i] = FlowNullability::NotNull;
                    }
                }
            }
            _ => {}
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

fn type_ref_has_nullable_syntax(mut ty: &TypeRef) -> bool {
    loop {
        match ty {
            TypeRef::Named { nullable, .. }
            | TypeRef::Array { nullable, .. }
            | TypeRef::Function { nullable, .. } => return *nullable == Nullability::Nullable,
            TypeRef::DefinitelyNonNull(_) => return false,
            TypeRef::Annotated { inner, .. } => ty = inner,
            _ => return false,
        }
    }
}

fn type_ref_is_nullable(mut ty: &TypeRef) -> bool {
    loop {
        match ty {
            TypeRef::Named { nullable, .. }
            | TypeRef::Array { nullable, .. }
            | TypeRef::Function { nullable, .. } => return *nullable == Nullability::Nullable,
            TypeRef::DefinitelyNonNull(_) => return false,
            TypeRef::TypeVariable { .. } => return true,
            TypeRef::Annotated { inner, .. } => ty = inner,
            _ => return false,
        }
    }
}
