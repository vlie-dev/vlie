// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod loops;
pub(crate) use vlie_hir::LoopJump;
mod writes;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use vlie_hir::{BinaryOp, BindingId, Body, BodyScopes, Expr, ExprId, UnaryOp};
pub(crate) use vlie_hir::{NarrowTarget, Narrowing};
use vlie_salsa::Db;
use vlie_types::{InferTy, Type, TypeKind};

use crate::context::{InferenceContext, resolve_type_ref_impl};
use crate::subtype_checker::SubtypeChecker;
use crate::walk::resolve_narrow_target;

pub(crate) use self::writes::{
    CapturedLocals, LocalRead, collect_assigned_targets, compute_captured_mutated_locals,
};

/// One scope level's narrowings: a map from target to the narrowings active
/// at this layer.
#[derive(Clone, Default)]
pub(crate) struct RefinementLayer<'db> {
    narrowings: FxHashMap<NarrowTarget<'db>, SmallVec<[Narrowing<'db>; 2]>>,
    /// No path reaches this point, so a join takes the other side's facts.
    unreachable: bool,
}

impl<'db> RefinementLayer<'db> {
    pub(crate) fn clear_targets(&mut self, targets: &FxHashSet<NarrowTarget<'db>>) {
        for target in targets {
            self.clear_target(target);
        }
    }

    /// Drop the facts about `target` and about every place read through it:
    /// a write to `a` changes what `a.b` reads.
    fn clear_target(&mut self, target: &NarrowTarget<'db>) {
        self.narrowings.remove(target);
        if self
            .narrowings
            .keys()
            .any(|place| matches!(place, NarrowTarget::Qualified { .. }))
        {
            self.narrowings.retain(|place, _| !place.is_within(target));
        }
    }

    fn overlay(&mut self, other: &RefinementLayer<'db>) {
        for (target, facts) in &other.narrowings {
            let entry = self.narrowings.entry(target.clone()).or_default();
            for fact in facts {
                if !entry.contains(fact) {
                    entry.push(fact.clone());
                }
            }
        }
    }
}

/// Per-`try` refinement state tracked across the non-recursive walk.
///
/// Separates normal completion (body joined with non-diverging catches) from
/// exceptional entry into catches (`entry \ writes(body)`) and into `finally`
/// (`entry \ writes(body) \ union(writes(catches))`).
struct TryState<'db> {
    normal_exit: Option<RefinementLayer<'db>>,
    catch_entry: RefinementLayer<'db>,
    finally_exceptional: RefinementLayer<'db>,
}

/// Flow-sensitive type narrowing map.
///
/// Maintained during the forward body walk. No separate CFG is needed for
/// inference — the walk structure mirrors control flow closely enough.
///
/// Rules:
/// - `is T` check in condition → narrow binding to `T` in then-branch
/// - `!= null` / `!!` → push `NotNull` narrowing
/// - Reassignment of `x = …` → clear all narrowings for `x`
/// - On loop entry → clear narrowings for any binding mutated in the loop
pub(crate) struct TypeRefinementMap<'db> {
    layers: Vec<RefinementLayer<'db>>,
    /// The top layers saved while a branch is walked, so the walk's steps
    /// carry no layer of their own.
    saved: Vec<RefinementLayer<'db>>,
    /// Active `try`/`catch`/`finally` refinement frames, innermost on top.
    try_stack: Vec<TryState<'db>>,
    /// The facts only a non-null value of each Kotlin safe call `x?.f()`
    /// proves, keyed by the outermost safe call of a chain: its selector ran
    /// to its end, so what held there holds.
    safe_call_facts: FxHashMap<ExprId<'db>, NarrowingVec<'db>>,
    /// Active Kotlin loops and their reachable break and continue snapshots.
    loop_frames: Vec<loops::LoopState<'db>>,
    nonlocal_loop_jumps: FxHashMap<ExprId<'db>, Vec<vlie_hir::NonLocalLoopJump<'db>>>,
    /// The class view a narrowing's subtype check reads library classes
    /// through (ADR-0620).
    view: vlie_def::ClassViewKey<'db>,
}

impl<'db> TypeRefinementMap<'db> {
    pub(crate) fn new(view: vlie_def::ClassViewKey<'db>) -> Self {
        TypeRefinementMap {
            layers: vec![RefinementLayer::default()],
            saved: Vec::new(),
            try_stack: Vec::new(),
            safe_call_facts: FxHashMap::default(),
            loop_frames: Vec::new(),
            nonlocal_loop_jumps: FxHashMap::default(),
            view,
        }
    }

    /// Record a narrowing for an arbitrary [`NarrowTarget`] in the current layer.
    pub(crate) fn narrow_target(&mut self, target: NarrowTarget<'db>, narrowing: Narrowing<'db>) {
        if let Some(layer) = self.layers.last_mut() {
            layer.narrowings.entry(target).or_default().push(narrowing);
        }
    }

    /// Clear all narrowings for `target`.
    pub(crate) fn clear_target(&mut self, target: &NarrowTarget<'db>) {
        for layer in &mut self.layers {
            layer.clear_target(target);
        }
    }

