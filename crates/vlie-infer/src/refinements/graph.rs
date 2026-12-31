// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Persistent flow points and incoming edges during inference.

use std::collections::BinaryHeap;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use vlie_hir::{
    ExprId,
    flow::{FlowEdgeKind, FlowPoint, FlowSkeleton},
};
use vlie_salsa::Db;

use super::{
    FlowFacts, InferenceFlow, NarrowTarget, NarrowingVec, PendingTryEdges, loops::PendingLoopEdges,
};

/// A flow point of the inference walk. Values are arena indices into the
/// current body's inference graph and never cross a query boundary.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct FlowNodeId(pub(super) usize);

struct IncomingEdge {
    source: FlowNodeId,
    dead: bool,
}

pub(super) struct FlowNode<'db> {
    incoming: SmallVec<[IncomingEdge; 2]>,
    facts: FlowFacts<'db>,
    point: Option<FlowPoint<'db>>,
    reachable: bool,
}

/// The graph is append-only. A saved point never changes when the walk
/// takes another edge from it; the current point alone can acquire facts.
pub(super) struct RefinementGraph<'db> {
    pub(super) nodes: Vec<FlowNode<'db>>,
    pub(super) current: FlowNodeId,
    pub(super) points: FxHashMap<vlie_hir::flow::FlowPoint<'db>, FlowNodeId>,
    pub(super) skeleton: Arc<FlowSkeleton<'db>>,
    /// Edges waiting for their alternative continuation to be attributed.
    pub(super) pending: Vec<FlowNodeId>,
    /// Exceptional and abrupt edges waiting for an active region's end.
    pub(super) try_regions: Vec<PendingTryEdges<'db>>,
    pub(super) loop_regions: Vec<PendingLoopEdges<'db>>,
    pub(super) nonlocal_loop_jumps: FxHashMap<ExprId<'db>, Vec<vlie_hir::NonLocalLoopJump<'db>>>,
    /// A safe-call's non-null result path and its ordinary join. These refer
    /// to the same persistent states used by control flow and value facts.
    value_outcomes: FxHashMap<ExprId<'db>, (FlowNodeId, FlowNodeId)>,
}

impl<'db> RefinementGraph<'db> {
    pub(super) fn new(skeleton: Arc<FlowSkeleton<'db>>) -> Self {
        let entry = FlowNode {
            incoming: SmallVec::new(),
            facts: FlowFacts::default(),
            point: Some(FlowPoint::BodyEntry),
            reachable: true,
        };
        let mut points = FxHashMap::default();
        points.insert(FlowPoint::BodyEntry, FlowNodeId(0));
        Self {
            nodes: vec![entry],
            current: FlowNodeId(0),
            points,
            skeleton,
            pending: Vec::new(),
            try_regions: Vec::new(),
            loop_regions: Vec::new(),
            nonlocal_loop_jumps: FxHashMap::default(),
            value_outcomes: FxHashMap::default(),
        }
    }

