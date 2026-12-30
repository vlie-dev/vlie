// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod conditions;
mod facts;
mod join;
mod loops;
pub(crate) use vlie_hir::LoopJump;
mod writes;
use facts::is_null_expr;
pub use facts::type_excludes_null;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use vlie_hir::{BindingId, ExprId};
pub(crate) use vlie_hir::{NarrowTarget, Narrowing};
use vlie_salsa::Db;
use vlie_types::{Type, TypeKind};

use crate::subtype_checker::SubtypeChecker;

pub(crate) use self::conditions::{
    equality_non_null_subject, expr_never_completes, extract_narrowings,
};
pub(crate) use self::facts::{
    NarrowingVec, bool_literal, elvis_non_null_facts, excludes_null, is_non_null_bool,
    non_null_facts, place_read, resolve_local, type_facts,
};
pub(crate) use self::join::common_facts;
pub(crate) use self::writes::{
    CaptureValueSnapshot, CapturedLocals, LocalRead, collect_assigned_targets,
    completed_capture_relation, compute_captured_mutated_locals,
};

/// Facts implied by the value of a local variable at the current flow point.
///
/// Mirrors K2 dataflow implications: a Boolean `val` carries the condition
/// facts of its initializer (`on_true`/`on_false`), a `val` initialized from a
/// safe call, safe cast, or contract call carries its `on_not_null`/`on_null`
/// facts, and an untyped local alias (`val a = x`) forwards type checks to the
/// aliased stable place (`alias_of`). Writes to any implicated target drop
/// those facts in [`RefinementLayer::clear_target`].
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct VariableImplications<'db> {
    pub(crate) on_true: NarrowingVec<'db>,
    pub(crate) on_false: NarrowingVec<'db>,
    pub(crate) on_not_null: NarrowingVec<'db>,
    pub(crate) on_null: NarrowingVec<'db>,
    pub(crate) alias_of: Option<NarrowTarget<'db>>,
}

impl<'db> VariableImplications<'db> {
    pub(crate) fn is_empty(&self) -> bool {
        self.on_true.is_empty()
            && self.on_false.is_empty()
            && self.on_not_null.is_empty()
            && self.on_null.is_empty()
            && self.alias_of.is_none()
    }

    fn clear_written(&mut self, target: &NarrowTarget<'db>) {
        let keeps = |(place, _): &(NarrowTarget<'db>, Narrowing<'db>)| !place.is_within(target);
        self.on_true.retain(keeps);
        self.on_false.retain(keeps);
        self.on_not_null.retain(keeps);
        self.on_null.retain(keeps);
        if self
            .alias_of
            .as_ref()
            .is_some_and(|place| place.is_within(target))
        {
            self.alias_of = None;
        }
    }

    fn extend_from(&mut self, other: &Self) {
        let extend_unique = |dst: &mut NarrowingVec<'db>, src: &NarrowingVec<'db>| {
            for fact in src {
                if !dst.contains(fact) {
                    dst.push(fact.clone());
                }
            }
        };
        extend_unique(&mut self.on_true, &other.on_true);
        extend_unique(&mut self.on_false, &other.on_false);
        extend_unique(&mut self.on_not_null, &other.on_not_null);
        extend_unique(&mut self.on_null, &other.on_null);
        if self.alias_of.is_none() {
            self.alias_of = other.alias_of.clone();
        }
    }
}

