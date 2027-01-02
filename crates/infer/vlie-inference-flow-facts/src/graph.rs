// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Persistent flow points and incoming edges during inference.

use std::collections::BinaryHeap;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use vlie_hir_queries::{ExprId, NonLocalLoopJump, flow::FlowSkeleton};
use vlie_salsa::Db;

use super::flow_state::FlowFacts;
use super::loop_refinement_edges::PendingLoopEdges;
use super::try_edges::PendingTryEdges;
use super::{NarrowTarget, NarrowingVec};

/// A flow point of the inference walk. Values are arena indices into the
/// current body's inference graph and never cross a query boundary.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FlowNodeId(usize);

struct IncomingEdge {
    source: FlowNodeId,
    dead: bool,
}

/// One persistent state of the flow and the edges that reach it.
pub(crate) struct FlowNode<'db> {
    incoming: SmallVec<[IncomingEdge; 2]>,
    facts: FlowFacts<'db>,
    reachable: bool,
}

/// The graph is append-only. A saved point never changes when the walk
/// takes another edge from it; the current point alone can acquire facts.
pub(crate) struct RefinementGraph<'db> {
    pub(crate) nodes: Vec<FlowNode<'db>>,
    pub(crate) current: FlowNodeId,
    /// The state after each attributed expression.
    pub(crate) exits: FxHashMap<ExprId<'db>, FlowNodeId>,
    /// The literals whose invocation follows their creation.
    invoked: FxHashSet<ExprId<'db>>,
    /// Whether each attributed literal can complete normally.
    pub(crate) lambda_outcomes: FxHashMap<ExprId<'db>, bool>,
    pub(crate) skeleton: Arc<FlowSkeleton<'db>>,
    /// Edges waiting for their alternative continuation to be attributed.
    pub(crate) pending: Vec<FlowNodeId>,
    /// Exceptional and abrupt edges waiting for an active region's end.
    pub(crate) try_regions: Vec<PendingTryEdges>,
    pub(crate) loop_regions: Vec<PendingLoopEdges<'db>>,
    pub(crate) nonlocal_loop_jumps: FxHashMap<ExprId<'db>, Vec<NonLocalLoopJump<'db>>>,
    /// A safe-call's non-null result path and its ordinary join. These refer
    /// to the same persistent states used by control flow and value facts.
    value_outcomes: FxHashMap<ExprId<'db>, (FlowNodeId, FlowNodeId)>,
}

impl<'db> RefinementGraph<'db> {
    pub(crate) fn new(skeleton: Arc<FlowSkeleton<'db>>) -> Self {
        let entry = FlowNode {
            incoming: SmallVec::new(),
            facts: FlowFacts::default(),
            reachable: true,
        };
        Self {
            nodes: vec![entry],
            current: FlowNodeId(0),
            exits: FxHashMap::default(),
            invoked: FxHashSet::default(),
            lambda_outcomes: FxHashMap::default(),
            skeleton,
            pending: Vec::new(),
            try_regions: Vec::new(),
            loop_regions: Vec::new(),
            nonlocal_loop_jumps: FxHashMap::default(),
            value_outcomes: FxHashMap::default(),
        }
    }