    /// The facts in force, each with the place it is about.
    pub(crate) fn facts(&self) -> impl Iterator<Item = (NarrowTarget<'db>, Narrowing<'db>)> + '_ {
        self.layers
            .last()
            .into_iter()
            .flat_map(|layer| &layer.narrowings)
            .flat_map(|(target, facts)| facts.iter().map(|fact| (target.clone(), fact.clone())))
    }

    /// Whether `target` has any active narrowing in the current layer.
    pub(crate) fn has_narrowing(&self, target: &NarrowTarget<'db>) -> bool {
        self.layers
            .last()
            .is_some_and(|l| l.narrowings.contains_key(target))
    }

    /// The facts of the current layer.
    pub(crate) fn top(&self) -> Option<&RefinementLayer<'db>> {
        self.layers.last()
    }

    /// Compute the effective type of `binding` given its declared `base_type`.
    ///
    /// Applies all active narrowings as intersections. `NotNull` strips the
    /// nullable/unknown nullability. `IsType(T)` intersects.
    pub(crate) fn narrowed_type(
        &self,
        binding: BindingId<'db>,
        base_type: Type<'db>,
        db: &'db dyn Db,
    ) -> Type<'db> {
        self.narrowed_type_target(&NarrowTarget::Local(binding), base_type, db)
    }

    /// Whether a smart cast applies to `binding`, whatever its type. A type
    /// test that failed names no type, so it casts nothing.
    pub(crate) fn narrows(&self, binding: BindingId<'db>) -> bool {
        self.layers.last().is_some_and(|layer| {
            layer
                .narrowings
                .get(&NarrowTarget::Local(binding))
                .is_some_and(|narrowings| {
                    narrowings
                        .iter()
                        .any(|narrowing| !matches!(narrowing, Narrowing::IsNotType(_)))
                })
        })
    }

    /// [`narrowed_type`](Self::narrowed_type) for an arbitrary [`NarrowTarget`].
    pub(crate) fn narrowed_type_target(
        &self,
        target: &NarrowTarget<'db>,
        base_type: Type<'db>,
        db: &'db dyn Db,
    ) -> Type<'db> {
        self.narrowed_type_in(self.layers.last(), target, base_type, db)
    }

    /// [`narrowed_type_target`](Self::narrowed_type_target) under the facts of
    /// `layer`, a snapshot of an earlier point.
    pub(crate) fn narrowed_type_in(
        &self,
        layer: Option<&RefinementLayer<'db>>,
        target: &NarrowTarget<'db>,
        base_type: Type<'db>,
        db: &'db dyn Db,
    ) -> Type<'db> {
        let Some(narrowings) = layer.and_then(|layer| layer.narrowings.get(target)) else {
            return base_type;
        };

        let mut result = base_type;
        for narrowing in narrowings {
            result = apply_narrowing(result, narrowing, db, self.view);
        }
        result
    }

    /// Merge the narrowings from two branches (after if/when): keep only those
    /// that appear in BOTH branches (intersection).
    ///
    /// Returns a new layer representing the merge point.
    pub(crate) fn merge_layers(
        then_layer: &RefinementLayer<'db>,
        else_layer: Option<&RefinementLayer<'db>>,
    ) -> RefinementLayer<'db> {
        match else_layer {
            None => RefinementLayer::default(),
            Some(else_l) if then_layer.unreachable && !else_l.unreachable => else_l.clone(),
            Some(else_l) if else_l.unreachable && !then_layer.unreachable => then_layer.clone(),
            Some(else_l) => {
                let mut merged = RefinementLayer {
                    unreachable: then_layer.unreachable && else_l.unreachable,
                    ..RefinementLayer::default()
                };
                for (target, then_ns) in &then_layer.narrowings {
                    if let Some(else_ns) = else_l.narrowings.get(target) {
                        // Keep narrowings present in both branches.
                        let common: SmallVec<[Narrowing<'db>; 2]> = then_ns
                            .iter()
                            .filter(|n| else_ns.contains(n))
                            .cloned()
                            .collect();
                        if !common.is_empty() {
                            merged.narrowings.insert(target.clone(), common);
                        }
                    }
                }
                merged
            }
        }
    }

    /// Replace the current top layer with a pre-computed merged layer.
    pub(crate) fn replace_top(&mut self, layer: RefinementLayer<'db>) {
        if let Some(top) = self.layers.last_mut() {
            *top = layer;
        }
    }

    /// Snapshot the current top layer for branch-splitting.
    pub(crate) fn snapshot_top(&self) -> RefinementLayer<'db> {
        self.layers.last().cloned().unwrap_or_default()
    }

    /// Save a snapshot of the top layer, for [`Self::restore_saved`] to put
    /// back once a branch is walked. Saves nest: the walk restores them in
    /// the reverse order it made them, as it finishes the branches.
    pub(crate) fn save_top(&mut self) {
        let layer = self.snapshot_top();
        self.saved.push(layer);
    }

    /// Save a common exit that no alternative has reached yet, for
    /// [`Self::finish_alternative`] to fold each one's exit into.
    pub(crate) fn save_unreached_exit(&mut self) {
        self.saved.push(RefinementLayer {
            unreachable: true,
            ..RefinementLayer::default()
        });
    }

    /// Record that no path continues from the current point.
    pub(crate) fn mark_unreachable(&mut self) {
        if let Some(layer) = self.layers.last_mut() {
            layer.unreachable = true;
        }
    }

    /// Save `layer`, a branch's own narrowings, for [`Self::pop_saved`] to
    /// return once the next branch is walked.
    pub(crate) fn push_saved(&mut self, layer: RefinementLayer<'db>) {
        self.saved.push(layer);
    }

    /// Take the most recent saved layer. Every walk step that pops one
    /// pairs with an earlier one that pushed it, so the stack is never
    /// empty here; a release build that breaks the pairing reads an empty
    /// layer.
    pub(crate) fn pop_saved(&mut self) -> RefinementLayer<'db> {
        debug_assert!(
            !self.saved.is_empty(),
            "pop_saved pairs with an earlier push_saved"
        );
        self.saved.pop().unwrap_or_default()
    }

    /// Join a possibly skipped region with its entry. A write on either path
    /// invalidates a fact even when the other path still carries it.
    pub(crate) fn join_saved(&mut self) {
        let entry = self.pop_saved();
        let joined = Self::merge_layers(&entry, self.layers.last());
        self.replace_top(joined);
    }

    /// Fold the paths on which the next link of a safe-call chain doesn't run
    /// into the saved ones, which leave the chain with the facts so far.
    pub(crate) fn skip_safe_call_link(&mut self) {
        let skipped = self.pop_saved();
        self.push_saved(Self::merge_layers(&skipped, self.layers.last()));
    }

    /// Leave the safe call `call`: join its last selector's exit with the
    /// paths that skipped a link, and keep the facts the join loses for
    /// [`non_null_facts`].
    pub(crate) fn join_safe_call(&mut self, call: ExprId<'db>) {
        let skipped = self.pop_saved();
        let ran = self.layers.last_mut().map(std::mem::take);
        let joined = Self::merge_layers(&skipped, ran.as_ref());
        let mut lost = NarrowingVec::new();
        for (target, facts) in ran.into_iter().flat_map(|ran| ran.narrowings) {
            let kept = joined.narrowings.get(&target);
            for fact in facts {
                if kept.is_none_or(|kept| !kept.contains(&fact)) {
                    lost.push((target.clone(), fact));
                }
            }
        }
        if lost.is_empty() {
            self.safe_call_facts.remove(&call);
        } else {
            self.safe_call_facts.insert(call, lost);
        }
        self.replace_top(joined);
    }

    /// Fold one arm into the saved common exit, then resume at its entry
    /// so writes in this arm do not affect a mutually exclusive sibling.
    pub(crate) fn finish_alternative(&mut self) {
        let entry = self.pop_saved();
        let exits = self.pop_saved();
        self.push_saved(Self::merge_layers(&exits, self.layers.last()));
        self.replace_top(entry);
    }

    /// Replace the top layer with the most recent saved one.
    pub(crate) fn restore_saved(&mut self) {
        let layer = self.pop_saved();
        self.replace_top(layer);
    }

    /// Current nesting depth of active `try` expressions.
    pub(crate) fn try_depth(&self) -> usize {
        self.try_stack.len()
    }

    /// Start tracking a `try` expression from the current top layer.
    pub(crate) fn begin_try(&mut self) {
        let entry = self.snapshot_top();
        self.try_stack.push(TryState {
            normal_exit: None,
            catch_entry: entry.clone(),
            finally_exceptional: entry,
        });
    }

    /// Record the `try` body's completion and switch to the exceptional entry
    /// (`entry \ body_writes`) for any `catch` handlers.
    pub(crate) fn finish_try_body(
        &mut self,
        body_diverges: bool,
        body_writes: &FxHashSet<NarrowTarget<'db>>,
    ) {
        let body_exit = self.snapshot_top();
        debug_assert!(
            !self.try_stack.is_empty(),
            "finish_try_body pairs with begin_try"
        );
        let Some(state) = self.try_stack.last_mut() else {
            return;
        };
        if !body_diverges {
            state.normal_exit = Some(body_exit);
        }
        state.catch_entry.clear_targets(body_writes);
        state.finally_exceptional.clear_targets(body_writes);
        let catch_entry = state.catch_entry.clone();
        self.replace_top(catch_entry);
    }

    /// Fold one `catch` handler's completion into the normal exit when it does
    /// not diverge, remove its writes from `finally`'s exceptional entry, and
    /// restore the handler entry for any remaining sibling catches.
    pub(crate) fn finish_try_catch(
        &mut self,
        catch_diverges: bool,
        catch_writes: &FxHashSet<NarrowTarget<'db>>,
    ) {
        let catch_exit = self.snapshot_top();
        debug_assert!(
            !self.try_stack.is_empty(),
            "finish_try_catch pairs with begin_try"
        );
        let Some(state) = self.try_stack.last_mut() else {
            return;
        };
        if !catch_diverges {
            state.normal_exit = Some(match state.normal_exit.take() {
                None => catch_exit,
                Some(prev) => Self::merge_layers(&prev, Some(&catch_exit)),
            });
        }
        state.finally_exceptional.clear_targets(catch_writes);
        let catch_entry = state.catch_entry.clone();
        self.replace_top(catch_entry);
    }

    /// Enter `finally` with only the facts that hold across both normal
    /// completion and exceptional / early exits from the body and catches.
    pub(crate) fn begin_try_finally(&mut self) {
        self.begin_loop_finally();
        debug_assert!(
            !self.try_stack.is_empty(),
            "begin_try_finally pairs with begin_try"
        );
        let Some(state) = self.try_stack.last() else {
            return;
        };
        let finally_entry = match &state.normal_exit {
            Some(normal) => Self::merge_layers(normal, Some(&state.finally_exceptional)),
            None => state.finally_exceptional.clone(),
        };
        self.replace_top(finally_entry);
    }

    /// Finish `try` after `finally`: normal continuation keeps normal-exit
    /// facts not overwritten in `finally`, overlaid with facts proven in
    /// `finally`.
    pub(crate) fn finish_try_finally(&mut self, finally_writes: &FxHashSet<NarrowTarget<'db>>) {
        let finally_exit = self.snapshot_top();
        let depth = self.try_depth();
        debug_assert!(
            !self.try_stack.is_empty(),
            "finish_try_finally pairs with begin_try"
        );
        let Some(state) = self.try_stack.pop() else {
            return;
        };
        self.finish_loop_try(depth, Some((&finally_exit, finally_writes)));
        if let Some(mut normal) = state.normal_exit {
            normal.clear_targets(finally_writes);
            normal.overlay(&finally_exit);
            self.replace_top(normal);
        } else {
            self.replace_top(finally_exit);
        }
    }

    /// Finish `try` with no `finally` clause using the joined normal exits of
    /// the body and non-diverging catches.
    pub(crate) fn finish_try_without_finally(&mut self) {
        let depth = self.try_depth();
        debug_assert!(
            !self.try_stack.is_empty(),
            "finish_try_without_finally pairs with begin_try"
        );
        let Some(state) = self.try_stack.pop() else {
            return;
        };
        self.finish_loop_try(depth, None);
        let exit = state.normal_exit.unwrap_or(state.finally_exceptional);
        self.replace_top(exit);
    }
}