/// One scope level's narrowings: a map from target to the narrowings active
/// at this layer.
#[derive(Clone, Default)]
pub(crate) struct RefinementLayer<'db> {
    narrowings: FxHashMap<NarrowTarget<'db>, SmallVec<[Narrowing<'db>; 2]>>,
    /// The other places that hold the value a place holds, both ways round.
    aliases: FxHashMap<NarrowTarget<'db>, SmallVec<[NarrowTarget<'db>; 2]>>,
    /// Value-derived implications attached to local bindings in this layer.
    implications: FxHashMap<BindingId<'db>, VariableImplications<'db>>,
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
    /// a write to `a` changes what `a.b` reads and invalidates stored local
    /// implications referencing `a` or its members.
    fn clear_target(&mut self, target: &NarrowTarget<'db>) {
        self.narrowings.remove(target);
        self.clear_dependent_targets(target);
    }

    fn clear_dependent_targets(&mut self, target: &NarrowTarget<'db>) {
        if self
            .narrowings
            .keys()
            .any(|place| matches!(place, NarrowTarget::Qualified { .. }))
        {
            self.narrowings
                .retain(|place, _| place == target || !place.is_within(target));
        }
        // A written place no longer holds the value the others do.
        self.aliases.retain(|place, _| !place.is_within(target));
        self.aliases.retain(|_, others| {
            others.retain(|other| !other.is_within(target));
            !others.is_empty()
        });
        if !self.implications.is_empty() {
            if let NarrowTarget::Local(binding) = target {
                self.implications.remove(binding);
            }
            self.implications.retain(|_, imp| {
                imp.clear_written(target);
                !imp.is_empty()
            });
        }
    }

    fn push_fact(&mut self, target: NarrowTarget<'db>, fact: Narrowing<'db>) {
        for other in self.aliases.get(&target).into_iter().flatten() {
            let facts = self.narrowings.entry(other.clone()).or_default();
            if !facts.contains(&fact) {
                facts.push(fact.clone());
            }
        }
        let facts = self.narrowings.entry(target).or_default();
        if !facts.contains(&fact) {
            facts.push(fact);
        }
    }

    /// Record that `target` now holds the value `source` does, so what is
    /// known of either is known of both.
    fn link(&mut self, target: &NarrowTarget<'db>, source: &NarrowTarget<'db>) {
        let mut class: SmallVec<[NarrowTarget<'db>; 4]> = SmallVec::new();
        for place in [target, source] {
            for member in
                std::iter::once(place).chain(self.aliases.get(place).into_iter().flatten())
            {
                if !class.contains(member) {
                    class.push(member.clone());
                }
            }
        }
        let mut facts: SmallVec<[Narrowing<'db>; 4]> = SmallVec::new();
        for member in &class {
            for fact in self.narrowings.get(member).into_iter().flatten() {
                if !facts.contains(fact) {
                    facts.push(fact.clone());
                }
            }
        }
        for member in &class {
            if !facts.is_empty() {
                let own = self.narrowings.entry(member.clone()).or_default();
                for fact in &facts {
                    if !own.contains(fact) {
                        own.push(fact.clone());
                    }
                }
            }
            let others = class
                .iter()
                .filter(|other| *other != member)
                .cloned()
                .collect();
            self.aliases.insert(member.clone(), others);
        }
    }

    fn overlay(&mut self, other: &RefinementLayer<'db>) {
        if other.unreachable {
            self.unreachable = true;
        }
        for (target, facts) in &other.narrowings {
            let entry = self.narrowings.entry(target.clone()).or_default();
            for fact in facts {
                if !entry.contains(fact) {
                    entry.push(fact.clone());
                }
            }
        }
        for (place, others) in &other.aliases {
            let entry = self.aliases.entry(place.clone()).or_default();
            for alias in others {
                if !entry.contains(alias) {
                    entry.push(alias.clone());
                }
            }
        }
        for (&binding, imp) in &other.implications {
            self.implications
                .entry(binding)
                .or_default()
                .extend_from(imp);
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
    db: &'db dyn Db,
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
    pub(crate) fn new(db: &'db dyn Db, view: vlie_def::ClassViewKey<'db>) -> Self {
        TypeRefinementMap {
            db,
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
            layer.push_fact(target, narrowing);
        }
    }

    /// Record that `target` holds the value `source` does from here on.
    pub(crate) fn alias(&mut self, target: &NarrowTarget<'db>, source: &NarrowTarget<'db>) {
        if let Some(layer) = self.layers.last_mut() {
            layer.link(target, source);
        }
    }

    /// Record value-derived implications for `binding` in the current layer.
    pub(crate) fn record_implications(
        &mut self,
        binding: BindingId<'db>,
        implications: VariableImplications<'db>,
    ) {
        if implications.is_empty() {
            return;
        }
        if let Some(layer) = self.layers.last_mut() {
            layer.implications.insert(binding, implications);
        }
    }

    /// Active implications for `binding` in the current layer, if any.
    pub(crate) fn implications(
        &self,
        binding: BindingId<'db>,
    ) -> Option<&VariableImplications<'db>> {
        self.layers.last()?.implications.get(&binding)
    }

    /// Clear all narrowings for `target`.
    pub(crate) fn clear_target(&mut self, target: &NarrowTarget<'db>) {
        for layer in &mut self.layers {
            layer.clear_target(target);
        }
    }

    /// Clear reads through a captured local that may change, preserving its
    /// own candidate facts for the capture stability check.
    pub(crate) fn clear_dependent_targets(&mut self, target: &NarrowTarget<'db>) {
        for layer in &mut self.layers {
            layer.clear_dependent_targets(target);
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

    /// Whether a fact about an implicit receiver itself is in force.
    pub(crate) fn narrows_receivers(&self) -> bool {
        self.layers.last().is_some_and(|layer| {
            layer
                .narrowings
                .keys()
                .any(|target| matches!(target, NarrowTarget::Receiver(_)))
        })
    }

    /// What the current layer proves `target` isn't: the types its tests
    /// excluded and the values it compared unequal to.
    pub(crate) fn exclusions(&self, target: &NarrowTarget<'db>) -> Vec<Narrowing<'db>> {
        self.layers
            .last()
            .and_then(|layer| layer.narrowings.get(target))
            .into_iter()
            .flatten()
            .filter(|fact| matches!(fact, Narrowing::IsNotType(_) | Narrowing::NotEqualTo(_)))
            .cloned()
            .collect()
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
    /// test or a comparison that failed names no type, so it casts nothing.
    pub(crate) fn narrows(&self, binding: BindingId<'db>) -> bool {
        self.layers.last().is_some_and(|layer| {
            layer
                .narrowings
                .get(&NarrowTarget::Local(binding))
                .is_some_and(|narrowings| {
                    narrowings.iter().any(|narrowing| {
                        !matches!(
                            narrowing,
                            Narrowing::IsNotType(_) | Narrowing::NotEqualTo(_)
                        )
                    })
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

    /// Merge the guarantees from two reachable branches using the same join
    /// as alternative condition outcomes.
    ///
    /// Returns a new layer representing the merge point.
    pub(crate) fn merge_layers(
        db: &'db dyn Db,
        view: vlie_def::ClassViewKey<'db>,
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
                        let common = join::join_narrowings(db, view, then_ns, else_ns);
                        if !common.is_empty() {
                            merged.narrowings.insert(target.clone(), common);
                        }
                    }
                }
                for (place, then_others) in &then_layer.aliases {
                    let Some(else_others) = else_l.aliases.get(place) else {
                        continue;
                    };
                    let common: SmallVec<_> = then_others
                        .iter()
                        .filter(|other| else_others.contains(other))
                        .cloned()
                        .collect();
                    if !common.is_empty() {
                        merged.aliases.insert(place.clone(), common);
                    }
                }
                if !then_layer.implications.is_empty() && !else_l.implications.is_empty() {
                    for (&binding, then_imp) in &then_layer.implications {
                        let Some(else_imp) = else_l.implications.get(&binding) else {
                            continue;
                        };
                        let joined = VariableImplications {
                            on_true: join::common_facts_with(
                                db,
                                view,
                                &then_imp.on_true,
                                &else_imp.on_true,
                            ),
                            on_false: join::common_facts_with(
                                db,
                                view,
                                &then_imp.on_false,
                                &else_imp.on_false,
                            ),
                            on_not_null: join::common_facts_with(
                                db,
                                view,
                                &then_imp.on_not_null,
                                &else_imp.on_not_null,
                            ),
                            on_null: join::common_facts_with(
                                db,
                                view,
                                &then_imp.on_null,
                                &else_imp.on_null,
                            ),
                            alias_of: if then_imp.alias_of == else_imp.alias_of {
                                then_imp.alias_of.clone()
                            } else {
                                None
                            },
                        };
                        if !joined.is_empty() {
                            merged.implications.insert(binding, joined);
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

    /// Whether the current flow has no normal continuation.
    pub(crate) fn is_unreachable(&self) -> bool {
        self.layers.last().is_some_and(|layer| layer.unreachable)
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

    /// Join a possibly skipped region with its entry. A fact survives if it
    /// still holds after any writes on the path through the region.
    pub(crate) fn join_saved(&mut self) {
        let entry = self.pop_saved();
        let joined = Self::merge_layers(self.db, self.view, &entry, self.layers.last());
        self.replace_top(joined);
    }

    /// Fold the paths on which the next link of a safe-call chain doesn't run
    /// into the saved ones, which leave the chain with the facts so far.
    pub(crate) fn skip_safe_call_link(&mut self) {
        let skipped = self.pop_saved();
        self.push_saved(Self::merge_layers(
            self.db,
            self.view,
            &skipped,
            self.layers.last(),
        ));
    }

    /// Leave the safe call `call`: join its last selector's exit with the
    /// paths that skipped a link, and keep the facts the join loses for
    /// [`non_null_facts`].
    pub(crate) fn join_safe_call(&mut self, call: ExprId<'db>) {
        let skipped = self.pop_saved();
        let ran = self.layers.last_mut().map(std::mem::take);
        let joined = Self::merge_layers(self.db, self.view, &skipped, ran.as_ref());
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
        self.push_saved(Self::merge_layers(
            self.db,
            self.view,
            &exits,
            self.layers.last(),
        ));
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
                Some(prev) => Self::merge_layers(self.db, self.view, &prev, Some(&catch_exit)),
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
            Some(normal) => {
                Self::merge_layers(self.db, self.view, normal, Some(&state.finally_exceptional))
            }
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
        let exit = state.normal_exit.unwrap_or_else(|| {
            let mut exit = state.finally_exceptional;
            exit.unreachable = true;
            exit
        });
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
        Narrowing::IsNotType(_) | Narrowing::NotEqualTo(_) | Narrowing::Null => ty,
        Narrowing::IsType(narrow_ty) => {
            // Both components describe the same instance, so a non-null
            // Kotlin type test or cast also makes the original type non-null.
            let ty = if crate::kotlin_view::is_kotlin(view)
                && type_excludes_null(db, view, *narrow_ty)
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
                // Produce an intersection as the narrowed type, keeping it
                // nullable when both components accept null (SPC-0560).
                let nullability = if ty.nullability(db) == vlie_types::Nullability::Nullable
                    && narrow_ty.nullability(db) == vlie_types::Nullability::Nullable
                {
                    vlie_types::Nullability::Nullable
                } else {
                    vlie_types::Nullability::NotNull
                };
                Type::new(
                    db,
                    TypeKind::Intersection(Box::new([ty, *narrow_ty])),
                    nullability,
                )
            }
        }
    }
}

#[cfg(test)]
mod tests;
