// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod aliases;
mod conditions;
mod facts;
mod graph;
pub(crate) use graph::FlowNodeId;
use graph::RefinementGraph;
mod join;
mod loops;
pub(crate) use vlie_hir::LoopJump;
mod writes;
use facts::is_null_expr;
pub use facts::type_excludes_null;

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use vlie_hir::{BindingId, ExprId};
pub(crate) use vlie_hir::{NarrowTarget, Narrowing};
use vlie_salsa::Db;
use vlie_types::{Type, TypeKind};

pub(crate) use self::conditions::{
    equality_non_null_subject, extract_narrowings, is_non_null_equality_literal, is_null_only_type,
    is_null_value, null_comparison_subject,
};
pub(crate) use self::facts::{
    NarrowingVec, bool_literal, elvis_non_null_facts, excludes_null, is_non_null_bool,
    non_null_facts, place_read, resolve_local, type_facts,
};
pub use self::join::checker_for;
pub(crate) use self::join::common_facts;
pub(crate) use self::writes::{
    CaptureValueSnapshot, CapturedLocals, LocalRead, collect_assigned_targets,
    collect_loop_assigned_targets, completed_capture_relation, compute_captured_mutated_locals,
};

/// Facts implied by the value of a local variable at the current flow point.
///
/// Mirrors K2 dataflow implications: a Boolean `val` carries the condition
/// facts of its initializer (`on_true`/`on_false`), a `val` initialized from a
/// safe call, safe cast, or contract call carries its `on_not_null`/`on_null`
/// facts. Implications belong to the value represented by the place.
/// Writes to any implicated target drop
/// those facts in [`FlowFacts::clear_target`].
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct VariableImplications<'db> {
    pub(crate) on_true: NarrowingVec<'db>,
    pub(crate) on_false: NarrowingVec<'db>,
    pub(crate) on_not_null: NarrowingVec<'db>,
    pub(crate) on_null: NarrowingVec<'db>,
}

impl<'db> VariableImplications<'db> {
    pub(crate) fn is_empty(&self) -> bool {
        self.on_true.is_empty()
            && self.on_false.is_empty()
            && self.on_not_null.is_empty()
            && self.on_null.is_empty()
    }

    fn depends_on(&self, target: &NarrowTarget<'db>) -> bool {
        [
            &self.on_true,
            &self.on_false,
            &self.on_not_null,
            &self.on_null,
        ]
        .into_iter()
        .flatten()
        .any(|(place, _)| place.is_within(target))
    }

    fn clear_written(&mut self, target: &NarrowTarget<'db>) {
        let keeps = |(place, _): &(NarrowTarget<'db>, Narrowing<'db>)| !place.is_within(target);
        self.on_true.retain(keeps);
        self.on_false.retain(keeps);
        self.on_not_null.retain(keeps);
        self.on_null.retain(keeps);
    }

    fn map_targets(&mut self, map: &impl Fn(&NarrowTarget<'db>) -> Option<NarrowTarget<'db>>) {
        for facts in [
            &mut self.on_true,
            &mut self.on_false,
            &mut self.on_not_null,
            &mut self.on_null,
        ] {
            facts.retain_mut(|(place, _)| {
                if let Some(mapped) = map(place) {
                    *place = mapped;
                    true
                } else {
                    false
                }
            });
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
    }
}

/// One scope level's narrowings: a map from target to the narrowings active
/// at this layer.
#[derive(Clone, Default)]
pub(crate) struct FlowFacts<'db> {
    narrowings: Arc<FxHashMap<NarrowTarget<'db>, SmallVec<[Narrowing<'db>; 2]>>>,
    /// Directed value identity, shared by type facts and implications.
    aliases: Arc<aliases::Aliases<'db>>,
    /// Value-derived implications attached to local bindings in this layer.
    implications: Arc<FxHashMap<NarrowTarget<'db>, VariableImplications<'db>>>,
}

impl<'db> FlowFacts<'db> {
    pub(crate) fn clear_targets(&mut self, targets: &FxHashSet<NarrowTarget<'db>>) {
        for target in targets {
            self.clear_target(target);
        }
    }