fn apply_narrowing<'db>(
    ty: Type<'db>,
    narrowing: &Narrowing<'db>,
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
) -> Type<'db> {
    match narrowing {
        Narrowing::NotNull => crate::kotlin_view::non_null(db, view, ty),
        // Kotlin has no denotable complement type. Keep any positive facts.
        Narrowing::IsNotType(_) | Narrowing::Null => ty,
        Narrowing::IsType(narrow_ty) => {
            // Both components describe the same instance, so a non-null
            // Kotlin type test or cast also makes the original type non-null.
            let ty = if crate::kotlin_view::is_kotlin(view)
                && narrow_ty.nullability(db) == vlie_types::Nullability::NotNull
                && !crate::kotlin_view::holds_null(db, view, *narrow_ty)
            {
                crate::kotlin_view::non_null(db, view, ty)
            } else {
                ty
            };
            let mut owners = FxHashSet::default();
            crate::infer::constraints::collect_type_variable_owners(db, ty, &mut owners);
            crate::infer::constraints::collect_type_variable_owners(db, *narrow_ty, &mut owners);
            let mut checker = SubtypeChecker::with_distinct_rigid(db, view, owners);
            if checker.is_subtype(*narrow_ty, ty) {
                *narrow_ty
            } else {
                // Produce an intersection as the narrowed type.
                Type::new(
                    db,
                    TypeKind::Intersection(Box::new([ty, *narrow_ty])),
                    vlie_types::Nullability::NotNull,
                )
            }
        }
    }
}

