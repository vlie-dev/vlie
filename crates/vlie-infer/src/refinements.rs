// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod aliases;
mod conditions;
mod facts;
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
/// facts. Implications belong to the value represented by the place.
/// Writes to any implicated target drop
/// those facts in [`RefinementLayer::clear_target`].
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
pub(crate) struct RefinementLayer<'db> {
    narrowings: Arc<FxHashMap<NarrowTarget<'db>, SmallVec<[Narrowing<'db>; 2]>>>,
    /// Directed value identity, shared by type facts and implications.
    aliases: Arc<aliases::Aliases<'db>>,
    /// Value-derived implications attached to local bindings in this layer.
    implications: Arc<FxHashMap<NarrowTarget<'db>, VariableImplications<'db>>>,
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
        // A write to a local replaces its value. A write through an alias
        // changes the property of the object shared with its representative.
        let written = if target.segments().is_empty() {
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
                .max_by_key(|(old, _)| old.segments().len())
                .map(|(old, new)| {
                    NarrowTarget::qualified(
                        new.clone(),
                        place.segments()[old.segments().len()..].iter().cloned(),
                    )
                })
        };
        let narrowings = Arc::make_mut(&mut self.narrowings);
        *narrowings = std::mem::take(narrowings)
            .into_iter()
            .filter_map(|(place, facts)| remap(&place).map(|key| (key, facts)))
            .collect();
        let implications = Arc::make_mut(&mut self.implications);
        *implications = std::mem::take(implications)
            .into_iter()
            .filter_map(|(place, mut imp)| {
                let key = remap(&place)?;
                imp.map_targets(&remap);
                (!imp.is_empty()).then_some((key, imp))
            })
            .collect();
    }

    fn clear_dependent_targets(&mut self, target: &NarrowTarget<'db>) {
        if self.aliases.is_alias(target) {
            return;
        }
        let target = self.aliases.representative(target);
        Arc::make_mut(&mut self.narrowings)
            .retain(|place, _| place == &target || !place.is_within(&target));
        Arc::make_mut(&mut self.implications).retain(|place, imp| {
            imp.clear_written(&target);
            place != &target && !imp.is_empty()
        });
    }

    fn push_fact(&mut self, target: NarrowTarget<'db>, fact: Narrowing<'db>) {
        let target = self
            .aliases
            .aliased_representative(&target)
            .unwrap_or(target);
        let facts = Arc::make_mut(&mut self.narrowings)
            .entry(target)
            .or_default();
        if !facts.contains(&fact) {
            facts.push(fact);
        }
    }

    /// Record that `target` now holds the value `source` does.
    fn link(&mut self, target: &NarrowTarget<'db>, source: &NarrowTarget<'db>) {
        let representative = self.aliases.representative(source);
        if representative == *target {
            return;
        }
        Arc::make_mut(&mut self.aliases).link(target.clone(), &representative);
        let affected: Vec<_> = self
            .narrowings
            .keys()
            .filter(|place| place.is_within(target))
            .cloned()
            .collect();
        for place in affected {
            if let Some(facts) = Arc::make_mut(&mut self.narrowings).remove(&place) {
                for fact in facts {
                    self.push_fact(place.clone(), fact);
                }
            }
        }
        let affected: Vec<_> = self
            .implications
            .keys()
            .filter(|place| place.is_within(target))
            .cloned()
            .collect();
        for place in affected {
            if let Some(imp) = Arc::make_mut(&mut self.implications).remove(&place) {
                Arc::make_mut(&mut self.implications)
                    .entry(self.aliases.representative(&place))
                    .or_default()
                    .extend_from(&imp);
            }
        }
        if self.implications.values().any(|imp| imp.depends_on(target)) {
            for imp in Arc::make_mut(&mut self.implications).values_mut() {
                imp.map_targets(&|place| Some(self.aliases.representative(place)));
            }
        }
    }

    fn overlay(&mut self, other: &RefinementLayer<'db>) {
        if other.unreachable {
            self.unreachable = true;
        }
        for (target, facts) in other.narrowings.iter() {
            for fact in facts {
                self.push_fact(target.clone(), fact.clone());
            }
        }
        for (place, representative) in other.aliases.ordered() {
            self.link(place, representative);
        }
        for (place, imp) in other.implications.iter() {
            Arc::make_mut(&mut self.implications)
                .entry(self.aliases.representative(place))
                .or_default()
                .extend_from(imp);
        }
    }
}

