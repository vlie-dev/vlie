// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Structural flow of Java and Kotlin bodies, before expression types exist.

mod build;
mod plan;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use vlie_salsa::Db;

use crate::{
    Body, BodyWithSourceMap, Expr, ExprId, FunctionLoc, HirNode, InnerClass, Pat, PatId, WalkStep,
};
use plan::FlowPlan;
pub use plan::{FlowArm, FlowControl, FlowJumpKind, FlowTransfer, PatternTest};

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

/// The structural target of every break and continue in a body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JumpTargets<'db> {
    owners: FxHashMap<ExprId<'db>, ExprId<'db>>,
}

impl<'db> JumpTargets<'db> {
    /// Resolve jump targets where a caller only has the raw HIR body. The
    /// cached skeleton supplies the same relation to normal body queries.
    pub fn of_body(body: &crate::Body<'db>, kotlin: bool) -> Self {
        let mut targets = Self::default();
        let mut ancestors = Vec::new();
        crate::walk_body(body, |step| match step {
            WalkStep::Enter(node) => {
                if let Some(expr) = node.as_expr()
                    && let Some(owner) =
                        structural_jump_owner(body, &ancestors, expr, kotlin, |id| {
                            matches!(
                                body.exprs[id],
                                Expr::Lambda {
                                    signature: Some(_),
                                    ..
                                }
                            )
                        })
                {
                    targets.owners.insert(expr, owner);
                }
                ancestors.push(node);
            }
            WalkStep::Exit(_) => {
                ancestors.pop();
            }
        });
        targets
    }

    /// The loop, labeled block, or switch the jump leaves or continues.
    pub fn owner(&self, jump: ExprId<'db>) -> Option<ExprId<'db>> {
        self.owners.get(&jump).copied()
    }
}

fn structural_jump_owner<'db>(
    body: &Body<'db>,
    ancestors: &[HirNode<'db>],
    jump: ExprId<'db>,
    kotlin: bool,
    is_function_expression: impl Fn(ExprId<'db>) -> bool,
) -> Option<ExprId<'db>> {
    let (label, continues) = match body.exprs[jump] {
        Expr::Break { label, .. } => (label, false),
        Expr::Continue { label } => (label, true),
        _ => return None,
    };
    // javac Attr.findJumpTargetNoError reports crossing a switch expression
    // but still resolves an enclosing jump target for its subsequent flow
    // analysis. Syntax analysis owns that error; flow retains the target.
    for id in ancestors.iter().rev().filter_map(|node| node.as_expr()) {
        match &body.exprs[id] {
            // JLS 14.15-16 and Kotlin local/anonymous functions form lexical
            // boundaries. A Kotlin lambda is a candidate for a non-local
            // jump until inference resolves the inline call.
            Expr::Lambda { .. } if !kotlin || is_function_expression(id) => return None,
            Expr::Loop { label: target, .. } if label.is_none() || label == *target => {
                return Some(id);
            }
            Expr::Block { label: target, .. }
                if !continues && label.is_some() && label == *target =>
            {
                return Some(id);
            }
            Expr::Match {
                is_expression: false,
                ..
            } if !continues && !kotlin && label.is_none() => return Some(id),
            _ => {}
        }
    }
    None
}

impl<'db> Body<'db> {
    /// Whether a switch or when pattern covers its selector without a type
    /// decision. A default merged into an `Or` of case labels is irrefutable.
    pub fn pattern_is_irrefutable(&self, pat: PatId<'db>) -> bool {
        let mut pending = vec![pat];
        while let Some(pat) = pending.pop() {
            match &self.pats[pat] {
                Pat::Wild | Pat::Bind { subpat: None, .. } | Pat::Path(_) => return true,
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
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FlowContext<'db> {
    routes: SmallVec<[(ExprId<'db>, usize); 2]>,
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
        build::build_skeleton(&Arc::new(plan::project(
            source,
            &FxHashMap::default(),
            &FxHashMap::default(),
            kotlin,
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
    pub fn successor_context(
        &self,
        from: FlowPoint<'db>,
        edge: FlowEdge<'db>,
        mut context: FlowContext<'db>,
    ) -> Option<FlowContext<'db>> {
        if let Some(abandoned) = self.abandoned.get(&(from, edge.target)) {
            context
                .routes
                .retain(|(clause, _)| !abandoned.contains(clause));
        }
        if edge.kind == FlowEdgeKind::Throw
            && let FlowPoint::Exit(HirNode::Expr(expr)) = from
            && edge.target == self.exception_exit(expr)
            && let Some(transfer) = self.exception_transfer(expr)
        {
            context
                .routes
                .retain(|(clause, _)| !transfer.abandoned.contains(clause));
        }
        match edge.target {
            FlowPoint::FinallyEnter { clause, route } => context.routes.push((clause, route)),
            FlowPoint::FinallyResume { clause, route } => {
                if let Some(&active) = context.routes.last() {
                    if active != (clause, route) {
                        return None;
                    }
                    context.routes.pop();
                }
                // A traversal beginning inside a finally (e.g. at a closure)
                // has no incoming route and considers all outgoing routes.
            }
            _ => {}
        }
        Some(context)
    }

    /// The points that a policy on edge kinds allows to follow `start`.
    pub fn reachable(
        &self,
        start: FlowPoint<'db>,
        follows: impl Fn(FlowEdgeKind) -> bool,
    ) -> FxHashSet<FlowPoint<'db>> {
        self.reachable_using(start, follows, |_| None)
    }

    /// Pre-resolution capture analysis also follows potential exceptional
    /// exits. A closure declared before an operation that can fail may run
    /// after a write in that operation's catch or finally continuation.
    pub fn reachable_with_potential_exceptions(
        &self,
        start: FlowPoint<'db>,
    ) -> FxHashSet<FlowPoint<'db>> {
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
    ) -> FxHashSet<FlowPoint<'db>> {
        let mut initial = FlowContext::default();
        if let FlowPoint::FinallyEnter { clause, route } = start {
            initial.routes.push((clause, route));
        }
        let mut pending = vec![(start, initial)];
        let mut seen = FxHashSet::default();
        let mut points = FxHashSet::default();
        while let Some((point, context)) = pending.pop() {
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
                            self.successor_context(point, edge, context.clone())
                                .map(|next| (edge.target, next))
                        }),
                );
            }
        }
        points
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
}
