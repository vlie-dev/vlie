// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Structural flow of Java and Kotlin bodies, before expression types exist.

mod build;
mod plan;
#[cfg(test)]
mod tests;

use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use vlie_salsa::Db;

use crate::{Body, BodyWithSourceMap, Expr, ExprId, FunctionLoc, HirNode, InnerClass, Pat, PatId};
use plan::FlowPlan;
pub use plan::{FlowArm, FlowControl, FlowJumpKind, FlowTransfer, PatternTest};

/// Cap on distinct `(point, context)` states explored by
/// [`FlowSkeleton::reachable_using`]. Deeply nested `try`/`finally` blocks can
/// multiply pending continuation routes (`O(R^d)`), so once the
/// context-sensitive walk reaches this budget it falls back to a context-free
/// point walk (`O(V + E)`), keeping reachability sound and bounded (`REQ-9889`).
const MAX_REACHABLE_STATES: usize = 65_536;

/// The entry or exit of a HIR expression, statement, or class declaration.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum FlowPoint<'db> {
    /// Before evaluating a node.
    Enter(HirNode<'db>),
    /// After evaluating a node.
    Exit(HirNode<'db>),
    /// A declaration of a class in the body.
    Class(InnerClass),
    /// The separate result of a boolean expression used as a condition.
    Outcome {
        /// The tested expression.
        expr: ExprId<'db>,
        /// Which outcome of the test reaches this point.
        value: bool,
    },
    /// A test of a match pattern after evaluating its operands.
    Pattern(PatId<'db>),
    /// An unmatched switch or when.
    MatchMiss(ExprId<'db>),
    /// The choice of evaluating a default parameter value or supplying it.
    DefaultArgument(ExprId<'db>),
    /// Entry to the body, before default arguments.
    BodyEntry,
    /// Completion of the body by its last expression.
    BodyExit,
    /// An explicit return from the function containing this graph.
    ReturnExit,
    /// A candidate invocation after all the enclosing call arguments evaluate.
    InvokeLambda(ExprId<'db>),
    /// A local return from a function literal, or normal body completion.
    LambdaReturn(ExprId<'db>),
    /// An exception that leaves a nested callable.
    LambdaAbruptExit(ExprId<'db>),
    /// The exceptional dispatch of a try body with catch clauses.
    CatchDispatch(ExprId<'db>),
    /// Begin a particular continuation's execution of a shared finally.
    FinallyEnter {
        /// The finally body being entered.
        clause: ExprId<'db>,
        /// Identity of the suspended continuation.
        route: usize,
    },
    /// Resume that continuation after the shared finally completes normally.
    FinallyResume {
        /// The finally body that completed.
        clause: ExprId<'db>,
        /// Identity of the suspended continuation.
        route: usize,
    },
    /// An uncaught exception or a malformed jump.
    AbruptExit,
}

/// What causes a structural edge. Type-dependent decisions can restrict these
/// edges when inference knows the values and the calls on their endpoints.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum FlowEdgeKind {
    /// Ordinary evaluation order.
    Normal,
    /// One possible branch.
    Branch,
    /// A condition is true, or a pattern matches.
    True,
    /// A condition is false, or a pattern fails to match.
    False,
    /// A nullable operand is not null.
    NonNull,
    /// A nullable operand is null.
    Null,
    /// The next iteration of a loop.
    Back,
    /// A break, continue, yield, or invalid jump.
    Jump,
    /// An explicit function return.
    Return,
    /// A throw or propagation of an exception.
    Throw,
    /// Lexical continuation of an abrupt expression, needed for recovery
    /// and Kotlin's conservative pre-resolution assignment analysis.
    Dead,
    /// From a function literal to its body.
    LambdaEntry,
    /// Back to the site that owns a function literal.
    LambdaExit,
    /// An exceptional continuation.
    Catch,
    /// Continuation through a finally clause.
    Finally,
}

/// A directed edge in the structural graph.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct FlowEdge<'db> {
    /// The destination.
    pub target: FlowPoint<'db>,
    /// The rule governing traversal of this edge.
    pub kind: FlowEdgeKind,
}

/// Reachability result from [`FlowSkeleton::reachable`] or
/// [`FlowSkeleton::reachable_with_potential_exceptions`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reachable<'db> {
    /// Reachable flow points.
    pub points: FxHashSet<FlowPoint<'db>>,
    /// Whether the context-sensitive walk exceeded `MAX_REACHABLE_STATES` and
    /// fell back to a context-free over-approximation.
    pub budget_exhausted: bool,
}

impl<'db> Reachable<'db> {
    /// Whether `point` is in the reachable set.
    pub fn contains(&self, point: &FlowPoint<'db>) -> bool {
        self.points.contains(point)
    }

    /// Whether context-sensitive state exploration hit its budget and fell
    /// back to a context-free walk.
    pub fn is_budget_exhausted(&self) -> bool {
        self.budget_exhausted
    }
}

/// The structural target of every break and continue in a body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JumpTargets<'db> {
    owners: FxHashMap<ExprId<'db>, ExprId<'db>>,
}

impl<'db> JumpTargets<'db> {
    /// The loop, labeled block, or switch the jump leaves or continues.
    pub fn owner(&self, jump: ExprId<'db>) -> Option<ExprId<'db>> {
        self.owners.get(&jump).copied()
    }
}

impl<'db> Body<'db> {
    /// Whether a switch or when pattern covers its selector without a type
    /// decision. A default merged into an `Or` of case labels is irrefutable.
    pub(crate) fn pattern_is_irrefutable(&self, pat: PatId<'db>) -> bool {
        if (pat.into_raw().into_u32() as usize) >= self.pats.len() {
            return false;
        }
        match &self.pats[pat] {
            Pat::Wild | Pat::Bind { subpat: None, .. } => return true,
            Pat::Or(_) => {}
            _ => return false,
        }
        let mut pending = vec![pat];
        let mut visited = FxHashSet::default();
        while let Some(pat) = pending.pop() {
            if (pat.into_raw().into_u32() as usize) >= self.pats.len() || !visited.insert(pat) {
                continue;
            }
            match &self.pats[pat] {
                Pat::Wild | Pat::Bind { subpat: None, .. } => return true,
                Pat::Or(parts) => pending.extend(parts.iter().copied()),
                _ => {}
            }
        }
        false
    }
}

/// How far the branches of a Kotlin `when` with a subject and no `else`
/// cover the values the subject can have.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WhenCoverage {
    /// Every value has a branch, or data flow ruled it out.
    Exhaustive,
    /// A value has no branch. `finite` says that the subject is a
    /// `Boolean`, an enum or a sealed type, which kotlinc requires a `when`
    /// statement to cover too.
    Missing { finite: bool },
    /// A type involved didn't resolve or a hierarchy can't be read, so
    /// neither answer is proven.
    Unknown,
}

/// The pending continuations of shared finally clauses on a control path.
/// A materializer can use this in a block key to keep routes distinct.
///
/// Backed by an optional shared slice so unchanged paths clone in `O(1)`
/// without heap allocation.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
struct FlowContext<'db> {
    routes: Option<Arc<[(ExprId<'db>, usize)]>>,
}

impl<'db> FlowContext<'db> {
    fn as_slice(&self) -> &[(ExprId<'db>, usize)] {
        self.routes.as_deref().unwrap_or(&[])
    }

    fn from_vec(routes: Vec<(ExprId<'db>, usize)>) -> Self {
        Self {
            routes: (!routes.is_empty()).then(|| Arc::from(routes)),
        }
    }

    fn push_unique(&self, entry: (ExprId<'db>, usize)) -> Self {
        let slice = self.as_slice();
        if slice.contains(&entry) {
            return self.clone();
        }
        let mut next = Vec::with_capacity(slice.len() + 1);
        next.extend_from_slice(slice);
        next.push(entry);
        Self::from_vec(next)
    }

    fn pop(&self) -> Self {
        let slice = self.as_slice();
        if slice.len() <= 1 {
            Self::default()
        } else {
            Self {
                routes: Some(Arc::from(&slice[..slice.len() - 1])),
            }
        }
    }

    fn retain_not_in(&self, abandoned: &[ExprId<'db>]) -> Self {
        let slice = self.as_slice();
        if !slice.iter().any(|(clause, _)| abandoned.contains(clause)) {
            return self.clone();
        }
        let next: Vec<_> = slice
            .iter()
            .copied()
            .filter(|(clause, _)| !abandoned.contains(clause))
            .collect();
        Self::from_vec(next)
    }
}

/// The untyped structural edges of a HIR body. The graph uses HIR identities
/// only; its nodes carry no syntax handles or inferred types.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlowSkeleton<'db> {
    successors: FxHashMap<FlowPoint<'db>, SmallVec<[FlowEdge<'db>; 2]>>,
    predecessors: FxHashMap<FlowPoint<'db>, SmallVec<[(FlowPoint<'db>, FlowEdgeKind); 2]>>,
    plan: Arc<FlowPlan<'db>>,
    exception_entries: Vec<FlowPoint<'db>>,
    lambdas: FxHashMap<ExprId<'db>, (ExprId<'db>, FlowPoint<'db>)>,
    abandoned: FxHashMap<(FlowPoint<'db>, FlowPoint<'db>), Box<[ExprId<'db>]>>,
}

impl<'db> FlowSkeleton<'db> {
    /// Build the same structural graph for an owned synthetic body, whose
    /// arena does not correspond to a cached function-body query.
    pub fn of_body(source: &BodyWithSourceMap<'db>, kotlin: bool) -> Self {
        let classes = local_classes_by_block(source);
        let anonymous = anonymous_classes_in_body(source);
        build::build_skeleton(&Arc::new(plan::project(
            source, &classes, &anonymous, kotlin,
        )))
    }

    /// Build the same skeleton from a synthetic body with no source map.
    pub fn of_raw_body(body: &Body<'db>, kotlin: bool) -> Self {
        build::build_skeleton(&Arc::new(plan::project_raw(body, kotlin)))
    }

    /// The shared structural jump relation.
    pub fn jump_targets(&self) -> &JumpTargets<'db> {
        &self.plan.jump_targets
    }

    /// The structural instruction for a particular lowered node.
    pub fn control(&self, node: HirNode<'db>) -> Option<&FlowControl<'db>> {
        self.plan
            .instruction(node)
            .map(|instruction| &instruction.control)
    }

    /// The immediate lexical children of a lowered node, in source order.
    pub fn children(&self, node: HirNode<'db>) -> &[HirNode<'db>] {
        self.plan
            .instruction(node)
            .map_or(&[], |instruction| &instruction.children)
    }

    /// All structural instructions in traversal order.
    pub fn controls(&self) -> impl Iterator<Item = (HirNode<'db>, &FlowControl<'db>)> + '_ {
        self.plan
            .nodes
            .iter()
            .map(|instruction| (instruction.node, &instruction.control))
    }

    /// The direct call taking this literal, including annotated arguments.
    pub fn lambda_call(&self, lambda: ExprId<'db>) -> Option<ExprId<'db>> {
        self.plan.lambda_calls.get(&lambda).copied()
    }

    /// The candidate invocations of a call, in structural evaluation order.
    pub fn call_lambdas(&self, call: ExprId<'db>) -> &[ExprId<'db>] {
        self.plan.call_lambdas.get(&call).map_or(&[], Vec::as_slice)
    }

    /// The call's invocation point, or the detached function's lexical entry.
    pub fn lambda_invocation_point(&self, lambda: ExprId<'db>) -> FlowPoint<'db> {
        if self.lambda_call(lambda).is_some() {
            FlowPoint::InvokeLambda(lambda)
        } else {
            enter(lambda)
        }
    }

    /// The HIR body of a nested function literal.
    pub fn lambda_body(&self, lambda: ExprId<'db>) -> Option<ExprId<'db>> {
        self.lambdas.get(&lambda).map(|&(body, _)| body)
    }

    /// The first point of the literal's invocation, including parameter defaults.
    pub fn lambda_entry(&self, lambda: ExprId<'db>) -> Option<FlowPoint<'db>> {
        self.lambdas.get(&lambda).map(|&(_, entry)| entry)
    }

    /// The sources and kinds of edges entering `point`.
    pub fn predecessors(&self, point: FlowPoint<'db>) -> &[(FlowPoint<'db>, FlowEdgeKind)] {
        self.predecessors
            .get(&point)
            .map_or(&[], SmallVec::as_slice)
    }

    /// The optional default values evaluated before the body's root.
    pub fn root_defaults(&self) -> &[ExprId<'db>] {
        &self.plan.defaults
    }

    /// The first point reached if evaluating this expression throws. The
    /// typed stage can attach a Nothing expression's exceptional exit to a
    /// shared lexical route already reserved in the structural graph.
    pub fn exception_exit(&self, expr: ExprId<'db>) -> FlowPoint<'db> {
        self.plan
            .exception_indices
            .get(&expr)
            .and_then(|&index| self.exception_entries.get(index).copied())
            .unwrap_or(FlowPoint::AbruptExit)
    }

    /// The complete lexical exception transfer, including its finally clauses.
    pub fn exception_transfer(&self, expr: ExprId<'db>) -> Option<&FlowTransfer<'db>> {
        self.plan
            .exception_indices
            .get(&expr)
            .and_then(|&index| self.plan.exceptions.get(index))
    }

    /// The edges leaving `point`.
    pub fn successors(&self, point: FlowPoint<'db>) -> &[FlowEdge<'db>] {
        self.successors.get(&point).map_or(&[], SmallVec::as_slice)
    }

    /// All structural edges. Consumers that display them should sort by
    /// their HIR point identity for deterministic output.
    pub fn edges(&self) -> impl Iterator<Item = (FlowPoint<'db>, FlowEdge<'db>)> + '_ {
        self.successors
            .iter()
            .flat_map(|(&point, edges)| edges.iter().map(move |&edge| (point, edge)))
    }

    /// Advance an edge with its pending finally continuations. Only the
    /// matching invocation of a finally may resume its pending path.
    fn successor_context(
        &self,
        from: FlowPoint<'db>,
        edge: FlowEdge<'db>,
        context: &FlowContext<'db>,
    ) -> Option<FlowContext<'db>> {
        let mut next = context.clone();
        if let Some(abandoned) = self.abandoned.get(&(from, edge.target)) {
            next = next.retain_not_in(abandoned);
        }
        if edge.kind == FlowEdgeKind::Throw
            && let FlowPoint::Exit(HirNode::Expr(expr)) = from
            && edge.target == self.exception_exit(expr)
            && let Some(transfer) = self.exception_transfer(expr)
        {
            next = next.retain_not_in(&transfer.abandoned);
        }
        match edge.target {
            FlowPoint::FinallyEnter { clause, route } => {
                next = next.push_unique((clause, route));
            }
            FlowPoint::FinallyResume { clause, route } => {
                if let Some(&active) = next.as_slice().last() {
                    if active != (clause, route) {
                        return None;
                    }
                    next = next.pop();
                }
                // A traversal beginning inside a finally (e.g. at a closure)
                // has no incoming route and considers all outgoing routes.
            }
            _ => {}
        }
        Some(next)
    }

    /// The points that a policy on edge kinds allows to follow `start`.
    pub fn reachable(
        &self,
        start: FlowPoint<'db>,
        follows: impl Fn(FlowEdgeKind) -> bool,
    ) -> Reachable<'db> {
        self.reachable_using(start, follows, |_| None)
    }

    /// Pre-resolution capture analysis also follows potential exceptional
    /// exits. A closure declared before an operation that can fail may run
    /// after a write in that operation's catch or finally continuation.
    pub fn reachable_with_potential_exceptions(&self, start: FlowPoint<'db>) -> Reachable<'db> {
        self.reachable_using(
            start,
            |_| true,
            |point| match point {
                FlowPoint::Exit(HirNode::Expr(expr)) => Some(FlowEdge {
                    target: self.exception_exit(expr),
                    kind: FlowEdgeKind::Throw,
                }),
                _ => None,
            },
        )
    }

    fn reachable_using(
        &self,
        start: FlowPoint<'db>,
        follows: impl Fn(FlowEdgeKind) -> bool,
        extra: impl Fn(FlowPoint<'db>) -> Option<FlowEdge<'db>>,
    ) -> Reachable<'db> {
        let initial = match start {
            FlowPoint::FinallyEnter { clause, route } => {
                FlowContext::default().push_unique((clause, route))
            }
            _ => FlowContext::default(),
        };
        let mut pending = vec![(start, initial)];
        let mut seen = FxHashSet::default();
        let mut points = FxHashSet::default();
        let mut budget_exhausted = false;
        while let Some((point, context)) = pending.pop() {
            if seen.len() >= MAX_REACHABLE_STATES {
                budget_exhausted = true;
                drop(seen);
                let mut fallback = vec![point];
                fallback.extend(pending.into_iter().map(|(p, _)| p));
                let mut fallback_seen = FxHashSet::default();
                while let Some(point) = fallback.pop() {
                    if fallback_seen.insert(point) {
                        points.insert(point);
                        fallback.extend(
                            self.successors(point)
                                .iter()
                                .copied()
                                .chain(extra(point))
                                .filter(|edge| follows(edge.kind))
                                .map(|edge| edge.target),
                        );
                    }
                }
                break;
            }
            if seen.insert((point, context.clone())) {
                points.insert(point);
                pending.extend(
                    self.successors(point)
                        .iter()
                        .copied()
                        .chain(extra(point))
                        .filter_map(|edge| {
                            if !follows(edge.kind) {
                                return None;
                            }
                            self.successor_context(point, edge, &context)
                                .map(|next| (edge.target, next))
                        }),
                );
            }
        }
        Reachable {
            points,
            budget_exhausted,
        }
    }

    fn edge(&mut self, from: FlowPoint<'db>, to: FlowPoint<'db>, kind: FlowEdgeKind) {
        let edges = self.successors.entry(from).or_default();
        let edge = FlowEdge { target: to, kind };
        if !edges.contains(&edge) {
            edges.push(edge);
            self.predecessors.entry(to).or_default().push((from, kind));
        }
    }
}

fn enter<'db>(expr: ExprId<'db>) -> FlowPoint<'db> {
    FlowPoint::Enter(HirNode::Expr(expr))
}
fn exit<'db>(expr: ExprId<'db>) -> FlowPoint<'db> {
    FlowPoint::Exit(HirNode::Expr(expr))
}

fn outcome<'db>(expr: ExprId<'db>, value: bool) -> FlowPoint<'db> {
    FlowPoint::Outcome { expr, value }
}

fn local_classes_by_block<'db>(
    source: &BodyWithSourceMap<'db>,
) -> FxHashMap<rowan::TextRange, Vec<(rowan::TextSize, InnerClass)>> {
    let mut classes: FxHashMap<rowan::TextRange, Vec<(rowan::TextSize, InnerClass)>> =
        FxHashMap::default();
    if source.body.local_classes.is_empty() {
        return classes;
    }
    let mut blocks: Vec<rowan::TextRange> = source
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| {
            matches!(expr, Expr::Block { .. })
                .then(|| source.source_map.block_scope_range_in_body(id))
                .filter(|range| !range.is_empty())
        })
        .collect();
    if blocks.is_empty() {
        return classes;
    }
    // Sort outer blocks before inner blocks: ascending start, descending end.
    blocks.sort_unstable_by(|a, b| {
        a.start()
            .cmp(&b.start())
            .then_with(|| b.end().cmp(&a.end()))
    });
    blocks.dedup();

    let mut locals: Vec<(rowan::TextRange, u32)> = source
        .body
        .local_classes
        .iter()
        .enumerate()
        .filter_map(|(index, info)| {
            if info.parent_local_index.is_some() || info.parent_anonymous_index.is_some() {
                return None;
            }
            let declared = info.declaration_site.range_in_body();
            if declared.is_empty() {
                return None;
            }
            u32::try_from(index).ok().map(|idx| (declared, idx))
        })
        .collect();
    locals.sort_unstable_by_key(|(declared, index)| (declared.start(), declared.end(), *index));

    let mut open: Vec<rowan::TextRange> = Vec::new();
    let mut block_idx = 0usize;
    for (declared, index) in locals {
        while block_idx < blocks.len() && blocks[block_idx].start() <= declared.start() {
            let block = blocks[block_idx];
            block_idx += 1;
            if block.end() <= declared.start() {
                continue;
            }
            while open.last().is_some_and(|top| top.end() <= block.start()) {
                open.pop();
            }
            open.push(block);
        }
        while open.last().is_some_and(|top| top.end() <= declared.start()) {
            open.pop();
        }
        if let Some(block) = open
            .iter()
            .rev()
            .copied()
            .find(|block| *block != declared && block.contains_range(declared))
        {
            classes
                .entry(block)
                .or_default()
                .push((declared.start(), InnerClass::Local(index)));
        }
    }
    classes
}