/// Facts established by one outcome of a boolean condition.
pub(crate) type NarrowingVec<'db> = Vec<(NarrowTarget<'db>, Narrowing<'db>)>;

/// The facts that hold once `expr` gave a non-null value: the place it names
/// isn't null, the selector of a safe call ran, the operand of a safe cast
/// `v as? T` gave a `T` (which proves the operand's own facts too), and any
/// `returnsNotNull() implies` contract recorded on a call (or safe call) holds.
/// The cast target refines only the place its operand reads. A cast of
/// another cast result proves that result non-null.
pub(crate) fn non_null_facts<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> NarrowingVec<'db> {
    let body = &ctx.bwsm.body;
    let mut facts = Vec::new();
    let mut value = expr;
    loop {
        if let Some(contract) = ctx.call_contract_narrowings.get(&value) {
            facts.extend(contract.on_not_null.iter().cloned());
        }
        if let Some(target) = resolve_narrow_target(ctx, value) {
            facts.push((target, Narrowing::NotNull));
            return facts;
        }
        match &body.exprs[value] {
            Expr::SafeCall { call, .. } => {
                if let Some(proved) = ctx.refinements.safe_call_facts.get(&value) {
                    facts.extend(proved.iter().cloned());
                }
                if let Some(contract) = ctx.call_contract_narrowings.get(call) {
                    facts.extend(contract.on_not_null.iter().cloned());
                }
                return facts;
            }
            Expr::Cast {
                expr: operand,
                safe: true,
                ..
            } => {
                if let InferTy::Resolved(cast_ty) = ctx.expr_ty(value)
                    && !cast_ty.has_error(ctx.db)
                    && let Some(target) = resolve_narrow_target(ctx, place_read(body, *operand))
                {
                    let narrowed = crate::kotlin_view::non_null(ctx.db, ctx.view, cast_ty);
                    facts.push((target, Narrowing::IsType(narrowed)));
                }
                value = *operand;
            }
            _ => return facts,
        }
    }
}

/// Facts on a diverging Elvis continuation. Kotlin also keeps the fact
/// from a safe cast of the source receiver if a selector writes that
/// receiver, as in `SafeCastElvisWriteIsClean.kt`. The chain's recorded
/// end facts still describe its other places. Follow only the original
/// source for this additional fact, without replaying intermediate
/// selectors' facts.
pub(crate) fn elvis_non_null_facts<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> NarrowingVec<'db> {
    let mut facts = non_null_facts(ctx, expr);
    let body = &ctx.bwsm.body;
    let mut source = expr;
    let mut through_safe_call = false;
    loop {
        match &body.exprs[source] {
            Expr::SafeCall { receiver, .. } => {
                through_safe_call = true;
                source = *receiver;
            }
            Expr::Cast {
                expr: operand,
                safe: true,
                ..
            } if matches!(
                body.exprs[*operand],
                Expr::SafeCall { .. } | Expr::Cast { safe: true, .. }
            ) =>
            {
                source = *operand;
            }
            _ => break,
        }
    }
    if through_safe_call && matches!(body.exprs[source], Expr::Cast { safe: true, .. }) {
        for fact in non_null_facts(ctx, source) {
            if !facts.contains(&fact) {
                facts.push(fact);
            }
        }
    }
    facts
}

/// The facts that hold once `expr` gave a value of type `ty`, as a type test
/// or a cast proves it: the place is a `ty`, and where `ty` has no null,
/// those of [`non_null_facts`] that this doesn't imply.
pub(crate) fn type_facts<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    ty: Type<'db>,
) -> NarrowingVec<'db> {
    let is_type =
        |place| resolve_narrow_target(ctx, place).map(|target| (target, Narrowing::IsType(ty)));
    if let Some(fact) = is_type(expr) {
        return vec![fact];
    }
    let mut facts = if excludes_null(ctx, ty) {
        non_null_facts(ctx, expr)
    } else {
        Vec::new()
    };
    facts.extend(is_type(place_read(&ctx.bwsm.body, expr)));
    facts
}

/// Whether `ty` is known and none of its values is null.
pub(crate) fn excludes_null<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    !ty.has_error(ctx.db)
        && ty.nullability(ctx.db) == vlie_types::Nullability::NotNull
        && !crate::kotlin_view::holds_null(ctx.db, ctx.view, ty)
}