    pub(crate) fn facts(&self, node: FlowNodeId) -> &FlowFacts<'db> {
        &self.nodes[node.0].facts
    }

    pub(crate) fn current(&self) -> &FlowFacts<'db> {
        self.facts(self.current)
    }

    pub(crate) fn current_mut(&mut self) -> &mut FlowFacts<'db> {
        &mut self.nodes[self.current.0].facts
    }

    pub(crate) fn reaches(&self, node: FlowNodeId) -> bool {
        self.nodes[node.0].reachable
    }

    pub(crate) fn dead_from(&mut self, from: FlowNodeId) -> FlowNodeId {
        let facts = self.facts(from).clone();
        let node = self.node(smallvec::smallvec![from], facts);
        self.nodes[node.0].reachable = false;
        self.nodes[node.0].incoming[0].dead = true;
        node
    }

    pub(crate) fn unreached(&mut self) -> FlowNodeId {
        let node = self.node(SmallVec::new(), FlowFacts::default());
        self.nodes[node.0].reachable = false;
        node
    }

    /// A nested callable is analyzed from its own entry. The lexical state
    /// supplies captured facts, even if the literal appears in dead code.
    pub(crate) fn enter_callable(&mut self) {
        let node = self.snapshot();
        self.enter_from(node);
        self.nodes[self.current.0].reachable = true;
        self.nodes[self.current.0].incoming[0].dead = false;
    }

    pub(crate) fn node(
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
            reachable,
        });
        id
    }

    fn derive(
        &mut self,
        from: FlowNodeId,
        transfer: impl FnOnce(&mut FlowFacts<'db>),
    ) -> FlowNodeId {
        let mut facts = self.facts(from).clone();
        transfer(&mut facts);
        self.node(smallvec::smallvec![from], facts)
    }

    pub(crate) fn enter_from(&mut self, from: FlowNodeId) {
        self.current = self.derive(from, |_| {});
    }

    pub(crate) fn snapshot(&mut self) -> FlowNodeId {
        let node = self.current;
        self.enter_from(node);
        node
    }

    /// Record the state after `expr`.
    pub(crate) fn record_exit(&mut self, expr: ExprId<'db>) {
        // Attribution of an in-place body may finish after the literal
        // value was produced. Its invocation does not replace creation.
        if !self.invoked.contains(&expr) {
            let exit = self.snapshot();
            self.exits.insert(expr, exit);
        }
    }

    pub(crate) fn record_invocation(&mut self, lambda: ExprId<'db>) {
        if self.skeleton.lambda_call(lambda).is_some() {
            if !self.exits.contains_key(&lambda) {
                self.record_exit(lambda);
            }
            self.invoked.insert(lambda);
        }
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

    pub(crate) fn join(
        &mut self,
        db: &'db dyn Db,
        view: vlie_declaration_index::ClassViewKey<'db>,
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
                FlowFacts::join(db, view, left_facts, right_facts, ancestor)
            }
        };
        self.nodes[node.0].facts = facts;
        node
    }

    pub(crate) fn record_value_outcome(
        &mut self,
        expr: ExprId<'db>,
        ran: FlowNodeId,
        join: FlowNodeId,
    ) {
        self.value_outcomes.insert(expr, (ran, join));
    }

    /// Facts true only on the value-producing edge. Compare identities in
    /// the two graph states so surviving copied values retain the guarantee.
    pub(crate) fn non_null_result(&self, db: &'db dyn Db, expr: ExprId<'db>) -> NarrowingVec<'db> {
        let Some(&(ran, joined)) = self.value_outcomes.get(&expr) else {
            return Vec::new();
        };
        let mut lost = NarrowingVec::new();
        let joined_facts = self.facts(joined);
        let ran_facts = self.facts(ran);
        let mut narrowed: Vec<_> = ran_facts.narrowings.iter().collect();
        narrowed.sort_by(|(a, _), (b, _)| crate::cmp_narrow_target(db, a, b));
        for (target, facts) in narrowed {
            for place in ran_facts.aliases.places_for(target) {
                let joined = joined_facts.aliases.representative(&place);
                let kept = joined_facts.narrowings_of(&joined);
                for fact in facts {
                    let entry = (joined.clone(), fact.clone());
                    if !kept.contains(fact) && !lost.contains(&entry) {
                        lost.push(entry);
                    }
                }
            }
        }
        lost
    }

    pub(crate) fn clear(
        &mut self,
        node: FlowNodeId,
        targets: &FxHashSet<NarrowTarget<'db>>,
    ) -> FlowNodeId {
        self.derive(node, |facts| facts.clear_targets(targets))
    }

    pub(crate) fn finally_exit(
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