    pub(super) fn facts(&self, node: FlowNodeId) -> &FlowFacts<'db> {
        &self.nodes[node.0].facts
    }

    pub(super) fn current(&self) -> &FlowFacts<'db> {
        self.facts(self.current)
    }

    pub(super) fn current_mut(&mut self) -> &mut FlowFacts<'db> {
        &mut self.nodes[self.current.0].facts
    }

    pub(super) fn reaches(&self, node: FlowNodeId) -> bool {
        self.nodes[node.0].reachable
    }

    pub(super) fn dead_from(&mut self, from: FlowNodeId) -> FlowNodeId {
        let facts = self.facts(from).clone();
        let node = self.node(smallvec::smallvec![from], facts);
        self.nodes[node.0].reachable = false;
        self.nodes[node.0].incoming[0].dead = true;
        node
    }

    pub(super) fn unreached(&mut self) -> FlowNodeId {
        let node = self.node(SmallVec::new(), FlowFacts::default());
        self.nodes[node.0].reachable = false;
        node
    }

    /// A nested callable is analyzed from its own entry. The lexical state
    /// supplies captured facts, even if the literal appears in dead code.
    pub(super) fn enter_callable(&mut self) {
        let node = self.snapshot();
        self.enter_from(node);
        self.nodes[self.current.0].reachable = true;
        self.nodes[self.current.0].incoming[0].dead = false;
    }

    pub(super) fn node(
        &mut self,
        incoming: SmallVec<[FlowNodeId; 2]>,
        facts: FlowFacts<'db>,
    ) -> FlowNodeId {
        let id = FlowNodeId(self.nodes.len());
        let edges: SmallVec<[IncomingEdge; 2]> = incoming
            .into_iter()
            .map(|source| IncomingEdge {
                source,
                dead: !self.reaches(source),
            })
            .collect();
        let reachable = edges.is_empty() || edges.iter().any(|edge| !edge.dead);
        self.nodes.push(FlowNode {
            incoming: edges,
            facts,
            point: None,
            reachable,
        });
        id
    }

    pub(super) fn derive(
        &mut self,
        from: FlowNodeId,
        transfer: impl FnOnce(&mut FlowFacts<'db>),
    ) -> FlowNodeId {
        let mut facts = self.facts(from).clone();
        transfer(&mut facts);
        self.node(smallvec::smallvec![from], facts)
    }

    pub(super) fn enter_from(&mut self, from: FlowNodeId) {
        self.current = self.derive(from, |_| {});
    }

    pub(super) fn snapshot(&mut self) -> FlowNodeId {
        let node = self.current;
        self.enter_from(node);
        node
    }

    /// Trace active transfer states to the last attributed structural points.
    fn origins(&self, from: FlowNodeId) -> FxHashSet<FlowPoint<'db>> {
        let mut points = FxHashSet::default();
        if let Some(point) = self.nodes[from.0].point {
            points.insert(point);
            return points;
        }
        let mut seen = FxHashSet::default();
        let mut pending = vec![from];
        while let Some(node) = pending.pop() {
            if !seen.insert(node) {
                continue;
            }
            let state = &self.nodes[node.0];
            if let Some(point) = state.point {
                points.insert(point);
            } else {
                pending.extend(
                    state
                        .incoming
                        .iter()
                        .filter(|edge| !state.reachable || !edge.dead)
                        .map(|edge| edge.source),
                );
            }
        }
        points
    }

    /// The edge taken by attribution may pass through synthetic structural
    /// decisions. Dead continuations retain facts for recovery but do not
    /// contribute at a live join. Absent or repeated points may add edges.
    fn structural_path_live(&self, from: FlowNodeId, point: FlowPoint<'db>) -> Option<bool> {
        if self.skeleton.predecessors(point).is_empty() {
            return None;
        }
        let origins = self.origins(from);
        if origins.contains(&point) {
            return Some(true);
        }
        let mut pending = vec![(point, true)];
        let mut seen = FxHashSet::default();
        let mut dead_path = false;
        while let Some((point, live)) = pending.pop() {
            if !seen.insert((point, live)) {
                continue;
            }
            for &(source, kind) in self.skeleton.predecessors(point) {
                let live = live && kind != FlowEdgeKind::Dead;
                if origins.contains(&source) {
                    if live {
                        return Some(true);
                    }
                    dead_path = true;
                } else if !matches!(
                    source,
                    FlowPoint::Enter(_)
                        | FlowPoint::Exit(_)
                        | FlowPoint::Class(_)
                        | FlowPoint::BodyEntry
                        | FlowPoint::BodyExit
                        | FlowPoint::LambdaReturn(_)
                ) {
                    pending.push((source, live));
                }
            }
        }
        dead_path.then_some(false)
    }

    fn attribute(&mut self, from: FlowNodeId, point: FlowPoint<'db>, dead: bool) -> FlowNodeId {
        let dead = dead || self.structural_path_live(from, point) == Some(false);
        let node = if dead {
            self.dead_from(from)
        } else {
            self.derive(from, |_| {})
        };
        self.nodes[node.0].point = Some(point);
        self.points.insert(point, node);
        node
    }

    pub(super) fn record_point(&mut self, point: FlowPoint<'db>) {
        if let FlowPoint::Exit(vlie_hir::HirNode::Expr(lambda)) = point
            && self.points.contains_key(&FlowPoint::InvokeLambda(lambda))
            && self.points.contains_key(&point)
        {
            // Attribution of an in-place body may finish after the literal
            // value was produced. Its invocation does not replace creation.
            return;
        }
        let node = self.attribute(self.current, point, false);
        self.enter_from(node);
    }

    /// Attribute both structural outcomes with the condition's incoming
    /// facts. The walk follows one edge and leaves the other waiting for its
    /// own condition transfer and attribution.
    pub(super) fn fork_condition(&mut self, expr: ExprId<'db>, takes_true: bool) {
        let from = self.current;
        let alternative = self.attribute(
            from,
            FlowPoint::Outcome {
                expr,
                value: !takes_true,
            },
            false,
        );
        self.pending.push(alternative);
        let taken = self.attribute(
            from,
            FlowPoint::Outcome {
                expr,
                value: takes_true,
            },
            false,
        );
        self.enter_from(taken);
    }

    /// Reserve a postponed literal's entry at the lexical site, even when
    /// its body must wait for the candidate's input types.
    pub(super) fn reserve_lambda_entry(&mut self, lambda: ExprId<'db>) -> FlowNodeId {
        match self.skeleton.lambda_entry(lambda) {
            Some(point) => self.attribute(self.current, point, false),
            None => self.snapshot(),
        }
    }

    pub(super) fn record_invocation(&mut self, lambda: ExprId<'db>) {
        if self.skeleton.lambda_call(lambda).is_some() {
            let creation = FlowPoint::Exit(vlie_hir::HirNode::Expr(lambda));
            if !self.points.contains_key(&creation) {
                self.record_point(creation);
            }
            self.record_point(FlowPoint::InvokeLambda(lambda));
        }
    }

    /// Attach local returns and normally completing body paths to their
    /// callable's completion point, including postponed attribution.
    pub(super) fn record_lambda_exit(&mut self, lambda: ExprId<'db>, exit: Option<FlowNodeId>) {
        self.attribute(
            exit.unwrap_or(self.current),
            FlowPoint::LambdaReturn(lambda),
            exit.is_none(),
        );
    }

    pub(super) fn lambda_outcomes(&self) -> Vec<(ExprId<'db>, bool)> {
        self.points
            .iter()
            .filter_map(|(&point, &node)| match point {
                FlowPoint::LambdaReturn(lambda) => Some((lambda, self.reaches(node))),
                _ => None,
            })
            .collect()
    }

    /// Predecessors have smaller arena indices. Visit both histories from
    /// newest to oldest, stopping at their nearest common predecessor.
    fn common_ancestor(&self, left: FlowNodeId, right: FlowNodeId) -> Option<FlowNodeId> {
        if left == right {
            return Some(left);
        }
        let mut pending = BinaryHeap::from([(left, 1_u8), (right, 2_u8)]);
        let mut seen = FxHashMap::<FlowNodeId, u8>::default();
        while let Some((node, side)) = pending.pop() {
            let previous = seen.entry(node).or_default();
            if *previous & side != 0 {
                continue;
            }
            *previous |= side;
            if *previous == 3 {
                return Some(node);
            }
            let state = &self.nodes[node.0];
            pending.extend(
                state
                    .incoming
                    .iter()
                    .filter(|edge| !state.reachable || !edge.dead)
                    .map(|edge| (edge.source, side)),
            );
        }
        None
    }

    pub(super) fn join(
        &mut self,
        db: &'db dyn Db,
        view: vlie_def::ClassViewKey<'db>,
        left: FlowNodeId,
        right: FlowNodeId,
    ) -> FlowNodeId {
        let node = self.node(smallvec::smallvec![left, right], FlowFacts::default());
        let incoming = &self.nodes[node.0].incoming;
        let left = &incoming[0];
        let right = &incoming[1];
        let facts = match (left.dead, right.dead) {
            (true, false) => self.facts(right.source).clone(),
            (false, true) => self.facts(left.source).clone(),
            _ => {
                let left_facts = self.facts(left.source);
                let right_facts = self.facts(right.source);
                let ancestor = (!Arc::ptr_eq(&left_facts.aliases, &right_facts.aliases)
                    && !(left_facts.aliases.is_empty() && right_facts.aliases.is_empty()))
                .then(|| self.common_ancestor(left.source, right.source))
                .flatten()
                .map(|node| self.facts(node));
                InferenceFlow::merge_facts_with_ancestor(
                    db,
                    view,
                    left_facts,
                    Some(right_facts),
                    ancestor,
                )
            }
        };
        self.nodes[node.0].facts = facts;
        node
    }

    pub(super) fn record_value_outcome(
        &mut self,
        expr: ExprId<'db>,
        ran: FlowNodeId,
        join: FlowNodeId,
    ) {
        self.value_outcomes.insert(expr, (ran, join));
    }

    /// Facts true only on the value-producing edge. Compare identities in
    /// the two graph states so surviving copied values retain the guarantee.
    pub(super) fn non_null_result(&self, db: &'db dyn Db, expr: ExprId<'db>) -> NarrowingVec<'db> {
        let Some(&(ran, joined)) = self.value_outcomes.get(&expr) else {
            return Vec::new();
        };
        let mut lost = NarrowingVec::new();
        let joined_facts = self.facts(joined);
        let ran_facts = self.facts(ran);
        let mut narrowed: Vec<_> = ran_facts.narrowings.iter().collect();
        narrowed.sort_by(|(a, _), (b, _)| crate::context::cmp_narrow_target(db, a, b));
        for (target, facts) in narrowed {
            for place in ran_facts.aliases.places_for(target) {
                let joined = joined_facts.aliases.representative(&place);
                let kept = joined_facts.narrowings.get(&joined);
                for fact in facts {
                    let entry = (joined.clone(), fact.clone());
                    if kept.is_none_or(|kept| !kept.contains(fact)) && !lost.contains(&entry) {
                        lost.push(entry);
                    }
                }
            }
        }
        lost
    }

    pub(super) fn clear(
        &mut self,
        node: FlowNodeId,
        targets: &FxHashSet<NarrowTarget<'db>>,
    ) -> FlowNodeId {
        self.derive(node, |facts| facts.clear_targets(targets))
    }

    pub(super) fn finally_exit(
        &mut self,
        db: &'db dyn Db,
        entry: FlowNodeId,
        finally: FlowNodeId,
        writes: &FxHashSet<NarrowTarget<'db>>,
    ) -> FlowNodeId {
        let mut facts = self.facts(entry).clone();
        facts.clear_targets(writes);
        facts.overlay(db, self.facts(finally));
        let reachable = self.reaches(entry) && self.reaches(finally);
        let node = self.node(smallvec::smallvec![entry, finally], facts);
        let state = &mut self.nodes[node.0];
        state.reachable = reachable;
        if !reachable {
            for edge in &mut state.incoming {
                edge.dead = true;
            }
        }
        node
    }
}