/// A flow point of the inference walk. Values are arena indices into the
/// current body's inference graph and never cross a query boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FlowNodeId(usize);

struct IncomingEdge {
    source: FlowNodeId,
    dead: bool,
}

struct FlowNode<'db> {
    incoming: SmallVec<[IncomingEdge; 2]>,
    facts: RefinementLayer<'db>,
    attributed: bool,
}

/// The graph is append-only. A saved point never changes when the walk
/// takes another edge from it; the current point alone can acquire facts.
struct RefinementGraph<'db> {
    nodes: Vec<FlowNode<'db>>,
    current: FlowNodeId,
    points: FxHashMap<vlie_hir::flow::FlowPoint<'db>, FlowNodeId>,
    jump_targets: vlie_hir::flow::JumpTargets<'db>,
}

impl<'db> RefinementGraph<'db> {
    fn new(skeleton: &vlie_hir::flow::FlowSkeleton<'db>) -> Self {
        let empty = RefinementLayer::default();
        let mut graph = Self {
            nodes: vec![FlowNode {
                incoming: SmallVec::new(),
                facts: empty.clone(),
                attributed: true,
            }],
            current: FlowNodeId(0),
            points: FxHashMap::default(),
            jump_targets: skeleton.jump_targets().clone(),
        };
        let points: FxHashSet<_> = skeleton
            .edges()
            .flat_map(|(point, edge)| [point, edge.target])
            .collect();
        for point in points {
            let node = graph.node(SmallVec::new(), empty.clone());
            graph.nodes[node.0].attributed = false;
            graph.points.insert(point, node);
        }
        graph
    }

    fn facts(&self, node: FlowNodeId) -> &RefinementLayer<'db> {
        &self.nodes[node.0].facts
    }

    fn current(&self) -> &RefinementLayer<'db> {
        self.facts(self.current)
    }

    fn current_mut(&mut self) -> &mut RefinementLayer<'db> {
        &mut self.nodes[self.current.0].facts
    }

    fn node(
        &mut self,
        incoming: SmallVec<[FlowNodeId; 2]>,
        facts: RefinementLayer<'db>,
    ) -> FlowNodeId {
        let id = FlowNodeId(self.nodes.len());
        let edges = incoming
            .into_iter()
            .map(|source| IncomingEdge {
                source,
                dead: self.facts(source).unreachable,
            })
            .collect();
        self.nodes.push(FlowNode {
            incoming: edges,
            facts,
            attributed: true,
        });
        id
    }

    fn derive(
        &mut self,
        from: FlowNodeId,
        transfer: impl FnOnce(&mut RefinementLayer<'db>),
    ) -> FlowNodeId {
        let mut facts = self.facts(from).clone();
        transfer(&mut facts);
        self.node(smallvec::smallvec![from], facts)
    }

    fn enter_from(&mut self, from: FlowNodeId) {
        self.current = self.derive(from, |_| {});
    }

    fn snapshot(&mut self) -> FlowNodeId {
        let node = self.current;
        self.enter_from(node);
        node
    }

    fn record_point(&mut self, point: vlie_hir::flow::FlowPoint<'db>) {
        let from = self.current;
        let facts = self.facts(from).clone();
        let node = match self.points.get(&point).copied() {
            Some(id) if !self.nodes[id.0].attributed => {
                self.nodes[id.0] = FlowNode {
                    incoming: smallvec::smallvec![IncomingEdge {
                        source: from,
                        dead: facts.unreachable
                    }],
                    facts,
                    attributed: true,
                };
                id
            }
            // A missing structural point, or another attribution of a
            // postponed expression, adds a node without changing a point
            // an earlier edge already reads.
            _ => self.node(smallvec::smallvec![from], facts),
        };
        self.points.insert(point, node);
        self.enter_from(node);
    }

    fn join(
        &mut self,
        db: &'db dyn Db,
        view: vlie_def::ClassViewKey<'db>,
        left: FlowNodeId,
        right: FlowNodeId,
    ) -> FlowNodeId {
        let node = self.node(smallvec::smallvec![left, right], RefinementLayer::default());
        let incoming = &self.nodes[node.0].incoming;
        let left = &incoming[0];
        let right = &incoming[1];
        let facts = match (left.dead, right.dead) {
            (true, false) => self.facts(right.source).clone(),
            (false, true) => self.facts(left.source).clone(),
            _ => TypeRefinementMap::merge_layers(
                db,
                view,
                self.facts(left.source),
                Some(self.facts(right.source)),
            ),
        };
        self.nodes[node.0].facts = facts;
        node
    }

    fn clear(&mut self, node: FlowNodeId, targets: &FxHashSet<NarrowTarget<'db>>) -> FlowNodeId {
        self.derive(node, |facts| facts.clear_targets(targets))
    }

    fn finally_exit(
        &mut self,
        entry: FlowNodeId,
        finally: FlowNodeId,
        writes: &FxHashSet<NarrowTarget<'db>>,
    ) -> FlowNodeId {
        let mut facts = self.facts(entry).clone();
        facts.clear_targets(writes);
        facts.overlay(self.facts(finally));
        self.node(smallvec::smallvec![entry, finally], facts)
    }
}

