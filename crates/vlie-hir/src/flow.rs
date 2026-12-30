// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Structural flow of Java and Kotlin bodies, before expression types exist.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use vlie_salsa::Db;

use crate::{BinaryOp, BodyWithSourceMap, Expr, ExprId, FunctionLoc, HirNode, InnerClass, Pat, WalkStep, each_child, each_pat_expr};

/// The entry or exit of a HIR expression, statement, or class declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FlowPoint<'db> {
    /// Before evaluating a node.
    Enter(HirNode<'db>),
    /// After evaluating a node.
    Exit(HirNode<'db>),
    /// A declaration of a class in the body.
    Class(InnerClass),
    /// A return or uncaught throw leaves the body here.
    AbruptExit,
}

/// What causes a structural edge. Type-dependent decisions can restrict these
/// edges when inference knows the values and the calls on their endpoints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowEdgeKind {
    /// Ordinary evaluation order.
    Normal,
    /// One possible branch.
    Branch,
    /// The next iteration of a loop.
    Back,
    /// An abrupt transfer of control.
    Jump,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
                    && let Some(owner) = structural_jump_owner(body, &ancestors, expr, kotlin)
                {
                    targets.owners.insert(expr, owner);
                }
                ancestors.push(node);
            }
            WalkStep::Exit(_) => { ancestors.pop(); }
        });
        targets
    }

    /// The loop, labeled block, or switch the jump leaves or continues.
    pub fn owner(&self, jump: ExprId<'db>) -> Option<ExprId<'db>> {
        self.owners.get(&jump).copied()
    }
}

fn structural_jump_owner<'db>(body: &crate::Body<'db>, ancestors: &[HirNode<'db>], jump: ExprId<'db>, kotlin: bool) -> Option<ExprId<'db>> {
    let (label, continues) = match body.exprs[jump] {
        Expr::Break { label, .. } => (label, false),
        Expr::Continue { label } => (label, true),
        _ => return None,
    };
    ancestors.iter().rev().filter_map(|node| node.as_expr()).find(|&ancestor| match &body.exprs[ancestor] {
        Expr::Loop { label: target, .. } => label.is_none() || label == *target,
        Expr::Block { label: target, .. } => !continues && label.is_some() && label == *target,
        Expr::Match { is_expression: false, .. } => !continues && !kotlin && label.is_none(),
        _ => false,
    })
}

/// How far the branches of a Kotlin `when` with a subject and no `else`
/// cover the values the subject can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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


/// The untyped structural edges of a HIR body. The graph uses HIR identities
/// only; its nodes carry no syntax handles or inferred types.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlowSkeleton<'db> {
    successors: FxHashMap<FlowPoint<'db>, SmallVec<[FlowEdge<'db>; 2]>>,
    jump_targets: JumpTargets<'db>,
}

impl<'db> FlowSkeleton<'db> {
    /// Build the same structural graph for an owned synthetic body, whose
    /// arena does not correspond to a cached function-body query.
    pub fn of_body(source: &BodyWithSourceMap<'db>, kotlin: bool) -> Self {
        build_skeleton(&project(source, &FxHashMap::default(), &FxHashMap::default(), kotlin))
    }