/// The expression that reads the value of `expr`: the selector of a safe
/// call, so `a?.b` reads the place `a.b`, else `expr` itself.
pub(crate) fn place_read<'db>(body: &Body<'db>, expr: ExprId<'db>) -> ExprId<'db> {
    match &body.exprs[expr] {
        Expr::SafeCall { call, .. } => *call,
        _ => expr,
    }
}

/// Returns `(positive_narrowings, negative_narrowings)` where:
/// - positive: apply in the then-branch (condition true)
/// - negative: apply in the else-branch / continuation (condition false)
///
/// `checked` gives the type a type test names as the walker resolved it, in
/// the scope the test is written in, so a member type of an enclosing class
/// (`o instanceof Custom c` for a nested `Custom`) narrows to that class and
/// not to the `Error` the import map alone gives it (JLS 6.5.5.1).
pub(crate) fn extract_narrowings<'db>(
    ctx: &InferenceContext<'db>,
    condition: ExprId<'db>,
    checked: &dyn Fn(ExprId<'db>) -> Option<Type<'db>>,
) -> (NarrowingVec<'db>, NarrowingVec<'db>) {
    let body = &ctx.bwsm.body;
    let fim = ctx.fim();
    let db = ctx.db;
    let mut positive = Vec::new();
    let mut negative = Vec::new();

    // Kotlin smart-cast transfer functions: a true conjunction and a false
    // disjunction establish facts about both operands. The opposite outcomes
    // do not identify which operand decided the result.
    let mut pending = vec![(condition, false, true, true)];
    while let Some((id, negated, on_true, on_false)) = pending.pop() {
        match &body.exprs[id] {
            Expr::BinaryOp {
                lhs,
                rhs,
                op: BinaryOp::And | BinaryOp::BitAnd,
            } if (!negated && on_true) || (negated && on_false) => {
                pending.push((*rhs, negated, !negated, negated));
                pending.push((*lhs, negated, !negated, negated));
                continue;
            }
            Expr::BinaryOp {
                lhs,
                rhs,
                op: BinaryOp::Or | BinaryOp::BitOr,
            } if (!negated && on_false) || (negated && on_true) => {
                pending.push((*rhs, negated, negated, !negated));
                pending.push((*lhs, negated, negated, !negated));
                continue;
            }
            Expr::UnaryOp {
                expr,
                op: UnaryOp::Not,
            } => {
                pending.push((*expr, !negated, on_true, on_false));
                continue;
            }
            _ => {}
        }

        // Visit operands in evaluation order. Reconstructing the guard after
        // evaluation must not reintroduce a fact killed by a later operand.
        if !positive.is_empty() || !negative.is_empty() {
            let writes = collect_assigned_targets(ctx, id);
            if !writes.is_empty() {
                let keeps_fact = |(target, _): &(NarrowTarget<'db>, Narrowing<'db>)| {
                    !writes.iter().any(|written| target.is_within(written))
                };
                positive.retain(keeps_fact);
                negative.retain(keeps_fact);
            }
        }
        let mut record = |target, fact, outcome| {
            if outcome && on_true {
                positive.push((target, fact));
            } else if !outcome && on_false {
                negative.push((target, fact));
            }
        };
        match &body.exprs[id] {
            Expr::TypeCheck {
                expr,
                binding,
                target_type,
                negated: inverted,
                ..
            } => {
                let ty = checked(id).unwrap_or_else(|| resolve_type_ref_impl(db, fim, target_type));
                let matches = !(negated ^ inverted);
                if let Some(binding) = binding {
                    // The two independent exits each own their copy of the target.
                    let target = NarrowTarget::Local(*binding);
                    record(target.clone(), Narrowing::IsType(ty), matches);
                    record(target, Narrowing::IsNotType(ty), !matches);
                }
                // JLS 15.20.2 narrows only the pattern variable in Java.
                if fim.language != vlie_common::Language::Java {
                    for (target, fact) in type_facts(ctx, *expr, ty) {
                        record(target, fact, matches);
                    }
                    if let Some(target) = resolve_narrow_target(ctx, place_read(body, *expr)) {
                        record(target, Narrowing::IsNotType(ty), !matches);
                    }
                }
            }
            Expr::BinaryOp {
                lhs,
                rhs,
                op: op @ (BinaryOp::Eq | BinaryOp::Ne | BinaryOp::RefEq | BinaryOp::RefNe),
            } => {
                let equal = matches!(op, BinaryOp::Eq | BinaryOp::RefEq) ^ negated;
                let subject = if is_null_expr(*lhs, &body.exprs) {
                    *rhs
                } else if is_null_expr(*rhs, &body.exprs) {
                    *lhs
                } else {
                    if let Some((subject, expected_bool)) = match (
                        bool_literal(*lhs, &body.exprs),
                        bool_literal(*rhs, &body.exprs),
                    ) {
                        (Some(b), None) => Some((*rhs, b)),
                        (None, Some(b)) => Some((*lhs, b)),
                        _ => None,
                    } {
                        for (target, fact) in non_null_facts(ctx, subject) {
                            record(target, fact, equal);
                        }
                        if is_non_null_bool(ctx, subject) {
                            pending.push((subject, equal != expected_bool, on_true, on_false));
                        } else if equal && on_true {
                            pending.push((subject, !expected_bool, true, false));
                        } else if !equal && on_false {
                            pending.push((subject, expected_bool, false, true));
                        }
                        continue;
                    }
                    // A value that equals a literal is no `null`.
                    let is_value = |operand: ExprId<'db>| {
                        matches!(
                            body.exprs[operand],
                            Expr::Literal(_) | Expr::StringConcat(_)
                        )
                    };
                    let subject = match (is_value(*lhs), is_value(*rhs)) {
                        (true, false) => *rhs,
                        (false, true) => *lhs,
                        _ => continue,
                    };
                    for (target, fact) in non_null_facts(ctx, subject) {
                        record(target, fact, equal);
                    }
                    continue;
                };
                for (target, fact) in non_null_facts(ctx, subject) {
                    record(target, fact, !equal);
                }
                if let Some(target) = resolve_narrow_target(ctx, subject) {
                    record(target, Narrowing::Null, equal);
                }
                if let Some(facts) = ctx.call_contract_narrowings.get(&subject) {
                    for (target, narrowing) in &facts.on_null {
                        record(target.clone(), narrowing.clone(), equal);
                    }
                }
            }
            Expr::Call { .. } => {
                if let Some(facts) = ctx.call_contract_narrowings.get(&id) {
                    for (target, narrowing) in &facts.on_true {
                        record(target.clone(), narrowing.clone(), !negated);
                    }
                    for (target, narrowing) in &facts.on_false {
                        record(target.clone(), narrowing.clone(), negated);
                    }
                }
            }
            Expr::SafeCall { call, .. } => {
                // Reached when comparing a safe call against a boolean literal
                // (`a?.f() == true` / `== false`), where the matching outcome
                // (selected by the single active polarity `on_true != on_false`)
                // proves the call's matching return contract.
                if let Some(facts) = ctx.call_contract_narrowings.get(call) {
                    for (target, narrowing) in &facts.on_true {
                        record(target.clone(), narrowing.clone(), !negated);
                    }
                    for (target, narrowing) in &facts.on_false {
                        record(target.clone(), narrowing.clone(), negated);
                    }
                }
            }
            Expr::NotNullAssert(inner) => {
                for (target, fact) in non_null_facts(ctx, *inner) {
                    record(target, fact, !negated);
                }
            }
            _ => {}
        }
    }
    (positive, negative)
}