/// Per-`try` refinement state tracked across the non-recursive walk.
///
/// Separates normal completion (body joined with non-diverging catches) from
/// exceptional entry into catches (`entry \ writes(body)`) and into `finally`
/// (`entry \ writes(body) \ union(writes(catches))`).
#[derive(Clone, Copy)]
struct TryState {
    normal_exit: Option<FlowNodeId>,
    catch_entry: FlowNodeId,
    finally_exceptional: FlowNodeId,
}

/// The graph of value facts built as the Java and Kotlin inference walk
/// attributes a body. Its edges retain the persistent flow of their source;
/// a merge derives its facts from the reachable incoming edges.
pub(crate) struct TypeRefinementMap<'db> {
    db: &'db dyn Db,
    graph: RefinementGraph<'db>,
    /// Alternate graph continuations waiting for their corresponding walk steps.
    saved: Vec<FlowNodeId>,
    /// Active `try`/`catch`/`finally` refinement frames, innermost on top.
    try_stack: Vec<TryState>,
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
    #[cfg(test)]
    pub(crate) fn new(db: &'db dyn Db, view: vlie_def::ClassViewKey<'db>) -> Self {
        Self::with_skeleton(db, view, &vlie_hir::flow::FlowSkeleton::default())
    }

    /// Start inference from the shared, type-free structural graph.
    pub(crate) fn with_skeleton(
        db: &'db dyn Db,
        view: vlie_def::ClassViewKey<'db>,
        skeleton: &vlie_hir::flow::FlowSkeleton<'db>,
    ) -> Self {
        TypeRefinementMap {
            db,
            graph: RefinementGraph::new(skeleton),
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
        self.graph.current_mut().push_fact(target, narrowing);
    }

    /// Record that `target` holds the value `source` does from here on.
    pub(crate) fn alias(&mut self, target: &NarrowTarget<'db>, source: &NarrowTarget<'db>) {
        self.graph.current_mut().link(target, source);
    }

    /// Place that currently represents the value of `target`.
    pub(crate) fn representative(&self, target: &NarrowTarget<'db>) -> NarrowTarget<'db> {
        self.graph.current().aliases.representative(target)
    }

    /// Whether this place is a local copy of another value.
    pub(crate) fn is_alias(&self, target: &NarrowTarget<'db>) -> bool {
        self.graph.current().aliases.is_alias(target)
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

    /// Whether `target` has any active narrowing in the current layer.
    pub(crate) fn has_narrowing(&self, target: &NarrowTarget<'db>) -> bool {
        let layer = self.graph.current();
        layer
            .narrowings
            .contains_key(&layer.aliases.representative(target))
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
            Some(else_l)
                if then_layer.unreachable == else_l.unreachable
                    && Arc::ptr_eq(&then_layer.narrowings, &else_l.narrowings)
                    && Arc::ptr_eq(&then_layer.aliases, &else_l.aliases)
                    && Arc::ptr_eq(&then_layer.implications, &else_l.implications) =>
            {
                then_layer.clone()
            }
            Some(else_l) => {
                let mut merged = RefinementLayer {
                    unreachable: then_layer.unreachable && else_l.unreachable,
                    ..RefinementLayer::default()
                };
                merged.aliases = Arc::new(then_layer.aliases.join(&else_l.aliases));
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
                for target in places {
                    let left = then_layer.aliases.representative(&target);
                    let right = else_l.aliases.representative(&target);
                    let key = merged.aliases.representative(&target);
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

    /// Whether a structural expression exit was dead when attributed.
    pub(crate) fn dead_exit(&self, expr: ExprId<'db>) -> bool {
        use vlie_hir::{HirNode, flow::FlowPoint};
        self.graph
            .points
            .get(&FlowPoint::Exit(HirNode::Expr(expr)))
            .is_some_and(|&point| {
                self.graph.nodes[point.0].attributed && self.graph.facts(point).unreachable
            })
    }

    /// The structural owner of a jump, independent of its typed validity.
    pub(crate) fn jump_owner(&self, jump: ExprId<'db>) -> Option<ExprId<'db>> {
        self.graph.jump_targets.owner(jump)
    }

    /// Join two incoming edges of the graph.
    pub(crate) fn join_nodes(&mut self, left: FlowNodeId, right: FlowNodeId) -> FlowNodeId {
        self.graph.join(self.db, self.view, left, right)
    }

    /// Continue the walk from a previously reached graph point.
    pub(crate) fn replace_top(&mut self, node: FlowNodeId) {
        self.graph.enter_from(node);
    }

    /// Freeze a graph point for a branch, lambda or abrupt exit.
    pub(crate) fn snapshot_top(&mut self) -> FlowNodeId {
        self.graph.snapshot()
    }

    /// Forget writes on an edge passing through an exceptional region.
    pub(crate) fn clear_node_targets(
        &mut self,
        node: FlowNodeId,
        targets: &FxHashSet<NarrowTarget<'db>>,
    ) -> FlowNodeId {
        self.graph.clear(node, targets)
    }

    /// Save a graph point for the alternate continuation.
    pub(crate) fn save_top(&mut self) {
        let node = self.snapshot_top();
        self.saved.push(node);
    }

    /// Save a common exit that no alternative has reached yet.
    pub(crate) fn save_unreached_exit(&mut self) {
        let node = self.graph.node(
            SmallVec::new(),
            RefinementLayer {
                unreachable: true,
                ..RefinementLayer::default()
            },
        );
        self.saved.push(node);
    }

    /// Whether the current flow has no normal continuation.
    pub(crate) fn is_unreachable(&self) -> bool {
        self.graph.current().unreachable
    }

    /// Record that no path continues from the current point.
    pub(crate) fn mark_unreachable(&mut self) {
        self.graph.current_mut().unreachable = true;
    }

    /// Save a branch's exit for the join after the next branch.
    pub(crate) fn push_saved(&mut self, node: FlowNodeId) {
        self.saved.push(node);
    }

    /// Take the most recent saved graph point.
    pub(crate) fn pop_saved(&mut self) -> FlowNodeId {
        debug_assert!(
            !self.saved.is_empty(),
            "pop_saved pairs with an earlier push_saved"
        );
        self.saved
            .pop()
            .unwrap_or_else(|| self.graph.node(SmallVec::new(), RefinementLayer::default()))
    }

    /// Join a possibly skipped region with its entry.
    pub(crate) fn join_saved(&mut self) {
        let entry = self.pop_saved();
        self.graph.current = self.join_nodes(entry, self.graph.current);
    }

    /// Fold the paths on which the next link of a safe-call chain doesn't run.
    pub(crate) fn skip_safe_call_link(&mut self) {
        let skipped = self.pop_saved();
        let current = self.snapshot_top();
        let joined = self.join_nodes(skipped, current);
        self.push_saved(joined);
    }

    /// Join a safe-call selector's exit with the paths that skip it, and keep
    /// the facts true only when the selector produces a non-null value.
    pub(crate) fn join_safe_call(&mut self, call: ExprId<'db>) {
        let skipped = self.pop_saved();
        let ran = self.graph.current;
        let joined = self.join_nodes(skipped, ran);
        let mut lost = NarrowingVec::new();
        let joined_facts = self.graph.facts(joined);
        for (target, facts) in self.graph.facts(ran).narrowings.iter() {
            let kept = joined_facts.narrowings.get(target);
            for fact in facts {
                if kept.is_none_or(|kept| !kept.contains(fact)) {
                    lost.push((target.clone(), fact.clone()));
                }
            }
        }
        if lost.is_empty() {
            self.safe_call_facts.remove(&call);
        } else {
            self.safe_call_facts.insert(call, lost);
        }
        self.graph.current = joined;
    }

    /// Fold one arm into the common exit and enter the next arm.
    pub(crate) fn finish_alternative(&mut self) {
        let entry = self.pop_saved();
        let exits = self.pop_saved();
        let joined = self.join_nodes(exits, self.graph.current);
        self.push_saved(joined);
        self.replace_top(entry);
    }

    /// Resume the most recently saved edge.
    pub(crate) fn restore_saved(&mut self) {
        let node = self.pop_saved();
        self.replace_top(node);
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
            catch_entry: entry,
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
        let Some(mut state) = self.try_stack.pop() else {
            return;
        };
        if !body_diverges {
            state.normal_exit = Some(body_exit);
        }
        state.catch_entry = self.graph.clear(state.catch_entry, body_writes);
        state.finally_exceptional = self.graph.clear(state.finally_exceptional, body_writes);
        self.replace_top(state.catch_entry);
        self.try_stack.push(state);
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
        let Some(mut state) = self.try_stack.pop() else {
            return;
        };
        if !catch_diverges {
            state.normal_exit = Some(match state.normal_exit {
                None => catch_exit,
                Some(previous) => self.join_nodes(previous, catch_exit),
            });
        }
        state.finally_exceptional = self.graph.clear(state.finally_exceptional, catch_writes);
        self.replace_top(state.catch_entry);
        self.try_stack.push(state);
    }

    /// Enter `finally` with only the facts that hold across both normal
    /// completion and exceptional / early exits from the body and catches.
    pub(crate) fn begin_try_finally(&mut self) {
        self.begin_loop_finally();
        debug_assert!(
            !self.try_stack.is_empty(),
            "begin_try_finally pairs with begin_try"
        );
        let Some(state) = self.try_stack.last().copied() else {
            return;
        };
        let entry = match state.normal_exit {
            Some(normal) => self.join_nodes(normal, state.finally_exceptional),
            None => state.finally_exceptional,
        };
        self.replace_top(entry);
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
        self.finish_loop_try(depth, Some((finally_exit, finally_writes)));
        let exit = state.normal_exit.map_or(finally_exit, |normal| {
            self.graph
                .finally_exit(normal, finally_exit, finally_writes)
        });
        self.replace_top(exit);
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
            self.graph
                .derive(state.finally_exceptional, |facts| facts.unreachable = true)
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
