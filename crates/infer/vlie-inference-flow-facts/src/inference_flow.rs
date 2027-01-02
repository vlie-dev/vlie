// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The flow of one body as the inference walk attributes it.

use std::sync::Arc;

use smallvec::SmallVec;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{
    BindingId, ExprId, HirNode,
    flow::{FlowControl, FlowJumpKind, FlowPoint, FlowSkeleton},
};
use vlie_salsa::Db;
use vlie_type_model::Type;

use super::flow_state::FlowFacts;
use super::graph::RefinementGraph;
use super::{
    FlowNodeId, NarrowTarget, Narrowing, NarrowingVec, VariableImplications, narrowed_types,
};

/// O(1) persistent checkpoint of `InferenceFlow` for speculative call trials.
pub struct RefinementCheckpoint<'db> {
    nodes_len: usize,
    current: FlowNodeId,
    current_facts: FlowFacts<'db>,
    pending_len: usize,
    try_regions_len: usize,
    loop_regions_len: usize,
    exits_len: usize,
    lambda_outcomes_len: usize,
    nonlocal_loop_jumps_len: usize,
}

/// The graph of value facts built as the Java and Kotlin inference walk
/// attributes a body. Its edges retain the persistent flow of their source;
/// a merge derives its facts from the reachable incoming edges.
pub struct InferenceFlow<'db> {
    pub(crate) db: &'db dyn Db,
    pub(crate) graph: RefinementGraph<'db>,
    /// The class view a narrowing's subtype check reads library classes
    /// through.
    view: ClassViewKey<'db>,
}