    /// Drop the facts about `target` and about every place read through it:
    /// a write to `a` changes what `a.b` reads and invalidates stored local
    /// implications referencing `a` or its members.
    fn clear_target(&mut self, target: &NarrowTarget<'db>) {
        // A write to a local replaces its value. A write through an alias
        // changes the property of the object shared with its representative.
        let written = if target.path_len() == 0 {
            target.clone()
        } else {
            self.aliases.representative(target)
        };
        let replacements = if self.aliases.affects(&written) {
            Arc::make_mut(&mut self.aliases).detach(&written)
        } else {
            FxHashMap::default()
        };
        if replacements.is_empty() {
            if self
                .narrowings
                .keys()
                .any(|place| place.is_within(&written))
            {
                Arc::make_mut(&mut self.narrowings).retain(|place, _| !place.is_within(&written));
            }
            if self
                .implications
                .iter()
                .any(|(place, imp)| place.is_within(&written) || imp.depends_on(&written))
            {
                Arc::make_mut(&mut self.implications).retain(|place, imp| {
                    imp.clear_written(&written);
                    !place.is_within(&written) && !imp.is_empty()
                });
            }
            return;
        }
        let remap = |place: &NarrowTarget<'db>| {
            if !place.is_within(&written) {
                return Some(place.clone());
            }
            replacements
                .iter()
                .filter(|(old, _)| place.is_within(old))
                .max_by_key(|(old, _)| old.path_len())
                .and_then(|(old, new)| place.replace_prefix(old, new.clone()))
        };
        let narrowings = Arc::make_mut(&mut self.narrowings);
        let old_narrowings = std::mem::take(narrowings);
        for (place, facts) in old_narrowings {
            if let Some(key) = remap(&place) {
                let entry = narrowings.entry(key).or_default();
                for fact in facts {
                    if !entry.contains(&fact) {
                        entry.push(fact);
                    }
                }
            }
        }
        let implications = Arc::make_mut(&mut self.implications);
        let old_implications = std::mem::take(implications);
        for (place, mut imp) in old_implications {
            if let Some(key) = remap(&place) {
                imp.map_targets(&remap);
                if !imp.is_empty() {
                    implications.entry(key).or_default().extend_from(&imp);
                }
            }
        }
    }

    fn clear_dependent_targets(&mut self, target: &NarrowTarget<'db>) {
        if self.aliases.is_alias(target) {
            let representative = self.aliases.representative(target);
            // Copy the representative's own narrowings onto `target` before
            // detaching so `target` keeps its own facts for the capture
            // stability check (while value-derived implications on `target`
            // are still cleared below because a closure reassignment can break
            // them, leaving the representative's implications intact).
            let narrowings = self.narrowings.get(&representative).cloned();
            drop(Arc::make_mut(&mut self.aliases).detach_for_closure(target));
            let detached = self.aliases.representative(target);
            if detached != representative
                && let Some(facts) = narrowings
            {
                let entry = Arc::make_mut(&mut self.narrowings)
                    .entry(detached)
                    .or_default();
                for fact in facts {
                    if !entry.contains(&fact) {
                        entry.push(fact);
                    }
                }
            }
        }
        let target = self.aliases.representative(target);
        if self
            .narrowings
            .keys()
            .any(|place| place != &target && place.is_within(&target))
        {
            Arc::make_mut(&mut self.narrowings)
                .retain(|place, _| place == &target || !place.is_within(&target));
        }
        if self
            .implications
            .iter()
            .any(|(place, imp)| place.is_within(&target) || imp.depends_on(&target))
        {
            Arc::make_mut(&mut self.implications).retain(|place, imp| {
                imp.clear_written(&target);
                !place.is_within(&target) && !imp.is_empty()
            });
        }
    }

    fn push_fact(&mut self, target: &NarrowTarget<'db>, fact: Narrowing<'db>) {
        let target = self.aliases.representative(target);
        let facts = Arc::make_mut(&mut self.narrowings)
            .entry(target)
            .or_default();
        if !facts.contains(&fact) {
            facts.push(fact);
        }
    }

    /// Record that `target` now holds the value `source` does.
    fn link(&mut self, db: &'db dyn Db, target: &NarrowTarget<'db>, source: &NarrowTarget<'db>) {
        let target = self.aliases.representative(target);
        let representative = self.aliases.representative(source);
        if representative.is_within(&target) || target.is_within(&representative) {
            return;
        }
        let changed = Arc::make_mut(&mut self.aliases).link(target, &representative);
        let depends_on_change =
            |place: &NarrowTarget<'db>| changed.iter().any(|prefix| place.is_within(prefix));
        let mut affected: Vec<_> = self
            .narrowings
            .keys()
            .filter(|place| depends_on_change(place))
            .cloned()
            .collect();
        affected.sort_by(|a, b| crate::context::cmp_narrow_target(db, a, b));
        for place in affected {
            if let Some(facts) = Arc::make_mut(&mut self.narrowings).remove(&place) {
                for fact in facts {
                    self.push_fact(&place, fact);
                }
            }
        }
        let mut affected: Vec<_> = self
            .implications
            .keys()
            .filter(|place| depends_on_change(place))
            .cloned()
            .collect();
        affected.sort_by(|a, b| crate::context::cmp_narrow_target(db, a, b));
        for place in affected {
            if let Some(imp) = Arc::make_mut(&mut self.implications).remove(&place) {
                Arc::make_mut(&mut self.implications)
                    .entry(self.aliases.representative(&place))
                    .or_default()
                    .extend_from(&imp);
            }
        }
        if self
            .implications
            .values()
            .any(|imp| changed.iter().any(|prefix| imp.depends_on(prefix)))
        {
            for imp in Arc::make_mut(&mut self.implications).values_mut() {
                imp.map_targets(&|place| Some(self.aliases.representative(place)));
            }
        }
    }

    fn overlay(&mut self, db: &'db dyn Db, other: &FlowFacts<'db>) {
        for (place, representative) in other.aliases.ordered() {
            self.link(db, place, representative);
        }
        for place in other.aliases.closure_detached() {
            if !self.aliases.is_alias(place) {
                Arc::make_mut(&mut self.aliases).mark_closure_detached(place.clone());
            }
        }
        let mut narrowings: Vec<_> = other.narrowings.iter().collect();
        narrowings.sort_by(|(a, _), (b, _)| crate::context::cmp_narrow_target(db, a, b));
        for (target, facts) in narrowings {
            for fact in facts {
                self.push_fact(target, fact.clone());
            }
        }
        let mut implications: Vec<_> = other.implications.iter().collect();
        implications.sort_by(|(a, _), (b, _)| crate::context::cmp_narrow_target(db, a, b));
        for (place, imp) in implications {
            let mut imp = imp.clone();
            imp.map_targets(&|target| Some(self.aliases.representative(target)));
            Arc::make_mut(&mut self.implications)
                .entry(self.aliases.representative(place))
                .or_default()
                .extend_from(&imp);
        }
    }
}

/// Per-`try` refinement state tracked across the non-recursive walk.
///
/// Separates normal completion (body joined with non-diverging catches) from
/// exceptional entry into catches (`entry \ writes(body)`) and into `finally`
/// (`entry \ writes(body) \ union(writes(catches))`).
#[derive(Clone, Copy)]
struct PendingTryEdges<'db> {
    owner: ExprId<'db>,
    normal_exit: Option<FlowNodeId>,
    catch_entry: FlowNodeId,
    finally_exceptional: FlowNodeId,
}