    /// The shared structural jump relation.
    pub fn jump_targets(&self) -> &JumpTargets<'db> {
        &self.jump_targets
    }

    /// The edges leaving `point`.
    pub fn successors(&self, point: FlowPoint<'db>) -> &[FlowEdge<'db>] {
        self.successors.get(&point).map_or(&[], SmallVec::as_slice)
    }

    /// All structural edges. Consumers that display them should sort by
    /// their HIR point identity for deterministic output.
    pub fn edges(&self) -> impl Iterator<Item = (FlowPoint<'db>, FlowEdge<'db>)> + '_ {
        self.successors.iter().flat_map(|(&point, edges)| edges.iter().map(move |&edge| (point, edge)))
    }

    /// The points that a policy on edge kinds allows to follow `start`.
    pub fn reachable(&self, start: FlowPoint<'db>, follows: impl Fn(FlowEdgeKind) -> bool) -> FxHashSet<FlowPoint<'db>> {
        let mut pending = vec![start];
        let mut seen = FxHashSet::default();
        while let Some(point) = pending.pop() {
            if seen.insert(point) {
                pending.extend(self.successors(point).iter().filter(|edge| follows(edge.kind)).map(|edge| edge.target));
            }
        }
        seen
    }

    fn edge(&mut self, from: FlowPoint<'db>, to: FlowPoint<'db>, kind: FlowEdgeKind) {
        let edges = self.successors.entry(from).or_default();
        let edge = FlowEdge { target: to, kind };
        if !edges.contains(&edge) {
            edges.push(edge);
        }
    }

    fn sequence(&mut self, entry: FlowPoint<'db>, nodes: impl IntoIterator<Item = HirNode<'db>>, exit: FlowPoint<'db>) {
        let mut previous = entry;
        for node in nodes {
            self.edge(previous, FlowPoint::Enter(node), FlowEdgeKind::Normal);
            previous = FlowPoint::Exit(node);
        }
        self.edge(previous, exit, FlowEdgeKind::Normal);
    }
}

fn enter<'db>(expr: ExprId<'db>) -> FlowPoint<'db> { FlowPoint::Enter(HirNode::Expr(expr)) }
fn exit<'db>(expr: ExprId<'db>) -> FlowPoint<'db> { FlowPoint::Exit(HirNode::Expr(expr)) }