fn anonymous_classes_in_body<'db>(
    source: &BodyWithSourceMap<'db>,
) -> FxHashMap<vlie_salsa::TypeId<'db>, InnerClass> {
    let mut anonymous = FxHashMap::default();
    if source.body.anonymous_classes.is_empty() {
        return anonymous;
    }
    let mut unmatched = Vec::new();
    for (index, info) in source.body.anonymous_classes.iter().enumerate() {
        let Ok(index) = u32::try_from(index) else {
            continue;
        };
        let Some(ptr) = info.declaration_site.as_ref() else {
            continue;
        };
        if let Some(&expr_id) = source.source_map.expr_for_source(ptr)
            && let Expr::NewAnonymous {
                anonymous_type_id, ..
            } = source.body.exprs[expr_id]
        {
            anonymous.insert(anonymous_type_id, InnerClass::Anonymous(index));
        } else {
            let range = ptr.range_in_body();
            if !range.is_empty() {
                unmatched.push((index, range));
            }
        }
    }
    if !unmatched.is_empty() {
        let mut exact: FxHashMap<
            rowan::TextRange,
            SmallVec<[(usize, vlie_salsa::TypeId<'db>); 1]>,
        > = FxHashMap::default();
        for (ord, (id, expr)) in source.body.exprs.iter().enumerate() {
            let Expr::NewAnonymous {
                anonymous_type_id, ..
            } = *expr
            else {
                continue;
            };
            if anonymous.contains_key(&anonymous_type_id) {
                continue;
            }
            let expr_range = source.source_map.expr_range_in_body(id);
            if !expr_range.is_empty() {
                exact
                    .entry(expr_range)
                    .or_default()
                    .push((ord, anonymous_type_id));
            }
        }
        // Reverse each bucket so `pop()` returns the earliest arena entry first.
        for bucket in exact.values_mut() {
            bucket.reverse();
        }

        // Fast path (`O(A + C)`): exact-range matches.
        unmatched.sort_unstable_by_key(|(index, range)| (range.len(), *index));
        let mut strict_unmatched: Vec<(u32, rowan::TextRange)> = Vec::new();
        for (index, decl_range) in unmatched {
            #[cfg(test)]
            ANON_MATCH_STEPS.with(|c| c.set(c.get() + 1));
            if let Some(bucket) = exact.get_mut(&decl_range)
                && let Some((_, tid)) = bucket.pop()
            {
                anonymous.insert(tid, InnerClass::Anonymous(index));
            } else {
                strict_unmatched.push((index, decl_range));
            }
        }

        // Strict-containment sweep (`O((A + C) log^2 (A + C))`) using a sorted
        // stack of open declarations and small-to-large `BinaryHeap` merges.
        if !strict_unmatched.is_empty() {
            #[derive(Copy, Clone)]
            struct HeapCandidate<'db> {
                len: rowan::TextSize,
                ord: usize,
                range: rowan::TextRange,
                tid: vlie_salsa::TypeId<'db>,
            }
            impl PartialEq for HeapCandidate<'_> {
                fn eq(&self, other: &Self) -> bool {
                    self.len == other.len && self.ord == other.ord
                }
            }
            impl Eq for HeapCandidate<'_> {}
            impl PartialOrd for HeapCandidate<'_> {
                fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                    Some(self.cmp(other))
                }
            }
            impl Ord for HeapCandidate<'_> {
                fn cmp(&self, other: &Self) -> Ordering {
                    self.len
                        .cmp(&other.len)
                        .then_with(|| self.ord.cmp(&other.ord))
                }
            }

            enum SweepEvent<'db> {
                Decl {
                    range: rowan::TextRange,
                    index: u32,
                },
                Candidate {
                    range: rowan::TextRange,
                    ord: usize,
                    tid: vlie_salsa::TypeId<'db>,
                },
            }
            impl SweepEvent<'_> {
                fn range(&self) -> rowan::TextRange {
                    match *self {
                        Self::Decl { range, .. } | Self::Candidate { range, .. } => range,
                    }
                }
                fn sort_key(
                    &self,
                ) -> (rowan::TextSize, Reverse<rowan::TextSize>, u8, Reverse<u32>) {
                    let r = self.range();
                    match *self {
                        // Declarations before candidates at equal ranges; larger
                        // `index` pushed deeper so smaller `index` closes first.
                        Self::Decl { index, .. } => {
                            (r.start(), Reverse(r.end()), 0, Reverse(index))
                        }
                        Self::Candidate { ord, .. } => {
                            (r.start(), Reverse(r.end()), 1, Reverse(ord as u32))
                        }
                    }
                }
            }

            struct OpenDecl<'db> {
                range: rowan::TextRange,
                index: u32,
                heap: BinaryHeap<HeapCandidate<'db>>,
            }

            let mut events: Vec<SweepEvent<'db>> =
                Vec::with_capacity(strict_unmatched.len() + exact.len());
            for (index, range) in strict_unmatched {
                events.push(SweepEvent::Decl { range, index });
            }
            for (range, bucket) in exact {
                for (ord, tid) in bucket {
                    events.push(SweepEvent::Candidate { range, ord, tid });
                }
            }
            events.sort_unstable_by_key(SweepEvent::sort_key);

            let close_top =
                |stack: &mut Vec<OpenDecl<'db>>,
                 anonymous: &mut FxHashMap<vlie_salsa::TypeId<'db>, InnerClass>| {
                    let mut closed = stack.pop().expect("non-empty open decl stack");
                    #[cfg(test)]
                    ANON_MATCH_STEPS.with(|c| c.set(c.get() + 1));
                    while let Some(cand) = closed.heap.pop() {
                        if closed.range.contains_range(cand.range) {
                            anonymous.insert(cand.tid, InnerClass::Anonymous(closed.index));
                            break;
                        }
                    }
                    if let Some(parent) = stack.last_mut() {
                        if closed.heap.len() > parent.heap.len() {
                            std::mem::swap(&mut parent.heap, &mut closed.heap);
                        }
                        #[cfg(test)]
                        ANON_MATCH_STEPS.with(|c| c.set(c.get() + closed.heap.len()));
                        parent.heap.extend(closed.heap);
                    }
                };

            let mut stack: Vec<OpenDecl<'db>> = Vec::new();
            for event in events {
                #[cfg(test)]
                ANON_MATCH_STEPS.with(|c| c.set(c.get() + 1));
                let r = event.range();
                while stack.last().is_some_and(|top| top.range.end() <= r.start()) {
                    close_top(&mut stack, &mut anonymous);
                }
                match event {
                    SweepEvent::Decl { range, index } => {
                        stack.push(OpenDecl {
                            range,
                            index,
                            heap: BinaryHeap::new(),
                        });
                    }
                    SweepEvent::Candidate { range, ord, tid } => {
                        if let Some(owner) = stack
                            .iter_mut()
                            .rev()
                            .find(|open| open.range.contains_range(range))
                        {
                            owner.heap.push(HeapCandidate {
                                len: range.len(),
                                ord,
                                range,
                                tid,
                            });
                        }
                    }
                }
            }
            while !stack.is_empty() {
                close_top(&mut stack, &mut anonymous);
            }
        }
    }
    anonymous
}