fn bool_literal<'db>(expr_id: ExprId<'db>, exprs: &la_arena::Arena<Expr<'db>>) -> Option<bool> {
    match &exprs[expr_id] {
        Expr::Literal(lit) => match lit.kind {
            vlie_hir::LiteralKind::Bool(b) => Some(b),
            _ => None,
        },
        _ => None,
    }
}

/// Whether `expr` has a resolved, non-null Kotlin `Boolean` type (so a failed
/// `== true` test guarantees `false`, and a failed `== false` test guarantees
/// `true`).
pub(crate) fn is_non_null_bool<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> bool {
    let db = ctx.db;
    matches!(
        ctx.expr_ty(expr),
        vlie_types::InferTy::Resolved(t)
            if !t.has_error(db)
                && t.nullability(db) == vlie_types::Nullability::NotNull
                && crate::kotlin_view::primitive_of(db, t)
                    == Some(vlie_types::PrimitiveType::Boolean)
    )
}

/// Resolve an expression to the local binding it references directly against
/// `scopes`, handling both `Expr::LocalRef` and single-segment `Expr::Path`.
///
/// Active inference walks resolve locals through
/// [`crate::context::InferenceContext::resolve_local`] instead so conditional
/// Java pattern scopes are judged on demand against the walk's live facts.
pub(crate) fn resolve_local<'db>(
    expr_id: ExprId<'db>,
    body: &Body<'db>,
    scopes: &BodyScopes<'db>,
) -> Option<BindingId<'db>> {
    match &body.exprs[expr_id] {
        Expr::LocalRef(b) => Some(*b),
        Expr::Path(p) if p.segments.len() == 1 => scopes.local_named(expr_id, &p.segments[0]),
        _ => None,
    }
}

fn is_null_expr<'db>(expr_id: ExprId<'db>, exprs: &la_arena::Arena<Expr<'db>>) -> bool {
    matches!(&exprs[expr_id], Expr::Literal(lit) if matches!(lit.kind, vlie_hir::LiteralKind::Null))
}

#[cfg(test)]
mod tests {
    use vlie_salsa::{DeclOrigin, FqName, TestDb};
    use vlie_types::Nullability;
    use vlie_types::PrimitiveType;

    use super::*;

    fn db() -> TestDb {
        TestDb::default()
    }