/// The graph's input contains only the structural instructions of a body.
/// Changing a type annotation changes HIR but does not invalidate this
/// projection unless its topology changes too.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct FlowPlan<'db> {
    nodes: Vec<(HirNode<'db>, Control<'db>)>,
    jump_targets: JumpTargets<'db>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Control<'db> {
    Sequence(Vec<(FlowPoint<'db>, FlowPoint<'db>)>),
    If { condition: ExprId<'db>, then_branch: ExprId<'db>, else_branch: Option<ExprId<'db>> },
    Loop { body: ExprId<'db>, step: Option<ExprId<'db>> },
    Jump { value: Option<ExprId<'db>>, target: FlowPoint<'db> },
    Lambda(ExprId<'db>),
    Conditional { first: ExprId<'db>, second: ExprId<'db> },
    Match { scrutinee: ExprId<'db>, arms: Vec<Arm<'db>>, default: bool },
    Try { body: ExprId<'db>, catches: Vec<ExprId<'db>>, finally: Option<ExprId<'db>> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Arm<'db> {
    tests: Vec<HirNode<'db>>,
    body: ExprId<'db>,
    falls_through: bool,
}

fn span<'db>(node: HirNode<'db>) -> (FlowPoint<'db>, FlowPoint<'db>) {
    (FlowPoint::Enter(node), FlowPoint::Exit(node))
}

// SAFETY: all the foreign HIR arena indices are integer keys with phantom
// markers. The projection owns its vectors and contains no borrowed syntax
// nodes or bodies.
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
fn flow_plan<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<FlowPlan<'db>> {
    let source = crate::function_body(db, func);
    let mut classes = FxHashMap::default();
    if !source.body.local_classes.is_empty() {
        let sites = crate::body_sites(db, func);
        for (index, _) in source.body.local_classes.iter().enumerate() {
            if let Some(site) = sites.local_class_scope_in_body(index) {
                classes.entry(site.block).or_insert_with(Vec::new).push((site.declared.start(), InnerClass::Local(index as u32)));
            }
        }
    }
    for declarations in classes.values_mut() {
        declarations.sort_by_key(|(start, _)| *start);
    }
    let anonymous = (0..source.body.anonymous_classes.len()).map(|index| (crate::anonymous_class_type_id(db, func, index as u32), InnerClass::Anonymous(index as u32))).collect();
    let kotlin = db.lookup_file(func.file(db)).is_some_and(|file| file.language(db).is_kotlin());
    Arc::new(project(&source, &classes, &anonymous, kotlin))
}

/// The untyped graph, cached independently of the types in a lowered body.
// SAFETY: the foreign HIR arena indices are integer keys with phantom
// markers. The graph owns all its maps and edges and contains no borrowed
// syntax nodes or bodies.
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn flow_skeleton<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<FlowSkeleton<'db>> {
    #[cfg(test)]
    BUILDS.with(|count| count.set(count.get() + 1));
    Arc::new(build_skeleton(&flow_plan(db, func)))
}

pub(crate) fn set_memo_capacity(db: &mut dyn Db, capacity: usize) {
    flow_plan::set_lru_capacity(db, capacity);
    flow_skeleton::set_lru_capacity(db, capacity);
}

type ClassesByBlock = FxHashMap<rowan::TextRange, Vec<(rowan::TextSize, InnerClass)>>;

fn project<'db>(source: &BodyWithSourceMap<'db>, classes: &ClassesByBlock, anonymous: &FxHashMap<vlie_salsa::TypeId<'db>, InnerClass>, kotlin: bool) -> FlowPlan<'db> {
    let body = &source.body;
    let call_labels: FxHashMap<_, _> = body.call_argument_labels().collect();
    let mut plan = FlowPlan::default();
    let mut ancestors = Vec::new();
    let mut seen = FxHashSet::default();
    crate::walk_body(body, |step| {
        let node = match step {
            WalkStep::Exit(_) => {
                ancestors.pop();
                return;
            }
            WalkStep::Enter(node) => node,
        };
        if seen.insert(node) {
            let children = || {
                let mut children = Vec::new();
                each_child(body, node, |child| children.push(span(child)));
                children
            };
            let instruction = match node {
                HirNode::Expr(id) => match &body.exprs[id] {
                    Expr::If { condition, then_branch, else_branch } => Control::If {
                        condition: *condition, then_branch: *then_branch, else_branch: *else_branch,
                    },
                    Expr::Loop { body, step, .. } => Control::Loop { body: *body, step: *step },
                    Expr::Break { value, .. } => {
                        let owner = if source.source_map.unresolved_jump_label(&id).is_some() { None } else { structural_jump_owner(body, &ancestors, id, kotlin) };
                        if let Some(owner) = owner {
                            plan.jump_targets.owners.insert(id, owner);
                        }
                        Control::Jump { value: *value, target: owner.map_or(FlowPoint::AbruptExit, exit) }
                    }
                    Expr::Return { value, .. } => {
                        let literals: Vec<_> = ancestors.iter().filter_map(|node| node.as_expr()).filter(|&expr| matches!(body.exprs[expr], Expr::Lambda { .. })).collect();
                        let scopes: Vec<_> = literals.iter().map(|&literal| {
                            if kotlin { source.kotlin_return_scope(literal, call_labels.get(&literal).copied()) }
                            else { crate::ReturnScope::JavaLambda }
                        }).collect();
                        let target = source.returned_scope(id, scopes.iter()).and_then(|index| literals.get(index)).and_then(|&literal| {
                            match body.exprs[literal] { Expr::Lambda { body, .. } => Some(exit(body)), _ => None }
                        }).unwrap_or(FlowPoint::AbruptExit);
                        Control::Jump { value: *value, target }
                    }
                    Expr::Continue { .. } => {
                        let owner = if source.source_map.unresolved_jump_label(&id).is_some() { None } else { structural_jump_owner(body, &ancestors, id, kotlin) };
                        if let Some(owner) = owner {
                            plan.jump_targets.owners.insert(id, owner);
                        }
                        let target = owner.and_then(|owner| match &body.exprs[owner] {
                            Expr::Loop { body, step, .. } => Some(enter(step.unwrap_or(*body))),
                            _ => None,
                        }).unwrap_or(FlowPoint::AbruptExit);
                        Control::Jump { value: None, target }
                    }
                    Expr::Throw(value) | Expr::Yield { value } => {
                        let target = if matches!(body.exprs[id], Expr::Yield { .. }) {
                            ancestors.iter().rev().filter_map(|node| node.as_expr()).find(|&id| matches!(body.exprs[id], Expr::Match { is_expression: true, .. })).map_or(FlowPoint::AbruptExit, exit)
                        } else { FlowPoint::AbruptExit };
                        Control::Jump { value: Some(*value), target }
                    }
                    Expr::Lambda { body, .. } => Control::Lambda(*body),
                    Expr::SafeCall { receiver: lhs, call: rhs }
                    | Expr::Elvis { expr: lhs, fallback: rhs }
                    | Expr::BinaryOp { lhs, rhs, op: BinaryOp::And | BinaryOp::Or } => Control::Conditional { first: *lhs, second: *rhs },
                    Expr::Match { scrutinee, arms, .. } => {
                        let default = arms.iter().any(|arm| arm.guard.is_none() && matches!(body.pats[arm.pat], Pat::Wild));
                        let arms = arms.iter().map(|arm| {
                            let mut tests = Vec::new();
                            each_pat_expr(body, arm.pat, |test| tests.push(HirNode::Expr(test)));
                            tests.extend(arm.guard.map(HirNode::Expr));
                            Arm { tests, body: arm.body, falls_through: arm.falls_through }
                        }).collect();
                        Control::Match { scrutinee: *scrutinee, arms, default }
                    }
                    Expr::Try { body, catches, finally, .. } => Control::Try { body: *body, catches: catches.iter().map(|catch| catch.body).collect(), finally: *finally },
                    Expr::NewAnonymous { anonymous_type_id, .. } if anonymous.contains_key(anonymous_type_id) => {
                        let point = FlowPoint::Class(anonymous[anonymous_type_id]);
                        let mut children = children();
                        children.push((point, point));
                        Control::Sequence(children)
                    }
                    Expr::Block { stmts, tail, .. } => {
                        let declarations = classes.get(&source.source_map.expr_range(id)).map_or(&[][..], Vec::as_slice);
                        let mut declarations = declarations.iter().peekable();
                        let mut children = Vec::new();
                        for &stmt in stmts.iter() {
                            let position = source.source_map.stmt_source(stmt).and_then(Option::as_ref).map(|ptr| ptr.range.start());
                            while declarations.peek().is_some_and(|(at, _)| position.is_some_and(|pos| *at <= pos)) {
                                if let Some(&(_, class)) = declarations.next() {
                                    let point = FlowPoint::Class(class);
                                    children.push((point, point));
                                }
                            }
                            children.push(span(HirNode::Stmt(stmt)));
                        }
                        for &(_, class) in declarations {
                            let point = FlowPoint::Class(class);
                            children.push((point, point));
                        }
                        children.extend(tail.map(|expr| span(HirNode::Expr(expr))));
                        Control::Sequence(children)
                    }
                    _ => Control::Sequence(children()),
                },
                HirNode::Stmt(_) => Control::Sequence(children()),
            };
            plan.nodes.push((node, instruction));
        }
        ancestors.push(node);
    });
    plan
}

fn build_skeleton<'db>(plan: &FlowPlan<'db>) -> FlowSkeleton<'db> {
    use FlowEdgeKind as Edge;
    let mut graph = FlowSkeleton { jump_targets: plan.jump_targets.clone(), ..FlowSkeleton::default() };
    for (node, instruction) in &plan.nodes {
        let start = FlowPoint::Enter(*node);
        let end = FlowPoint::Exit(*node);
        match instruction {
            Control::Sequence(children) => {
                let mut previous = start;
                for &(entry, exit) in children {
                    graph.edge(previous, entry, Edge::Normal);
                    previous = exit;
                }
                graph.edge(previous, end, Edge::Normal);
            }
            Control::If { condition, then_branch, else_branch } => {
                graph.edge(start, enter(*condition), Edge::Normal);
                graph.edge(exit(*condition), enter(*then_branch), Edge::Branch);
                graph.edge(exit(*then_branch), end, Edge::Normal);
                graph.edge(exit(*condition), else_branch.map_or(end, enter), Edge::Branch);
                if let Some(other) = else_branch { graph.edge(exit(*other), end, Edge::Normal); }
            }
            Control::Loop { body, step } => {
                graph.edge(start, enter(*body), Edge::Normal);
                graph.edge(exit(*body), step.map_or(enter(*body), enter), Edge::Back);
                if let Some(step) = step { graph.edge(exit(*step), enter(*body), Edge::Back); }
                graph.edge(start, end, Edge::Dead);
            }
            Control::Jump { value, target } => {
                let jump = if let Some(value) = value {
                    graph.edge(start, enter(*value), Edge::Normal);
                    exit(*value)
                } else { start };
                graph.edge(jump, *target, Edge::Jump);
                graph.edge(jump, end, Edge::Dead);
            }
            Control::Lambda(body) => {
                graph.edge(start, end, Edge::Normal);
                graph.edge(start, enter(*body), Edge::LambdaEntry);
                graph.edge(exit(*body), end, Edge::LambdaExit);
            }
            Control::Conditional { first, second } => {
                graph.edge(start, enter(*first), Edge::Normal);
                graph.edge(exit(*first), enter(*second), Edge::Branch);
                graph.edge(exit(*first), end, Edge::Branch);
                graph.edge(exit(*second), end, Edge::Normal);
            }
            Control::Match { scrutinee, arms, default } => {
                graph.edge(start, enter(*scrutinee), Edge::Normal);
                let dispatch = exit(*scrutinee);
                for (index, arm) in arms.iter().enumerate() {
                    let first = arm.tests.first().copied().map_or(enter(arm.body), FlowPoint::Enter);
                    graph.edge(dispatch, first, Edge::Branch);
                    if let Some(&first) = arm.tests.first() {
                        graph.sequence(FlowPoint::Exit(first), arm.tests.iter().copied().skip(1), enter(arm.body));
                    }
                    let next = arms.get(index + 1).filter(|_| arm.falls_through).map_or(end, |next| enter(next.body));
                    graph.edge(exit(arm.body), next, Edge::Normal);
                }
                if !default { graph.edge(dispatch, end, Edge::Branch); }
            }
            Control::Try { body, catches, finally } => {
                graph.edge(start, enter(*body), Edge::Normal);
                let join = finally.map_or(end, enter);
                graph.edge(exit(*body), join, Edge::Normal);
                for &catch in catches {
                    graph.edge(exit(*body), enter(catch), Edge::Catch);
                    graph.edge(exit(catch), join, Edge::Normal);
                }
                if let Some(finally) = finally { graph.edge(exit(*finally), end, Edge::Finally); }
            }
        }
    }
    graph
}

#[cfg(test)]
thread_local! {
    static BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_only_edit_reuses_the_flow_skeleton() {
        let (mut fixture, file) = vlie_salsa::TestDb::single_kotlin(
            "fun f(p: String): Int { val x: String = p; return 0 }",
        );
        fixture.seal_workspace();
        BUILDS.with(|count| count.set(0));
        {
            let db = fixture.db();
            let func = crate::file_functions(db, file)[0];
            assert!(flow_skeleton(db, func).edges().count() > 0);
        }
        assert_eq!(BUILDS.with(std::cell::Cell::get), 1);
        fixture.set_file_text(file, "fun f(p: Any): Int { val x: Any = p; return 0 }");
        {
            let db = fixture.db();
            let func = crate::file_functions(db, file)[0];
            assert!(flow_skeleton(db, func).edges().count() > 0);
        }
        assert_eq!(BUILDS.with(std::cell::Cell::get), 1);
    }
}