// SAFETY: `la_arena::Idx<T>` is an integer key with a phantom marker. The
// projection owns its vectors and contains no borrowed syntax nodes or bodies.
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
fn flow_plan<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<FlowPlan<'db>> {
    let source = crate::function_body(db, func);
    let mut classes = FxHashMap::default();
    if !source.body.local_classes.is_empty() {
        let sites = crate::body_sites(db, func);
        for (index, _) in source.body.local_classes.iter().enumerate() {
            if let Some(site) = sites.local_class_scope_in_body(index)
                && let Ok(index) = u32::try_from(index)
            {
                classes
                    .entry(site.block)
                    .or_insert_with(Vec::new)
                    .push((site.declared.start(), InnerClass::Local(index)));
            }
        }
    }
    for declarations in classes.values_mut() {
        declarations.sort_by_key(|(start, _)| *start);
    }
    let anonymous = (0..source.body.anonymous_classes.len())
        .filter_map(|index| u32::try_from(index).ok())
        .map(|index| {
            (
                crate::anonymous_class_type_id(db, func, index),
                InnerClass::Anonymous(index),
            )
        })
        .collect();
    let kotlin = db
        .lookup_file(func.file(db))
        .is_some_and(|file| file.language(db).is_kotlin());
    Arc::new(plan::project(&source, &classes, &anonymous, kotlin))
}

/// The untyped graph, cached independently of the types in a lowered body.
// SAFETY: `la_arena::Idx<T>` is an integer key with a phantom marker. The
// graph owns all its maps and edges and retains no borrowed syntax or bodies.
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn flow_skeleton<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<FlowSkeleton<'db>> {
    #[cfg(test)]
    BUILDS.with(|count| count.set(count.get() + 1));
    Arc::new(build::build_skeleton(&flow_plan(db, func)))
}

pub(crate) fn set_memo_capacity(db: &mut dyn Db, capacity: usize) {
    flow_plan::set_lru_capacity(db, capacity);
    flow_skeleton::set_lru_capacity(db, capacity);
}

#[cfg(test)]
thread_local! {
    static BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static ANON_MATCH_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