    fn first_function(db: &dyn Db, file: vlie_salsa::SourceFile) -> vlie_hir::FunctionLoc<'_> {
        vlie_hir::FunctionLoc::of_member(db, file.file_id(db), vlie_def::ItemLoc::top_level(0), 0)
    }

    fn make_binding_id<'db>() -> BindingId<'db> {
        la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(0))
    }

    // Reference types can be nullable; primitives cannot (use this in tests that need Nullable).
    fn nullable_object<'db>(db: &'db dyn vlie_salsa::Db) -> Type<'db> {
        let id = vlie_salsa::TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments("java.lang", &["Object"]),
        );
        Type::new(
            db,
            TypeKind::Applied {
                base: id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::Nullable,
        )
    }

    #[test]
    fn optional_region_keeps_only_common_facts() {
        let db = db();
        let mut map = TypeRefinementMap::new(vlie_def::ClassViewKey::POOL);
        let kept = NarrowTarget::Local(make_binding_id());
        let owner = vlie_salsa::TypeId::new(
            db.db(),
            DeclOrigin::Error,
            FqName::from_segments("", &["C"]),
        );
        let other = vlie_salsa::TypeId::new(
            db.db(),
            DeclOrigin::Error,
            FqName::from_segments("", &["D"]),
        );
        let written = NarrowTarget::Property {
            receiver: vlie_hir::PropertyReceiver::Dispatch(owner),
            name: "p".into(),
        };
        let added = NarrowTarget::Property {
            receiver: vlie_hir::PropertyReceiver::Dispatch(other),
            name: "p".into(),
        };
        map.narrow_target(kept.clone(), Narrowing::NotNull);
        map.narrow_target(written.clone(), Narrowing::NotNull);
        map.save_top();
        map.clear_target(&written);
        map.narrow_target(added.clone(), Narrowing::NotNull);
        map.join_saved();
        assert!(map.has_narrowing(&kept));
        assert!(!map.has_narrowing(&written));
        assert!(!map.has_narrowing(&added));
        assert!(map.saved.is_empty());
    }

    #[test]
    fn type_tests_record_both_polarities() {
        for (source, negated) in [
            ("fun f(x: Any) = x is String", false),
            ("fun f(x: Any) = x !is String", true),
        ] {
            let (mut db, file) = TestDb::single_kotlin(source);
            db.seal_workspace();
            let db = db.db();
            let func = first_function(db, file);
            let hir = vlie_hir::function_body(db, func);
            let imports = vlie_resolve::import_map::file_import_map(db, file);
            let ty = nullable_object(db);
            let ctx = InferenceContext::new(db, func, hir, imports);
            let (yes, no) =
                extract_narrowings(&ctx, ctx.bwsm.body.body_expr.unwrap(), &|_| Some(ty));
            let (included, excluded) = if negated { (no, yes) } else { (yes, no) };
            let x = NarrowTarget::Local(make_binding_id());
            assert_eq!(included, [(x.clone(), Narrowing::IsType(ty))], "{source}");
            assert_eq!(excluded, [(x, Narrowing::IsNotType(ty))], "{source}");
        }
    }

    #[test]
    fn deep_writes_reach_both_loop_and_capture_analysis() {
        let (mut db, file) = TestDb::single_kotlin(
            "class C { fun f() { var x = 0; val g = { x++; this.p-- } }; var p = 0 }",
        );
        db.seal_workspace();
        let db = db.db();
        let func = first_function(db, file);
        let hir = vlie_hir::function_body(db, func);
        // Wrap lowered HIR directly so parser depth limits cannot truncate the test.
        let imports = vlie_resolve::import_map::file_import_map(db, file);
        let mut ctx = InferenceContext::new(db, func, hir, imports);
        let body = &mut std::sync::Arc::make_mut(&mut ctx.bwsm).body;
        for _ in 0..10_000 {
            body.body_expr = Some(body.exprs.alloc(Expr::Block {
                stmts: Box::new([]),
                tail: body.body_expr,
                label: None,
            }));
        }
        let x = make_binding_id();
        let root = body.body_expr.unwrap();
        let writes = collect_assigned_targets(&ctx, root);
        assert!(writes.contains(&NarrowTarget::Local(x)));
        assert!(
            writes
                .iter()
                .any(|key| matches!(key, NarrowTarget::Property { name, .. } if name == "p"))
        );
        assert!(compute_captured_mutated_locals(db, func, &ctx.bwsm).reassigns(x, |_| false));
    }

    #[test]
    fn qualified_prefix_invalidation_root_remapping_and_deep_chain() {
        let db = db();
        let a = make_binding_id();
        let b = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(1));
        let root_a = NarrowTarget::Local(a);
        let a_inner = NarrowTarget::qualified(root_a.clone(), [smol_str::SmolStr::new("inner")]);
        let a_inner_text =
            NarrowTarget::qualified(a_inner.clone(), [smol_str::SmolStr::new("text")]);
        let a_other = NarrowTarget::qualified(root_a.clone(), [smol_str::SmolStr::new("other")]);
        let b_inner =
            NarrowTarget::qualified(NarrowTarget::Local(b), [smol_str::SmolStr::new("inner")]);

        assert!(a_inner_text.is_within(&root_a));
        assert!(a_inner_text.is_within(&a_inner));
        assert!(a_inner_text.is_within(&a_inner_text));
        assert!(!a_inner.is_within(&a_inner_text));
        assert!(!a_other.is_within(&a_inner));
        assert!(!b_inner.is_within(&root_a));

        // Clearing `a.inner` clears `a.inner` and `a.inner.text`, leaving `a.other` and `b.inner`.
        let mut map: TypeRefinementMap<'_> = TypeRefinementMap::new(vlie_def::ClassViewKey::POOL);
        map.narrow_target(a_inner.clone(), Narrowing::NotNull);
        map.narrow_target(a_inner_text.clone(), Narrowing::NotNull);
        map.narrow_target(a_other.clone(), Narrowing::NotNull);
        map.narrow_target(b_inner.clone(), Narrowing::NotNull);
        map.clear_target(&a_inner);
        assert!(!map.has_narrowing(&a_inner));
        assert!(!map.has_narrowing(&a_inner_text));
        assert!(map.has_narrowing(&a_other));
        assert!(map.has_narrowing(&b_inner));

        // Clearing root `a` clears `a.other` too, leaving `b.inner`.
        map.clear_target(&root_a);
        assert!(!map.has_narrowing(&a_other));
        assert!(map.has_narrowing(&b_inner));

        // Root remapping preserves segments without recursion.
        let remapped = a_inner_text
            .map_root(|root| match root {
                vlie_hir::NarrowRoot::Local(id) if *id == a => Some(vlie_hir::NarrowRoot::Local(b)),
                _ => None,
            })
            .expect("root remapped");
        assert_eq!(remapped.root_local(), Some(b));
        assert_eq!(remapped.segments(), a_inner_text.segments());
        assert!(remapped.is_within(&b_inner));

        // A 10,000-segment chain clones, compares, hashes, and drops without stack overflow.
        let deep = NarrowTarget::qualified(
            root_a.clone(),
            (0..10_000).map(|_| smol_str::SmolStr::new_static("p")),
        );
        let deep_clone = deep.clone();
        assert_eq!(deep, deep_clone);
        assert!(deep.is_within(&root_a));
        let _ = db;
    }

    #[test]
    fn narrow_and_clear() {
        let db = db();
        let mut map: TypeRefinementMap<'_> = TypeRefinementMap::new(vlie_def::ClassViewKey::POOL);
        let b = make_binding_id();
        let ty = Type::new_primitive(db.db(), PrimitiveType::Int);
        map.narrow_target(NarrowTarget::Local(b), Narrowing::IsType(ty));
        let base = nullable_object(db.db());
        let narrowed = map.narrowed_type(b, base, db.db());
        assert_ne!(narrowed, base);
        map.clear_target(&NarrowTarget::Local(b));
        assert_eq!(map.narrowed_type(b, base, db.db()), base);
    }

    #[test]
    fn not_null_narrowing_strips_nullable() {
        let db = db();
        let mut map: TypeRefinementMap<'_> = TypeRefinementMap::new(vlie_def::ClassViewKey::POOL);
        let b = make_binding_id();
        map.narrow_target(NarrowTarget::Local(b), Narrowing::NotNull);
        let nullable = nullable_object(db.db());
        let narrowed = map.narrowed_type(b, nullable, db.db());
        assert_eq!(narrowed.nullability(db.db()), Nullability::NotNull);
    }

    #[test]
    fn merge_layers_keeps_common_narrowings() {
        let db = db();
        let b = make_binding_id();
        let ty = Type::new_primitive(db.db(), PrimitiveType::Int);
        let narrowing = Narrowing::IsType(ty);

        let mut then_layer = RefinementLayer::default();
        then_layer.narrowings.insert(
            NarrowTarget::Local(b),
            smallvec::smallvec![narrowing.clone()],
        );

        let mut else_layer = RefinementLayer::default();
        else_layer.narrowings.insert(
            NarrowTarget::Local(b),
            smallvec::smallvec![narrowing.clone()],
        );

        let merged = TypeRefinementMap::merge_layers(&then_layer, Some(&else_layer));
        assert!(merged.narrowings.contains_key(&NarrowTarget::Local(b)));
    }

    #[test]
    fn merge_layers_drops_non_common_narrowings() {
        let db = db();
        let b = make_binding_id();
        let ty = Type::new_primitive(db.db(), PrimitiveType::Int);

        let mut then_layer = RefinementLayer::default();
        then_layer.narrowings.insert(
            NarrowTarget::Local(b),
            smallvec::smallvec![Narrowing::IsType(ty)],
        );

        let else_layer = RefinementLayer::default(); // no narrowings

        let merged = TypeRefinementMap::merge_layers(&then_layer, Some(&else_layer));
        assert!(!merged.narrowings.contains_key(&NarrowTarget::Local(b)));
    }

    #[test]
    fn save_restore_top() {
        let _db = db();
        let mut map: TypeRefinementMap<'_> = TypeRefinementMap::new(vlie_def::ClassViewKey::POOL);
        let b = make_binding_id();
        map.save_top();
        map.narrow_target(NarrowTarget::Local(b), Narrowing::NotNull);
        assert!(
            map.layers
                .last()
                .unwrap()
                .narrowings
                .contains_key(&NarrowTarget::Local(b))
        );
        map.restore_saved();
        assert!(
            !map.layers
                .last()
                .unwrap()
                .narrowings
                .contains_key(&NarrowTarget::Local(b))
        );
    }

    #[test]
    fn try_keeps_normal_body_facts_when_catch_diverges_or_finally_runs() {
        let _db = db();
        let x = NarrowTarget::Local(make_binding_id());
        let y = NarrowTarget::Local(la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(1)));
        let empty = FxHashSet::default();
        let writes_y: FxHashSet<_> = std::iter::once(y.clone()).collect();

        // 1. Body narrows x and completes; catch writes y and diverges; finally runs without writing x or y.
        let mut map = TypeRefinementMap::new(vlie_def::ClassViewKey::POOL);
        map.narrow_target(y.clone(), Narrowing::NotNull);
        map.begin_try();
        map.narrow_target(x.clone(), Narrowing::NotNull);
        map.finish_try_body(false, &empty);
        assert!(
            !map.has_narrowing(&x),
            "catch cannot assume body assertions"
        );
        assert!(
            map.has_narrowing(&y),
            "catch keeps entry facts not written in body"
        );
        map.clear_target(&y);
        map.finish_try_catch(true, &writes_y);
        map.begin_try_finally();
        assert!(
            !map.has_narrowing(&x),
            "finally sees early/exceptional exits without x"
        );
        assert!(
            !map.has_narrowing(&y),
            "finally sees catch write that may have thrown"
        );
        map.finish_try_finally(&empty);
        assert!(
            map.has_narrowing(&x),
            "normal continuation keeps body's x narrowing"
        );
        assert!(
            map.has_narrowing(&y),
            "normal continuation is not cleared by diverging catch's write"
        );
        assert!(map.try_stack.is_empty());

        // 2. Finally writes x without re-narrowing: continuation drops x.
        map.begin_try();
        map.finish_try_body(false, &empty);
        map.begin_try_finally();
        map.clear_target(&x);
        let writes_x: FxHashSet<_> = std::iter::once(x.clone()).collect();
        map.finish_try_finally(&writes_x);
        assert!(
            !map.has_narrowing(&x),
            "finally write invalidates normal-exit x"
        );
        assert!(map.try_stack.is_empty());

        // 3. Finally writes x and re-asserts NotNull: stale pre-finally IsType
        //    is dropped while finally's NotNull reaches the continuation.
        let int_ty = Type::new_primitive(_db.db(), PrimitiveType::Int);
        map.begin_try();
        map.narrow_target(x.clone(), Narrowing::IsType(int_ty));
        map.finish_try_body(false, &empty);
        map.begin_try_finally();
        map.clear_target(&x);
        map.narrow_target(x.clone(), Narrowing::NotNull);
        map.finish_try_finally(&writes_x);
        assert_eq!(
            map.layers
                .last()
                .unwrap()
                .narrowings
                .get(&x)
                .map(|v| v.as_slice()),
            Some(&[Narrowing::NotNull][..]),
            "stale IsType from try body must be dropped when finally overwrites x"
        );
        assert!(map.try_stack.is_empty());
    }
}