/// O(1) persistent checkpoint of `InferenceFlow` for speculative call trials.
pub(crate) struct RefinementCheckpoint<'db> {
    nodes_len: usize,
    current: FlowNodeId,
    current_facts: FlowFacts<'db>,
    pending_len: usize,
    try_regions_len: usize,
    loop_regions_len: usize,
    #[cfg(debug_assertions)]
    points_len: usize,
    #[cfg(debug_assertions)]
    nonlocal_loop_jumps_len: usize,
}

/// The graph of value facts built as the Java and Kotlin inference walk
/// attributes a body. Its edges retain the persistent flow of their source;
/// a merge derives its facts from the reachable incoming edges.
pub(crate) struct InferenceFlow<'db> {
    db: &'db dyn Db,
    graph: RefinementGraph<'db>,
    /// The class view a narrowing's subtype check reads library classes
    /// through (ADR-0620).
    view: vlie_def::ClassViewKey<'db>,
}

impl<'db> InferenceFlow<'db> {
    /// Capture an O(1) persistent checkpoint of the active flow state so a
    /// rejected speculative call trial can roll back without cloning flow maps.
    pub(crate) fn checkpoint(&self) -> RefinementCheckpoint<'db> {
        RefinementCheckpoint {
            nodes_len: self.graph.nodes.len(),
            current: self.graph.current,
            current_facts: self.graph.current().clone(),
            pending_len: self.graph.pending.len(),
            try_regions_len: self.graph.try_regions.len(),
            loop_regions_len: self.graph.loop_regions.len(),
            #[cfg(debug_assertions)]
            points_len: self.graph.points.len(),
            #[cfg(debug_assertions)]
            nonlocal_loop_jumps_len: self.graph.nonlocal_loop_jumps.len(),
        }
    }

    /// Restore the flow state captured by `Self::checkpoint` in O(1) time.
    pub(crate) fn restore(&mut self, checkpoint: RefinementCheckpoint<'db>) {
        #[cfg(debug_assertions)]
        {
            debug_assert_eq!(self.graph.points.len(), checkpoint.points_len);
            debug_assert_eq!(
                self.graph.nonlocal_loop_jumps.len(),
                checkpoint.nonlocal_loop_jumps_len
            );
        }
        self.graph.nodes.truncate(checkpoint.nodes_len);
        self.graph.current = checkpoint.current;
        *self.graph.current_mut() = checkpoint.current_facts;
        self.graph.pending.truncate(checkpoint.pending_len);
        self.graph.try_regions.truncate(checkpoint.try_regions_len);
        self.graph
            .loop_regions
            .truncate(checkpoint.loop_regions_len);
    }

    #[cfg(test)]
    pub(crate) fn new(db: &'db dyn Db, view: vlie_def::ClassViewKey<'db>) -> Self {
        Self::with_skeleton(db, view, Arc::new(vlie_hir::flow::FlowSkeleton::default()))
    }

    /// Start inference from the shared, type-free structural graph.
    pub(crate) fn with_skeleton(
        db: &'db dyn Db,
        view: vlie_def::ClassViewKey<'db>,
        skeleton: Arc<vlie_hir::flow::FlowSkeleton<'db>>,
    ) -> Self {
        InferenceFlow {
            db,
            graph: RefinementGraph::new(skeleton),
            view,
        }
    }

    /// Record a narrowing for an arbitrary [`NarrowTarget`] in the current layer.
    pub(crate) fn narrow_target(&mut self, target: &NarrowTarget<'db>, narrowing: Narrowing<'db>) {
        self.graph.current_mut().push_fact(target, narrowing);
    }

    /// Record that `target` holds the value `source` does from here on.
    pub(crate) fn alias(&mut self, target: &NarrowTarget<'db>, source: &NarrowTarget<'db>) {
        self.graph.current_mut().link(self.db, target, source);
    }

    /// Place that currently represents the value of `target`.
    pub(crate) fn representative(&self, target: &NarrowTarget<'db>) -> NarrowTarget<'db> {
        self.graph.current().aliases.representative(target)
    }

    /// Whether this place is a local copy of another value.
    pub(crate) fn is_alias(&self, target: &NarrowTarget<'db>) -> bool {
        self.graph.current().aliases.is_alias(target)
    }

    /// Whether this place is a local copy of another value or was detached
    /// from its alias class only by a closure write.
    pub(crate) fn is_alias_or_closure_detached(&self, target: &NarrowTarget<'db>) -> bool {
        self.graph
            .current()
            .aliases
            .is_alias_or_closure_detached(target)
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
        {
            let layer = self.graph.current_mut();
            let key = layer.aliases.representative(&NarrowTarget::Local(binding));
            let mut implications = implications;
            implications.map_targets(&|place| Some(layer.aliases.representative(place)));
            Arc::make_mut(&mut layer.implications)
                .entry(key)
                .or_default()
                .extend_from(&implications);
        }
    }

    /// Active implications for `binding` in the current layer, if any.
    #[cfg(test)]
    pub(crate) fn implications(
        &self,
        binding: BindingId<'db>,
    ) -> Option<&VariableImplications<'db>> {
        self.implications_for(&NarrowTarget::Local(binding))
    }

    /// Implications of the value represented by `place`.
    pub(crate) fn implications_for(
        &self,
        place: &NarrowTarget<'db>,
    ) -> Option<&VariableImplications<'db>> {
        let layer = self.graph.current();
        layer.implications.get(&layer.aliases.representative(place))
    }

    /// Clear all narrowings for `target`.
    pub(crate) fn clear_target(&mut self, target: &NarrowTarget<'db>) {
        self.graph.current_mut().clear_target(target);
    }

    /// Clear reads through a captured local that may change, preserving its
    /// own candidate facts for the capture stability check.
    pub(crate) fn clear_dependent_targets(&mut self, target: &NarrowTarget<'db>) {
        self.graph.current_mut().clear_dependent_targets(target);
    }

    /// Value identity in creation order, for the bodies of declared classes.
    pub(crate) fn value_aliases(&self) -> vlie_hir::ValueAliases<'db> {
        self.graph
            .current()
            .aliases
            .ordered()
            .into_iter()
            .map(|(place, rep)| (place.clone(), rep.clone()))
            .collect()
    }

    /// The facts in force, each with the place it is about.
    pub(crate) fn facts(&self) -> impl Iterator<Item = (NarrowTarget<'db>, Narrowing<'db>)> + '_ {
        self.graph
            .current()
            .narrowings
            .iter()
            .flat_map(|(target, facts)| facts.iter().map(|fact| (target.clone(), fact.clone())))
    }

    /// Persistent facts at an expression's normal exit, independent of
    /// any deferred attribution performed after that exit.
    pub(crate) fn normal_exit_facts(
        &self,
        expr: ExprId<'db>,
    ) -> Option<(vlie_hir::Facts<'db>, vlie_hir::ValueAliases<'db>)> {
        use vlie_hir::{HirNode, flow::FlowPoint};
        let point = *self
            .graph
            .points
            .get(&FlowPoint::Exit(HirNode::Expr(expr)))?;
        if !self.graph.reaches(point) {
            return None;
        }
        let layer = self.graph.facts(point);
        let facts = layer
            .narrowings
            .iter()
            .flat_map(|(target, facts)| facts.iter().map(|fact| (target.clone(), fact.clone())))
            .collect();
        let aliases = layer
            .aliases
            .ordered()
            .into_iter()
            .map(|(place, rep)| (place.clone(), rep.clone()))
            .collect();
        Some((facts, aliases))
    }

    /// Whether `target` has any active narrowing in the current layer.
    pub(crate) fn has_narrowing(&self, target: &NarrowTarget<'db>) -> bool {
        let layer = self.graph.current();
        layer
            .narrowings
            .contains_key(&layer.aliases.representative(target))
    }

    /// Whether `target` has an active type-test (`is T`) narrowing in the
    /// current layer, excluding `NotNull`-only narrowings such as a safe call's
    /// receiver non-null assumption.
    pub(crate) fn has_type_narrowing(&self, target: &NarrowTarget<'db>) -> bool {
        let layer = self.graph.current();
        layer
            .narrowings
            .get(&layer.aliases.representative(target))
            .is_some_and(|facts| facts.iter().any(|f| matches!(f, Narrowing::IsType(_))))
    }

    /// Whether a fact about an implicit receiver itself is in force.
    pub(crate) fn narrows_receivers(&self) -> bool {
        self.graph
            .current()
            .narrowings
            .keys()
            .any(|target| matches!(target, NarrowTarget::Receiver(_)))
    }

    /// What the current layer proves `target` isn't: the types its tests
    /// excluded and the values it compared unequal to.
    pub(crate) fn exclusions(&self, target: &NarrowTarget<'db>) -> Vec<Narrowing<'db>> {
        let layer = self.graph.current();
        layer
            .narrowings
            .get(&layer.aliases.representative(target))
            .into_iter()
            .flatten()
            .filter(|fact| matches!(fact, Narrowing::IsNotType(_) | Narrowing::NotEqualTo(_)))
            .cloned()
            .collect()
    }

    /// The facts of the current layer.
    pub(crate) fn top(&self) -> FlowNodeId {
        self.graph.current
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
        let layer = self.graph.current();
        layer
            .narrowings
            .get(&layer.aliases.representative(&NarrowTarget::Local(binding)))
            .is_some_and(|narrowings| {
                narrowings.iter().any(|narrowing| {
                    !matches!(
                        narrowing,
                        Narrowing::IsNotType(_) | Narrowing::NotEqualTo(_)
                    )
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
        self.narrowed_type_in(self.graph.current, target, base_type, db)
    }

    /// [`narrowed_type_target`](Self::narrowed_type_target) under the facts of
    /// `layer`, a snapshot of an earlier point.
    pub(crate) fn narrowed_type_in(
        &self,
        point: FlowNodeId,
        target: &NarrowTarget<'db>,
        base_type: Type<'db>,
        db: &'db dyn Db,
    ) -> Type<'db> {
        let layer = self.graph.facts(point);
        let Some(narrowings) = layer.narrowings.get(&layer.aliases.representative(target)) else {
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
    #[cfg(test)]
    pub(crate) fn merge_facts(
        db: &'db dyn Db,
        view: vlie_def::ClassViewKey<'db>,
        then_layer: &FlowFacts<'db>,
        else_layer: Option<&FlowFacts<'db>>,
    ) -> FlowFacts<'db> {
        Self::merge_facts_with_ancestor(db, view, then_layer, else_layer, None)
    }

    /// Join persistent facts, retaining surviving alias classes from the
    /// nearest common ancestor of the two flows.
    pub(crate) fn merge_facts_with_ancestor(
        db: &'db dyn Db,
        view: vlie_def::ClassViewKey<'db>,
        then_layer: &FlowFacts<'db>,
        else_layer: Option<&FlowFacts<'db>>,
        ancestor: Option<&FlowFacts<'db>>,
    ) -> FlowFacts<'db> {
        match else_layer {
            None => FlowFacts::default(),
            Some(else_l)
                if Arc::ptr_eq(&then_layer.narrowings, &else_l.narrowings)
                    && Arc::ptr_eq(&then_layer.aliases, &else_l.aliases)
                    && Arc::ptr_eq(&then_layer.implications, &else_l.implications) =>
            {
                then_layer.clone()
            }
            Some(else_l) => {
                let aliases = if Arc::ptr_eq(&then_layer.aliases, &else_l.aliases) {
                    Arc::clone(&then_layer.aliases)
                } else {
                    Arc::new(then_layer.aliases.join(
                        &else_l.aliases,
                        ancestor.map(|layer| layer.aliases.as_ref()),
                    ))
                };
                let mut merged = FlowFacts {
                    aliases,
                    ..FlowFacts::default()
                };
                let mut places: FxHashSet<_> = then_layer
                    .narrowings
                    .keys()
                    .chain(then_layer.implications.keys())
                    .flat_map(|place| then_layer.aliases.places_for(place))
                    .chain(
                        else_l
                            .narrowings
                            .keys()
                            .chain(else_l.implications.keys())
                            .flat_map(|place| else_l.aliases.places_for(place)),
                    )
                    .collect();
                for (place, _) in then_layer
                    .aliases
                    .ordered()
                    .into_iter()
                    .chain(else_l.aliases.ordered())
                {
                    places.insert(place.clone());
                }
                let mut places: Vec<_> = places.into_iter().collect();
                places.sort_by(|a, b| crate::context::cmp_narrow_target(db, a, b));
                let mut seen_merged_keys = FxHashSet::default();
                for target in places {
                    let key = merged.aliases.representative(&target);
                    if !seen_merged_keys.insert(key.clone()) {
                        continue;
                    }
                    let left = then_layer.aliases.representative(&target);
                    let right = else_l.aliases.representative(&target);
                    if let (Some(then_ns), Some(else_ns)) = (
                        then_layer.narrowings.get(&left),
                        else_l.narrowings.get(&right),
                    ) {
                        let common = join::join_narrowings(db, view, then_ns, else_ns);
                        if !common.is_empty() {
                            Arc::make_mut(&mut merged.narrowings).insert(key.clone(), common);
                        }
                    }
                    if let (Some(then_imp), Some(else_imp)) = (
                        then_layer.implications.get(&left),
                        else_l.implications.get(&right),
                    ) {
                        let normalize =
                            |imp: &VariableImplications<'db>, aliases: &aliases::Aliases<'db>| {
                                let facts = |facts: &NarrowingVec<'db>| {
                                    let mut normalized = Vec::new();
                                    for (place, fact) in facts {
                                        for name in aliases.places_for(place) {
                                            let entry = (
                                                merged.aliases.representative(&name),
                                                fact.clone(),
                                            );
                                            if !normalized.contains(&entry) {
                                                normalized.push(entry);
                                            }
                                        }
                                    }
                                    normalized
                                };
                                VariableImplications {
                                    on_true: facts(&imp.on_true),
                                    on_false: facts(&imp.on_false),
                                    on_not_null: facts(&imp.on_not_null),
                                    on_null: facts(&imp.on_null),
                                }
                            };
                        let then_imp = normalize(then_imp, &then_layer.aliases);
                        let else_imp = normalize(else_imp, &else_l.aliases);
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
                        };
                        if !joined.is_empty() {
                            Arc::make_mut(&mut merged.implications).insert(key, joined);
                        }
                    }
                }
                merged
            }
        }
    }

    /// Attach the current persistent flow to the structural entry or exit
    /// of an expression the inference walk has reached.
    pub(crate) fn record_point(&mut self, point: vlie_hir::flow::FlowPoint<'db>) {
        self.graph.record_point(point);
    }

    /// Materialize a postponed in-place callable's invocation separately
    /// from the literal's creation site.
    pub(crate) fn record_invocation(&mut self, lambda: ExprId<'db>) {
        self.graph.record_invocation(lambda);
    }

    /// Attach the normal exit of an attributed lambda, if it has one.
    pub(crate) fn record_lambda_exit(&mut self, lambda: ExprId<'db>, exit: Option<FlowNodeId>) {
        self.graph.record_lambda_exit(lambda, exit);
    }

    /// Whether each attributed lambda can complete normally.
    pub(crate) fn lambda_outcomes(&self) -> Vec<(ExprId<'db>, bool)> {
        self.graph.lambda_outcomes()
    }

    /// Whether a structural expression exit was dead when attributed.
    pub(crate) fn dead_exit(&self, expr: ExprId<'db>) -> bool {
        self.exit_reachability(expr) == Some(false)
    }

    /// Whether evaluating the right operand removes a previously live path.
    /// When both operands are already dead, recovery still joins their facts.
    pub(crate) fn right_ends_normal_flow(&self, lhs: ExprId<'db>, rhs: ExprId<'db>) -> bool {
        self.exit_reachability(lhs) == Some(true) && self.dead_exit(rhs)
    }

    fn exit_reachability(&self, expr: ExprId<'db>) -> Option<bool> {
        use vlie_hir::{HirNode, flow::FlowPoint};
        self.graph
            .points
            .get(&FlowPoint::Exit(HirNode::Expr(expr)))
            .map(|&point| self.graph.reaches(point))
    }

    /// The structural owner of a jump, independent of its typed validity.
    pub(crate) fn jump_owner(&self, jump: ExprId<'db>) -> Option<ExprId<'db>> {
        self.graph.skeleton.jump_targets().owner(jump)
    }

    /// Join two incoming edges of the graph.
    pub(crate) fn join_nodes(&mut self, left: FlowNodeId, right: FlowNodeId) -> FlowNodeId {
        self.graph.join(self.db, self.view, left, right)
    }

    /// Join an in-place callable's exit with its lexical entry. A callable
    /// is attributed independently of that entry's liveness, so project its
    /// exit onto a dead invocation edge when the entry itself is dead.
    pub(crate) fn join_invocation_exit(&mut self, entry: FlowNodeId, exit: FlowNodeId) {
        let exit = if self.reaches(entry) {
            exit
        } else {
            self.graph.dead_from(exit)
        };
        let joined = self.join_nodes(entry, exit);
        self.follow_point(joined);
    }

    /// Continue the walk from a previously reached graph point.
    pub(crate) fn follow_point(&mut self, node: FlowNodeId) {
        self.graph.enter_from(node);
    }

    /// Freeze a graph point for a branch, lambda or abrupt exit.
    pub(crate) fn freeze_point(&mut self) -> FlowNodeId {
        self.graph.snapshot()
    }

    /// Create both branch outcome nodes and follow the selected one.
    pub(crate) fn fork_condition(&mut self, expr: ExprId<'db>, takes_true: bool) {
        self.graph.fork_condition(expr, takes_true);
    }

    /// Save a graph point for the alternate continuation.
    pub(crate) fn defer_continuation(&mut self) {
        let node = self.freeze_point();
        self.graph.pending.push(node);
    }

    /// Save a common exit that no alternative has reached yet.
    pub(crate) fn hold_unreached_join(&mut self) {
        let node = self.graph.unreached();
        self.graph.pending.push(node);
    }

    /// Whether a live edge reaches the active flow point.
    pub(crate) fn has_normal_flow(&self) -> bool {
        self.graph.reaches(self.graph.current)
    }

    /// The lexical continuation of an abrupt edge. Facts remain available
    /// for recovery, but cannot supply facts to a live join.
    pub(crate) fn end_normal_flow(&mut self) {
        self.graph.current = self.graph.dead_from(self.graph.current);
    }

    /// Whether a saved exit reaches its continuation.
    pub(crate) fn reaches(&self, node: FlowNodeId) -> bool {
        self.graph.reaches(node)
    }

    /// Enter a nested callable independently of the lexical site's liveness.
    pub(crate) fn enter_callable(&mut self) {
        self.graph.enter_callable();
    }

    /// Reserve a postponed literal's entry at once at the lexical site.
    pub(crate) fn reserve_lambda_entry(&mut self, lambda: ExprId<'db>) -> FlowNodeId {
        self.graph.reserve_lambda_entry(lambda)
    }

    /// Save a branch's exit for the join after the next branch.
    pub(crate) fn hold_continuation(&mut self, node: FlowNodeId) {
        self.graph.pending.push(node);
    }

    /// Take the most recent saved graph point.
    pub(crate) fn take_continuation(&mut self) -> FlowNodeId {
        debug_assert!(
            !self.graph.pending.is_empty(),
            "take_continuation pairs with an earlier hold_continuation"
        );
        self.graph
            .pending
            .pop()
            .unwrap_or_else(|| self.graph.node(SmallVec::new(), FlowFacts::default()))
    }

    /// Join a possibly skipped region with its entry.
    pub(crate) fn join_continuation(&mut self) {
        let entry = self.take_continuation();
        self.graph.current = self.join_nodes(entry, self.graph.current);
    }

    /// Fold the paths on which the next link of a safe-call chain doesn't run.
    pub(crate) fn skip_safe_call_link(&mut self) {
        let skipped = self.take_continuation();
        let current = self.freeze_point();
        let joined = self.join_nodes(skipped, current);
        self.hold_continuation(joined);
    }

    /// Join a safe-call selector's exit with the paths that skip it, and keep
    /// the facts true only when the selector produces a non-null value.
    pub(crate) fn join_safe_call(&mut self, call: ExprId<'db>) {
        let skipped = self.take_continuation();
        let ran = self.graph.current;
        let joined = self.join_nodes(skipped, ran);
        self.graph.record_value_outcome(call, ran, joined);
        self.graph.enter_from(joined);
    }

    /// Facts specific to the non-null value of a safe-call result.
    pub(crate) fn non_null_result(&self, call: ExprId<'db>) -> NarrowingVec<'db> {
        self.graph.non_null_result(self.db, call)
    }

    /// Fold one arm into the common exit and enter the next arm.
    pub(crate) fn finish_alternative(&mut self) {
        let entry = self.take_continuation();
        let exits = self.take_continuation();
        let joined = self.join_nodes(exits, self.graph.current);
        self.hold_continuation(joined);
        self.follow_point(entry);
    }

    /// Resume the most recently saved edge.
    pub(crate) fn follow_continuation(&mut self) {
        let node = self.take_continuation();
        self.follow_point(node);
    }

    /// Current nesting depth of active `try` expressions.
    pub(crate) fn try_depth(&self) -> usize {
        self.graph.try_regions.len()
    }

    /// Start tracking a `try` expression from the current top layer.
    pub(crate) fn begin_try(&mut self, owner: ExprId<'db>) {
        let entry = self.freeze_point();
        self.graph.try_regions.push(PendingTryEdges {
            owner,
            normal_exit: None,
            catch_entry: entry,
            finally_exceptional: entry,
        });
    }

    /// Record the `try` body's completion and switch to the exceptional entry
    /// (`entry \ body_writes`) for any `catch` handlers.
    pub(crate) fn finish_try_body(&mut self, body_writes: &FxHashSet<NarrowTarget<'db>>) {
        let body_exit = self.freeze_point();
        debug_assert!(
            !self.graph.try_regions.is_empty(),
            "finish_try_body pairs with begin_try"
        );
        let Some(mut state) = self.graph.try_regions.pop() else {
            return;
        };
        if self.graph.reaches(body_exit) {
            state.normal_exit = Some(body_exit);
        }
        state.catch_entry = self.graph.clear(state.catch_entry, body_writes);
        state.finally_exceptional = self.graph.clear(state.finally_exceptional, body_writes);
        self.follow_point(state.catch_entry);
        if matches!(self.graph.skeleton.control(vlie_hir::HirNode::Expr(state.owner)),
            Some(vlie_hir::flow::FlowControl::Try { catches, .. }) if !catches.is_empty())
        {
            self.record_point(vlie_hir::flow::FlowPoint::CatchDispatch(state.owner));
            state.catch_entry = self.freeze_point();
        }
        self.graph.try_regions.push(state);
    }

    /// Fold one `catch` handler's completion into the normal exit when it does
    /// not diverge, remove its writes from `finally`'s exceptional entry, and
    /// restore the handler entry for any remaining sibling catches.
    pub(crate) fn finish_try_catch(&mut self, catch_writes: &FxHashSet<NarrowTarget<'db>>) {
        let catch_exit = self.freeze_point();
        debug_assert!(
            !self.graph.try_regions.is_empty(),
            "finish_try_catch pairs with begin_try"
        );
        let Some(mut state) = self.graph.try_regions.pop() else {
            return;
        };
        if self.graph.reaches(catch_exit) {
            state.normal_exit = Some(match state.normal_exit {
                None => catch_exit,
                Some(previous) => self.join_nodes(previous, catch_exit),
            });
        }
        state.finally_exceptional = self.graph.clear(state.finally_exceptional, catch_writes);
        self.follow_point(state.catch_entry);
        self.graph.try_regions.push(state);
    }

    /// Enter `finally` with only the facts that hold across both normal
    /// completion and exceptional / early exits from the body and catches.
    pub(crate) fn begin_try_finally(&mut self) {
        self.begin_loop_finally();
        debug_assert!(
            !self.graph.try_regions.is_empty(),
            "begin_try_finally pairs with begin_try"
        );
        let Some(state) = self.graph.try_regions.last().copied() else {
            return;
        };
        let entry = match state.normal_exit {
            Some(normal) => self.join_nodes(normal, state.finally_exceptional),
            None => state.finally_exceptional,
        };
        self.follow_point(entry);
    }

    /// Finish `try` after `finally`: normal continuation keeps normal-exit
    /// facts not overwritten in `finally`, overlaid with facts proven in
    /// `finally`.
    pub(crate) fn finish_try_finally(&mut self, finally_writes: &FxHashSet<NarrowTarget<'db>>) {
        let finally_exit = self.freeze_point();
        let depth = self.try_depth();
        debug_assert!(
            !self.graph.try_regions.is_empty(),
            "finish_try_finally pairs with begin_try"
        );
        let Some(state) = self.graph.try_regions.pop() else {
            return;
        };
        self.finish_loop_try(depth, Some((finally_exit, finally_writes)));
        let exit = match state.normal_exit {
            Some(normal) => self
                .graph
                .finally_exit(self.db, normal, finally_exit, finally_writes),
            None => self.graph.dead_from(finally_exit),
        };
        self.follow_point(exit);
    }

    /// Carry a pending abrupt edge through a normally completing finally.
    pub(crate) fn through_finally(
        &mut self,
        entry: FlowNodeId,
        finally: FlowNodeId,
        writes: &FxHashSet<NarrowTarget<'db>>,
    ) -> FlowNodeId {
        self.graph.finally_exit(self.db, entry, finally, writes)
    }

    /// Finish `try` with no `finally` clause using the joined normal exits of
    /// the body and non-diverging catches.
    pub(crate) fn finish_try_without_finally(&mut self) {
        let depth = self.try_depth();
        debug_assert!(
            !self.graph.try_regions.is_empty(),
            "finish_try_without_finally pairs with begin_try"
        );
        let Some(state) = self.graph.try_regions.pop() else {
            return;
        };
        self.finish_loop_try(depth, None);
        let exit = state
            .normal_exit
            .unwrap_or_else(|| self.graph.dead_from(state.finally_exceptional));
        self.follow_point(exit);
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
        // The equal-to-null path has a bottom value constraint, but still
        // exposes the declared members for nullable member lookup. Keep both
        // types; on an impossible non-null path the intersection is non-null.
        Narrowing::Null if crate::kotlin_view::is_kotlin(view) && !ty.has_error(db) => {
            let null = Type::null_type(db);
            let nullability = if ty.nullability(db) != vlie_types::Nullability::NotNull
                || crate::kotlin_view::holds_null(db, view, ty)
            {
                vlie_types::Nullability::Nullable
            } else {
                vlie_types::Nullability::NotNull
            };
            if ty == null {
                ty
            } else {
                Type::new(
                    db,
                    TypeKind::Intersection(Box::new([ty, null])),
                    nullability,
                )
            }
        }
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
            let mut checker = checker_for(db, view, [ty, *narrow_ty]);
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

#[cfg(test)]
mod regression_tests {
    use vlie_salsa::{DeclOrigin, FqName, TestDb};
    use vlie_types::{InferTy, Nullability, PrimitiveType};

    use crate::context::InferenceContext;

    use super::*;

    #[test]
    fn clear_target_merges_colliding_remapped_narrowings_and_implications() {
        let db = TestDb::default();
        let db = db.db();
        let local =
            |index| NarrowTarget::Local(la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(index)));
        let a = local(0);
        let b = local(1);
        let c = local(2);
        let d = local(3);
        let a_p = NarrowTarget::qualified(a.clone(), ["p".into()]);
        let b_p = NarrowTarget::qualified(b.clone(), ["p".into()]);

        let int_ty = Type::new_primitive(db, PrimitiveType::Int);
        let mut facts = FlowFacts::default();
        facts.link(db, &b, &a);
        Arc::make_mut(&mut facts.narrowings)
            .insert(a_p.clone(), smallvec::smallvec![Narrowing::NotNull]);
        Arc::make_mut(&mut facts.narrowings)
            .insert(b_p.clone(), smallvec::smallvec![Narrowing::IsType(int_ty)]);
        Arc::make_mut(&mut facts.implications).insert(
            a_p,
            VariableImplications {
                on_not_null: vec![(c.clone(), Narrowing::NotNull)],
                ..VariableImplications::default()
            },
        );
        Arc::make_mut(&mut facts.implications).insert(
            b_p.clone(),
            VariableImplications {
                on_not_null: vec![(d.clone(), Narrowing::NotNull)],
                ..VariableImplications::default()
            },
        );

        facts.clear_target(&a);

        let merged_narrowings = facts
            .narrowings
            .get(&b_p)
            .expect("remapped narrowings preserved");
        assert!(merged_narrowings.contains(&Narrowing::NotNull));
        assert!(merged_narrowings.contains(&Narrowing::IsType(int_ty)));

        let merged_implications = facts
            .implications
            .get(&b_p)
            .expect("remapped implications preserved");
        assert!(
            merged_implications
                .on_not_null
                .contains(&(c, Narrowing::NotNull))
        );
        assert!(
            merged_implications
                .on_not_null
                .contains(&(d, Narrowing::NotNull))
        );
    }

    #[test]
    fn clear_dependent_targets_preserves_aliased_target_narrowings() {
        let db = TestDb::default();
        let db = db.db();
        let local =
            |index| NarrowTarget::Local(la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(index)));
        let p = local(0);
        let x = local(1);
        let q = local(2);
        let p_item = NarrowTarget::qualified(p.clone(), ["item".into()]);
        let x_item = NarrowTarget::qualified(x.clone(), ["item".into()]);

        let mut facts = FlowFacts::default();
        facts.link(db, &x, &p);
        facts.push_fact(&x, Narrowing::NotNull);
        facts.push_fact(&x_item, Narrowing::NotNull);
        Arc::make_mut(&mut facts.implications).insert(
            p.clone(),
            VariableImplications {
                on_not_null: vec![(q.clone(), Narrowing::NotNull)],
                ..VariableImplications::default()
            },
        );

        facts.clear_dependent_targets(&x);

        assert!(!facts.aliases.is_alias(&x));
        assert!(
            facts
                .narrowings
                .get(&x)
                .is_some_and(|ns| ns.contains(&Narrowing::NotNull)),
            "detached alias `x` must retain its own NotNull narrowing"
        );
        assert!(
            !facts.narrowings.contains_key(&x_item),
            "dependent property narrowing `x.item` must be cleared"
        );
        assert!(
            facts
                .narrowings
                .get(&p)
                .is_some_and(|ns| ns.contains(&Narrowing::NotNull)),
            "representative `p` must keep its own NotNull narrowing"
        );
        assert!(
            facts
                .narrowings
                .get(&p_item)
                .is_some_and(|ns| ns.contains(&Narrowing::NotNull)),
            "representative `p.item` must remain intact"
        );
        assert!(
            facts
                .implications
                .get(&p)
                .is_some_and(|imp| imp.on_not_null.contains(&(q, Narrowing::NotNull))),
            "representative `p` must retain its implications"
        );
        assert!(
            !facts.implications.contains_key(&x),
            "reassigned alias `x` must not retain value-derived implications"
        );
    }

    #[test]
    fn typealias_nullable_nothing_comparison_narrows_subject() {
        let (mut db, file) =
            TestDb::single_kotlin("typealias N = Nothing?\nfun f(x: Any?, n: N) = x != n");
        db.seal_workspace();
        let db = db.db();

        let alias_id = vlie_salsa::TypeId::new(
            db,
            DeclOrigin::Source(file.file_id(db)),
            FqName::from_segments("", &["N"]),
        );
        let alias_nullable_nothing = Type::new(
            db,
            TypeKind::Alias {
                alias_id,
                expansion: Type::null_type(db),
            },
            Nullability::NotNull,
        );
        assert!(is_null_only_type(db, alias_nullable_nothing));

        let non_null_nothing = Type::new(db, TypeKind::Never, Nullability::NotNull);
        let nullable_alias_of_nothing = Type::new(
            db,
            TypeKind::Alias {
                alias_id,
                expansion: non_null_nothing,
            },
            Nullability::Nullable,
        );
        assert!(is_null_only_type(db, nullable_alias_of_nothing));

        let non_null_alias_of_nothing = Type::new(
            db,
            TypeKind::Alias {
                alias_id,
                expansion: non_null_nothing,
            },
            Nullability::NotNull,
        );
        assert!(!is_null_only_type(db, non_null_alias_of_nothing));

        let func = vlie_hir::FunctionLoc::of_member(
            db,
            file.file_id(db),
            vlie_def::ItemLoc::top_level(1),
            0,
        );
        let hir = vlie_hir::function_body(db, func);
        let imports = vlie_resolve::import_map::file_import_map(db, file);
        let mut ctx = InferenceContext::new(db, func, hir, imports);
        let body_expr = ctx.bwsm.body.body_expr.expect("body expr");
        let vlie_hir::Expr::BinaryOp { rhs, .. } = ctx.bwsm.body.exprs[body_expr] else {
            panic!("expected binary comparison");
        };
        ctx.in_progress
            .record_expr(rhs, InferTy::Resolved(alias_nullable_nothing));

        let (positive, negative) = extract_narrowings(&ctx, body_expr, &|_| None);
        let x = NarrowTarget::Local(la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(0)));
        assert!(positive.contains(&(x.clone(), Narrowing::NotNull)));
        assert!(negative.contains(&(x, Narrowing::Null)));
    }

    #[test]
    fn true_or_rhs_does_not_leak_rhs_negative_narrowings() {
        for source in [
            "fun f(x: Any) = true || x is String",
            "fun f(x: Any) = false && x is String",
        ] {
            let (mut db, file) = TestDb::single_kotlin(source);
            db.seal_workspace();
            let db = db.db();
            let func = vlie_hir::FunctionLoc::of_member(
                db,
                file.file_id(db),
                vlie_def::ItemLoc::top_level(0),
                0,
            );
            let hir = vlie_hir::function_body(db, func);
            let imports = vlie_resolve::import_map::file_import_map(db, file);
            let ctx = InferenceContext::new(db, func, hir, imports);
            let string_id = vlie_salsa::TypeId::new(
                db,
                DeclOrigin::Error,
                FqName::from_segments("kotlin", &["String"]),
            );
            let string_ty = Type::new(
                db,
                TypeKind::Applied {
                    base: string_id,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            let body_expr = ctx.bwsm.body.body_expr.expect("body expr");
            let (positive, negative) = extract_narrowings(&ctx, body_expr, &|_| Some(string_ty));
            assert!(
                positive.is_empty(),
                "{source}: leaked positive {positive:?}"
            );
            assert!(
                negative.is_empty(),
                "{source}: leaked negative {negative:?}"
            );
        }
    }
}