impl<'db> InferenceFlow<'db> {
    /// Capture an O(1) persistent checkpoint of the active flow state so a
    /// rejected speculative call trial can roll back without cloning flow maps.
    pub fn checkpoint(&self) -> RefinementCheckpoint<'db> {
        RefinementCheckpoint {
            nodes_len: self.graph.nodes.len(),
            current: self.graph.current,
            current_facts: self.graph.current().clone(),
            pending_len: self.graph.pending.len(),
            try_regions_len: self.graph.try_regions.len(),
            loop_regions_len: self.graph.loop_regions.len(),
            exits_len: self.graph.exits.len(),
            lambda_outcomes_len: self.graph.lambda_outcomes.len(),
            nonlocal_loop_jumps_len: self.graph.nonlocal_loop_jumps.len(),
        }
    }

    /// Restore the flow state captured by `Self::checkpoint` in O(1) time.
    pub fn restore(&mut self, checkpoint: RefinementCheckpoint<'db>) {
        debug_assert_eq!(
            self.graph.exits.len(),
            checkpoint.exits_len,
            "a trial attributes no expression"
        );
        debug_assert_eq!(
            self.graph.lambda_outcomes.len(),
            checkpoint.lambda_outcomes_len,
            "a trial attributes no lambda"
        );
        debug_assert_eq!(
            self.graph.nonlocal_loop_jumps.len(),
            checkpoint.nonlocal_loop_jumps_len,
            "a trial completes no loop"
        );
        self.graph.nodes.truncate(checkpoint.nodes_len);
        self.graph.current = checkpoint.current;
        *self.graph.current_mut() = checkpoint.current_facts;
        self.graph.pending.truncate(checkpoint.pending_len);
        self.graph.try_regions.truncate(checkpoint.try_regions_len);
        self.graph
            .loop_regions
            .truncate(checkpoint.loop_regions_len);
    }

    /// Start inference from the shared, type-free structural graph.
    pub fn with_skeleton(
        db: &'db dyn Db,
        view: ClassViewKey<'db>,
        skeleton: Arc<FlowSkeleton<'db>>,
    ) -> Self {
        InferenceFlow {
            db,
            graph: RefinementGraph::new(skeleton),
            view,
        }
    }

    /// Record a narrowing for an arbitrary [`NarrowTarget`] in the current layer.
    pub fn narrow_target(&mut self, target: &NarrowTarget<'db>, narrowing: Narrowing<'db>) {
        self.graph.current_mut().push_fact(target, narrowing);
    }

    /// Record that `target` holds the value `source` does from here on.
    pub fn alias(&mut self, target: &NarrowTarget<'db>, source: &NarrowTarget<'db>) {
        self.graph.current_mut().link(self.db, target, source);
    }

    /// Place that currently represents the value of `target`.
    pub fn representative(&self, target: &NarrowTarget<'db>) -> NarrowTarget<'db> {
        self.graph.current().aliases.representative(target)
    }

    /// Whether this place is a local copy of another value.
    pub fn is_alias(&self, target: &NarrowTarget<'db>) -> bool {
        self.graph.current().aliases.is_alias(target)
    }

    /// Whether this place is a local copy of another value or was detached
    /// from its alias class only by a closure write.
    pub fn is_alias_or_closure_detached(&self, target: &NarrowTarget<'db>) -> bool {
        self.graph
            .current()
            .aliases
            .is_alias_or_closure_detached(target)
    }

    /// Record value-derived implications for `binding` in the current layer.
    pub fn record_implications(
        &mut self,
        binding: BindingId<'db>,
        implications: VariableImplications<'db>,
    ) {
        if !implications.is_empty() {
            self.graph
                .current_mut()
                .push_implications(&NarrowTarget::Local(binding), implications);
        }
    }

    /// Implications of the value represented by `place`.
    pub fn implications_for(
        &self,
        place: &NarrowTarget<'db>,
    ) -> Option<&VariableImplications<'db>> {
        self.graph.current().implications_of(place)
    }

    /// Clear all narrowings for `target`.
    pub fn clear_target(&mut self, target: &NarrowTarget<'db>) {
        self.graph.current_mut().clear_target(target);
    }

    /// Clear reads through a captured local that may change, preserving its
    /// own candidate facts for the capture stability check.
    pub fn clear_dependent_targets(&mut self, target: &NarrowTarget<'db>) {
        self.graph.current_mut().clear_dependent_targets(target);
    }

    /// Value identity in creation order, for the bodies of declared classes.
    pub fn value_aliases(&self) -> vlie_hir_queries::ValueAliases<'db> {
        self.graph.current().value_aliases()
    }

    /// The facts in force, each with the place it is about.
    pub fn facts(&self) -> impl Iterator<Item = (NarrowTarget<'db>, Narrowing<'db>)> + '_ {
        self.graph.current().facts()
    }

    /// Persistent facts at an expression's normal exit, independent of
    /// any deferred attribution performed after that exit.
    pub fn normal_exit_facts(
        &self,
        expr: ExprId<'db>,
    ) -> Option<(
        vlie_hir_queries::Facts<'db>,
        vlie_hir_queries::ValueAliases<'db>,
    )> {
        let exit = *self.graph.exits.get(&expr)?;
        if !self.reaches(exit) {
            return None;
        }
        let facts = self.graph.facts(exit);
        Some((facts.facts().collect(), facts.value_aliases()))
    }

    /// Whether `target` has any active narrowing in the current layer.
    pub fn has_narrowing(&self, target: &NarrowTarget<'db>) -> bool {
        !self.graph.current().narrowings_of(target).is_empty()
    }

    /// Whether `target` has an active type-test (`is T`) narrowing in the
    /// current layer, excluding `NotNull`-only narrowings such as a safe call's
    /// receiver non-null assumption.
    pub fn has_type_narrowing(&self, target: &NarrowTarget<'db>) -> bool {
        self.graph
            .current()
            .narrowings_of(target)
            .iter()
            .any(|fact| matches!(fact, Narrowing::IsType(_)))
    }

    /// Whether a fact about an implicit receiver itself is in force.
    pub fn narrows_receivers(&self) -> bool {
        self.graph
            .current()
            .narrowings
            .keys()
            .any(|target| matches!(target, NarrowTarget::Receiver(_)))
    }

    /// What the current layer proves `target` isn't: the types its tests
    /// excluded and the values it compared unequal to.
    pub fn exclusions(&self, target: &NarrowTarget<'db>) -> Vec<Narrowing<'db>> {
        self.graph
            .current()
            .narrowings_of(target)
            .iter()
            .filter(|fact| excludes(fact))
            .cloned()
            .collect()
    }

    /// The facts of the current layer.
    pub fn top(&self) -> FlowNodeId {
        self.graph.current
    }

    /// Compute the effective type of `binding` given its declared `base_type`.
    ///
    /// Applies all active narrowings as intersections. `NotNull` strips the
    /// nullable/unknown nullability. `IsType(T)` intersects.
    pub fn narrowed_type(
        &self,
        binding: BindingId<'db>,
        base_type: Type<'db>,
        db: &'db dyn Db,
    ) -> Type<'db> {
        self.narrowed_type_target(&NarrowTarget::Local(binding), base_type, db)
    }

    /// Whether a smart cast applies to `binding`, whatever its type. A type
    /// test or a comparison that failed names no type, so it casts nothing.
    pub fn narrows(&self, binding: BindingId<'db>) -> bool {
        self.graph
            .current()
            .narrowings_of(&NarrowTarget::Local(binding))
            .iter()
            .any(|fact| !excludes(fact))
    }

    /// [`narrowed_type`](Self::narrowed_type) for an arbitrary [`NarrowTarget`].
    pub fn narrowed_type_target(
        &self,
        target: &NarrowTarget<'db>,
        base_type: Type<'db>,
        db: &'db dyn Db,
    ) -> Type<'db> {
        self.narrowed_type_in(self.graph.current, target, base_type, db)
    }

    /// [`narrowed_type_target`](Self::narrowed_type_target) under the facts of
    /// `layer`, a snapshot of an earlier point.
    pub fn narrowed_type_in(
        &self,
        point: FlowNodeId,
        target: &NarrowTarget<'db>,
        base_type: Type<'db>,
        db: &'db dyn Db,
    ) -> Type<'db> {
        self.graph
            .facts(point)
            .narrowings_of(target)
            .iter()
            .fold(base_type, |ty, narrowing| {
                narrowed_types::apply(db, self.view, ty, narrowing)
            })
    }

    /// Keep the current persistent flow as the exit of an expression the
    /// inference walk has attributed.
    pub fn record_exit(&mut self, expr: ExprId<'db>) {
        self.graph.record_exit(expr);
    }

    /// Separate the invocation of an in-place literal from its creation,
    /// which is where the literal's own value has its exit.
    pub fn record_invocation(&mut self, lambda: ExprId<'db>) {
        self.graph.record_invocation(lambda);
    }

    /// Record the normal exit of an attributed lambda, if it has one.
    pub fn record_lambda_exit(&mut self, lambda: ExprId<'db>, exit: Option<FlowNodeId>) {
        let completes = exit.is_some_and(|exit| self.reaches(exit));
        self.graph.lambda_outcomes.insert(lambda, completes);
    }

    /// Whether each attributed lambda can complete normally.
    pub fn lambda_outcomes(&self) -> Vec<(ExprId<'db>, bool)> {
        self.graph
            .lambda_outcomes
            .iter()
            .map(|(&lambda, &completes)| (lambda, completes))
            .collect()
    }

    /// Whether the exit of an expression was dead when attributed.
    pub fn dead_exit(&self, expr: ExprId<'db>) -> bool {
        self.exit_reachability(expr) == Some(false)
    }

    /// Whether evaluating the right operand removes a previously live path.
    /// When both operands are already dead, recovery still joins their facts.
    pub fn right_ends_normal_flow(&self, lhs: ExprId<'db>, rhs: ExprId<'db>) -> bool {
        self.exit_reachability(lhs) == Some(true) && self.dead_exit(rhs)
    }

    fn exit_reachability(&self, expr: ExprId<'db>) -> Option<bool> {
        self.graph.exits.get(&expr).map(|&exit| self.reaches(exit))
    }

    /// The structural owner of a jump, independent of its typed validity: the
    /// statement a `break` or `continue` names, or the `switch` a `yield`
    /// gives a value to.
    pub fn jump_owner(&self, jump: ExprId<'db>) -> Option<ExprId<'db>> {
        let skeleton = &self.graph.skeleton;
        if let Some(FlowControl::Jump {
            kind: FlowJumpKind::Yield,
            transfer,
            ..
        }) = skeleton.control(HirNode::Expr(jump))
        {
            return match transfer.target() {
                FlowPoint::Exit(node) => node.as_expr(),
                _ => None,
            };
        }
        skeleton.jump_targets().owner(jump)
    }

    /// Join two incoming edges of the graph.
    pub fn join_nodes(&mut self, left: FlowNodeId, right: FlowNodeId) -> FlowNodeId {
        self.graph.join(self.db, self.view, left, right)
    }

    /// Join an in-place callable's exit with its lexical entry. A callable
    /// is attributed independently of that entry's liveness, so project its
    /// exit onto a dead invocation edge when the entry itself is dead.
    pub fn join_invocation_exit(&mut self, entry: FlowNodeId, exit: FlowNodeId) {
        let exit = if self.reaches(entry) {
            exit
        } else {
            self.graph.dead_from(exit)
        };
        let joined = self.join_nodes(entry, exit);
        self.follow_point(joined);
    }

    /// Continue the walk from a previously reached graph point.
    pub fn follow_point(&mut self, node: FlowNodeId) {
        self.graph.enter_from(node);
    }

    /// Freeze a graph point for a branch, lambda or abrupt exit.
    pub fn freeze_point(&mut self) -> FlowNodeId {
        self.graph.snapshot()
    }

    /// Save a graph point for the alternate continuation.
    pub fn defer_continuation(&mut self) {
        let node = self.freeze_point();
        self.graph.pending.push(node);
    }

    /// Save a common exit that no alternative has reached yet.
    pub fn hold_unreached_join(&mut self) {
        let node = self.graph.unreached();
        self.graph.pending.push(node);
    }

    /// Whether a live edge reaches the active flow point.
    pub fn has_normal_flow(&self) -> bool {
        self.graph.reaches(self.graph.current)
    }

    /// The lexical continuation of an abrupt edge. Facts remain available
    /// for recovery, but cannot supply facts to a live join.
    pub fn end_normal_flow(&mut self) {
        self.graph.current = self.graph.dead_from(self.graph.current);
    }

    /// Whether a saved exit reaches its continuation.
    pub fn reaches(&self, node: FlowNodeId) -> bool {
        self.graph.reaches(node)
    }

    /// Enter a nested callable independently of the lexical site's liveness.
    pub fn enter_callable(&mut self) {
        self.graph.enter_callable();
    }

    /// Save a branch's exit for the join after the next branch.
    pub fn hold_continuation(&mut self, node: FlowNodeId) {
        self.graph.pending.push(node);
    }

    /// Take the most recent saved graph point.
    pub fn take_continuation(&mut self) -> FlowNodeId {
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
    pub fn join_continuation(&mut self) {
        let entry = self.take_continuation();
        self.graph.current = self.join_nodes(entry, self.graph.current);
    }

    /// Fold the paths on which the next link of a safe-call chain doesn't run.
    pub fn skip_safe_call_link(&mut self) {
        let skipped = self.take_continuation();
        let current = self.freeze_point();
        let joined = self.join_nodes(skipped, current);
        self.hold_continuation(joined);
    }

    /// Join a safe-call selector's exit with the paths that skip it, and keep
    /// the facts true only when the selector produces a non-null value.
    pub fn join_safe_call(&mut self, call: ExprId<'db>) {
        let skipped = self.take_continuation();
        let ran = self.graph.current;
        let joined = self.join_nodes(skipped, ran);
        self.graph.record_value_outcome(call, ran, joined);
        self.graph.enter_from(joined);
    }

    /// Facts specific to the non-null value of a safe-call result.
    pub fn non_null_result(&self, call: ExprId<'db>) -> NarrowingVec<'db> {
        self.graph.non_null_result(self.db, call)
    }

    /// Fold one arm into the common exit and enter the next arm.
    pub fn finish_alternative(&mut self) {
        let entry = self.take_continuation();
        let exits = self.take_continuation();
        let joined = self.join_nodes(exits, self.graph.current);
        self.hold_continuation(joined);
        self.follow_point(entry);
    }

    /// Resume the most recently saved edge.
    pub fn follow_continuation(&mut self) {
        let node = self.take_continuation();
        self.follow_point(node);
    }

    /// Resume the edge saved at a loop's entry, whose facts hold wherever
    /// the loop `exits`. A loop that no jump or test leaves ends the flow.
    pub fn leave_loop(&mut self, exits: bool) {
        self.follow_continuation();
        if !exits {
            self.end_normal_flow();
        }
    }
}

/// Whether `fact` only says what a place isn't.
fn excludes(fact: &Narrowing<'_>) -> bool {
    matches!(fact, Narrowing::IsNotType(_) | Narrowing::NotEqualTo(_))
}
