// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JLS 14.22 reachability on the structural flow graph.
//!
//! The graph supplies statement order, control regions and jump ownership.
//! This reader specializes those regions with Java's completion judgments:
//! ordinary `if` tests do not fold, loop tests consult constants on demand,
//! every switch group and catch starts reachable, and javac resumes analysis
//! past an unreachable statement. A shared `finally` region gates the
//! continuations of its protected regions.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use vlie_common::SyntaxKind;
use vlie_hir::flow::{FlowArm, FlowControl, FlowJumpKind, FlowSkeleton, flow_skeleton};
use vlie_hir::{BodyWithSourceMap, Expr, ExprId, FunctionLoc, HirNode, Pat, PatId, Stmt, StmtId};
use vlie_salsa::Db;
use vlie_types::constant::Constant;

use crate::constant::OnDemandConstants;
use crate::import_map::FileImportMap;

/// The three states of javac's `Flow.Liveness`. The strict JLS 14.22
/// judgment uses `Alive` and `Dead` alone.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Liveness {
    Alive,
    Dead,
    /// A reported unreachable statement began this path. javac resumes
    /// analysis without another report merely for reaching the next statement.
    Recovery,
}

impl Liveness {
    fn from(reached: bool) -> Self {
        if reached { Self::Alive } else { Self::Dead }
    }

    fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::Alive, _) | (_, Self::Alive) => Self::Alive,
            (Self::Recovery, _) | (_, Self::Recovery) => Self::Recovery,
            (Self::Dead, Self::Dead) => Self::Dead,
        }
    }

    pub(super) fn is_dead(self) -> bool {
        self == Self::Dead
    }
}

/// Reachable abrupt transfers, independently of the normal completion of a
/// region. A cleanup that cannot complete discards its protected transfers.
#[derive(Default)]
struct Jumps<'db> {
    broken: FxHashSet<ExprId<'db>>,
    continued: FxHashSet<ExprId<'db>>,
    yielded: bool,
}

impl<'db> Jumps<'db> {
    fn extend(&mut self, other: Self) {
        self.broken.extend(other.broken);
        self.continued.extend(other.continued);
        self.yielded |= other.yielded;
    }
}

/// Findings for the active read of one region. Embedded switch arms and
/// unreachable statements are evaluated with their own findings, on the
/// same worklist, so they cannot accidentally revive the enclosing region.
#[derive(Default)]
pub(super) struct RegionState<'db> {
    targets: Vec<ExprId<'db>>,
    jumps: Jumps<'db>,
    /// The unreachable statements this judgment reports.
    pub(super) unreachable: Vec<StmtId<'db>>,
    /// Statement entries reached in this region.
    pub(super) reachable: Vec<StmtId<'db>>,
    /// Nonempty colon-form groups reached from the preceding group.
    pub(super) fall_throughs: Vec<ExprId<'db>>,
    /// Groups whose normal completion reaches a subsequent group.
    pub(super) completing_groups: Vec<ExprId<'db>>,
    /// Finally clauses that cannot complete normally.
    pub(super) abrupt_finallies: Vec<ExprId<'db>>,
    /// Read dead regions for cleanup and switch-group judgments.
    pub(super) walk_dead_code: bool,
    /// Resume javac's liveness after an unreachable statement is reported.
    pub(super) revive_dead_code: bool,
}

struct TryProgress<'g, 'db> {
    catches: &'g [ExprId<'db>],
    finally: Option<ExprId<'db>>,
    after: Liveness,
    outer: Jumps<'db>,
}

struct SwitchProgress<'g, 'db> {
    switch: ExprId<'db>,
    arms: &'g [FlowArm<'db>],
    after: Liveness,
    has_default: bool,
    enhanced: bool,
}

struct OperandRegions<'db> {
    region: Option<ExprId<'db>>,
    entered: Liveness,
    remaining: Vec<ExprId<'db>>,
    given: bool,
}

/// The reader's pending operations are graph regions and their joins. A
/// single heap worklist handles nested statements, finally clauses, and
/// operand switch arms without recursive traversal of HIR.
enum Read<'g, 'db> {
    Expr(ExprId<'db>, Liveness),
    Stmt(StmtId<'db>, Liveness),
    OperandRegions(OperandRegions<'db>),
    AfterOperandArm {
        progress: OperandRegions<'db>,
        arm: ExprId<'db>,
        outer: Box<RegionState<'db>>,
    },
    Sequence(&'g [StmtId<'db>], Liveness),
    AfterStatement(&'g [StmtId<'db>], Liveness),
    AfterDeadRegion(Box<RegionState<'db>>),
    AfterLabel(ExprId<'db>),
    AfterThen {
        else_branch: Option<ExprId<'db>>,
        entered: Liveness,
    },
    AfterElse(Liveness),
    AfterLoop {
        loop_expr: ExprId<'db>,
        test: bool,
        constant: Option<bool>,
        do_loop: bool,
    },
    AfterTryPart(TryProgress<'g, 'db>),
    AfterFinally {
        clause: ExprId<'db>,
        after: Liveness,
        guarded: Jumps<'db>,
    },
    AfterSwitchArm(SwitchProgress<'g, 'db>),
}

type Reads<'g, 'db> = Vec<Read<'g, 'db>>;

/// Reads Java statement completion on the shared structural graph.
pub(super) struct CompletionReader<'a, 'db> {
    db: &'db dyn Db,
    fim: &'a FileImportMap<'db>,
    func: FunctionLoc<'db>,
    bwsm: &'a BodyWithSourceMap<'db>,
    constants: Option<OnDemandConstants<'a, 'db>>,
    skeleton: Arc<FlowSkeleton<'db>>,
    has_switch_exprs: bool,
    pub(super) state: RegionState<'db>,
    /// Consulted on demand for switches with no default, enhanced written
    /// label, completing arm, or reachable break (JLS 14.11.2).
    pub(super) is_enhanced: &'a dyn Fn(ExprId<'db>) -> bool,
}

/// Use the memo for the original function body and the same projection for
/// an owned synthetic body, such as a Java initialization sequence.
pub(super) fn graph_for_body<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
) -> Arc<FlowSkeleton<'db>> {
    if std::ptr::eq(bwsm, vlie_hir::function_body(db, func).as_ref()) {
        flow_skeleton(db, func)
    } else {
        Arc::new(FlowSkeleton::of_body(bwsm, false))
    }
}

impl<'a, 'db> CompletionReader<'a, 'db> {
    /// Read a body using its cached or synthetic structural graph.
    pub(super) fn new(
        db: &'db dyn Db,
        fim: &'a FileImportMap<'db>,
        func: FunctionLoc<'db>,
        bwsm: &'a BodyWithSourceMap<'db>,
    ) -> Self {
        Self::with_graph(db, fim, func, bwsm, graph_for_body(db, func, bwsm))
    }

    /// Reuse the same graph for a region of the attributed body.
    pub(super) fn with_graph(
        db: &'db dyn Db,
        fim: &'a FileImportMap<'db>,
        func: FunctionLoc<'db>,
        bwsm: &'a BodyWithSourceMap<'db>,
        skeleton: Arc<FlowSkeleton<'db>>,
    ) -> Self {
        let has_switch_exprs = skeleton.controls().any(|(_, control)| {
            matches!(
                control,
                FlowControl::Match {
                    is_expression: true,
                    ..
                }
            )
        });
        Self {
            db,
            fim,
            func,
            bwsm,
            constants: None,
            skeleton,
            has_switch_exprs,
            state: RegionState::default(),
            is_enhanced: &|_| false,
        }
    }

    /// Whether a reachable break has this structural target.
    pub(super) fn breaks_to(&self, expr: ExprId<'db>) -> bool {
        self.state.jumps.broken.contains(&expr)
    }

    fn constant(&mut self, expr: ExprId<'db>) -> Option<Constant> {
        let (db, func, bwsm, fim, is_enhanced) =
            (self.db, self.func, self.bwsm, self.fim, self.is_enhanced);
        self.constants
            .get_or_insert_with(|| {
                OnDemandConstants::with_switches(db, func, bwsm, fim, is_enhanced)
            })
            .eval(expr)
    }

    /// The liveness at a graph region's exit, reached by its Java statement
    /// policy. Pending work references the shared graph's control
    /// instructions and carries intermediate liveness at their joins.
    pub(super) fn expr(&mut self, expr: ExprId<'db>, entered: Liveness) -> Liveness {
        let graph = Arc::clone(&self.skeleton);
        let mut pending = vec![Read::Expr(expr, entered)];
        let mut result = entered;
        while let Some(read) = pending.pop() {
            self.read(read, &graph, &mut pending, &mut result);
        }
        result
    }

    fn read<'g>(
        &mut self,
        read: Read<'g, 'db>,
        graph: &'g FlowSkeleton<'db>,
        pending: &mut Reads<'g, 'db>,
        result: &mut Liveness,
    ) {
        match read {
            Read::Expr(expr, entered) => {
                if !self.has_switch_exprs {
                    self.enter_region(graph, expr, entered, pending, result);
                    return;
                }
                let roots = self.region_operands(graph, expr);
                let mut arms = Self::operand_arms(graph, roots);
                if arms.is_empty() {
                    self.enter_region(graph, expr, entered, pending, result);
                    return;
                }
                arms.reverse();
                self.read_operand_arm(
                    graph,
                    OperandRegions {
                        region: Some(expr),
                        entered,
                        remaining: arms,
                        given: false,
                    },
                    pending,
                    result,
                );
            }
            Read::Stmt(stmt, entered) => {
                #[cfg(test)]
                tests::STATEMENTS_READ.set(tests::STATEMENTS_READ.get() + 1);
                self.state.reachable.push(stmt);
                if matches!(self.bwsm.body.stmts[stmt], Stmt::Let { .. }) {
                    if !self.has_switch_exprs {
                        *result = entered;
                    } else {
                        let mut arms =
                            Self::operand_arms(graph, graph.children(HirNode::Stmt(stmt)).to_vec());
                        if arms.is_empty() {
                            *result = entered;
                        } else {
                            arms.reverse();
                            pending.push(Read::OperandRegions(OperandRegions {
                                region: None,
                                entered,
                                remaining: arms,
                                given: false,
                            }));
                        }
                    }
                } else if let Some(expr) = Self::statement_expression(graph, stmt) {
                    pending.push(Read::Expr(expr, entered));
                } else {
                    *result = entered;
                }
            }
            Read::OperandRegions(progress) => {
                self.read_operand_arm(graph, progress, pending, result);
            }
            Read::AfterOperandArm {
                mut progress,
                arm,
                outer,
            } => {
                let branch = std::mem::replace(&mut self.state, *outer);
                // A rule expression is a value; a block needs `yield`.
                progress.given |= branch.jumps.yielded
                    || !result.is_dead()
                        && !matches!(
                            graph.control(HirNode::Expr(arm)),
                            Some(FlowControl::Block { .. })
                        );
                // Error recovery can let an illegal abrupt exit from a
                // switch expression reach a label in the enclosing statement.
                let enclosing = &self.state.targets;
                self.state.jumps.broken.extend(
                    branch
                        .jumps
                        .broken
                        .into_iter()
                        .filter(|target| enclosing.contains(target)),
                );
                self.state.jumps.continued.extend(
                    branch
                        .jumps
                        .continued
                        .into_iter()
                        .filter(|target| enclosing.contains(target)),
                );
                pending.push(Read::OperandRegions(progress));
            }
            Read::Sequence(stmts, entered) => self.enter_sequence(stmts, entered, pending, result),
            Read::AfterStatement(rest, entered) => {
                if self.state.revive_dead_code {
                    pending.push(Read::Sequence(rest, *result));
                } else if result.is_dead() {
                    self.state.unreachable.extend(rest.first().copied());
                    self.read_dead_regions(rest, pending);
                } else {
                    pending.push(Read::Sequence(rest, entered));
                }
            }
            Read::AfterDeadRegion(outer) => {
                let dead = std::mem::replace(&mut self.state, *outer);
                self.state.fall_throughs.extend(dead.fall_throughs);
                self.state.completing_groups.extend(dead.completing_groups);
                self.state.abrupt_finallies.extend(dead.abrupt_finallies);
                *result = Liveness::Dead;
            }
            Read::AfterLabel(expr) => {
                self.state.targets.pop();
                *result = result.or(Liveness::from(self.breaks_to(expr)));
            }
            Read::AfterThen {
                else_branch: Some(other),
                entered,
            } => {
                pending.push(Read::AfterElse(*result));
                pending.push(Read::Expr(other, entered));
            }
            Read::AfterThen {
                else_branch: None,
                entered,
            } => *result = result.or(entered),
            Read::AfterElse(then) => *result = result.or(then),
            Read::AfterLoop {
                loop_expr,
                test,
                constant,
                do_loop,
            } => {
                self.state.targets.pop();
                let at_test = if do_loop {
                    result.or(Liveness::from(
                        self.state.jumps.continued.contains(&loop_expr),
                    ))
                } else {
                    Liveness::Alive
                };
                let by_condition = if test && constant != Some(true) {
                    at_test
                } else {
                    Liveness::Dead
                };
                *result = by_condition.or(Liveness::from(self.breaks_to(loop_expr)));
            }
            Read::AfterTryPart(progress) => self.after_try_part(progress, pending, result),
            Read::AfterFinally {
                clause,
                after,
                guarded,
            } => {
                if result.is_dead() {
                    self.state.abrupt_finallies.push(clause);
                } else {
                    self.state.jumps.extend(guarded);
                    *result = after;
                }
            }
            Read::AfterSwitchArm(progress) => {
                self.after_switch_arm(graph, progress, pending, result);
            }
        }
    }

    fn enter_region<'g>(
        &mut self,
        graph: &'g FlowSkeleton<'db>,
        expr: ExprId<'db>,
        entered: Liveness,
        pending: &mut Reads<'g, 'db>,
        result: &mut Liveness,
    ) {
        match graph.control(HirNode::Expr(expr)) {
            Some(FlowControl::Block { stmts, label, .. }) => {
                if label.is_some() {
                    self.state.targets.push(expr);
                    pending.push(Read::AfterLabel(expr));
                }
                pending.push(Read::Sequence(stmts, entered));
            }
            // JLS 14.22 admits both ordinary `if` branches even when the
            // test is a constant.
            Some(FlowControl::If {
                then_branch,
                else_branch,
                ..
            }) => {
                pending.push(Read::AfterThen {
                    else_branch: *else_branch,
                    entered,
                });
                pending.push(Read::Expr(*then_branch, entered));
            }
            Some(FlowControl::Loop { body, step, .. }) => {
                self.state.targets.push(expr);
                self.enter_loop(graph, expr, *body, *step, entered, pending);
            }
            Some(FlowControl::Jump { kind, .. }) => {
                self.record_jump(graph, expr, *kind);
                *result = Liveness::Dead;
            }
            Some(FlowControl::Synchronized { body, .. }) => {
                pending.push(Read::Expr(*body, entered));
            }
            Some(FlowControl::Try {
                body,
                catches,
                finally,
                ..
            }) => {
                pending.push(Read::AfterTryPart(TryProgress {
                    catches,
                    finally: *finally,
                    after: Liveness::Dead,
                    outer: std::mem::take(&mut self.state.jumps),
                }));
                pending.push(Read::Expr(*body, entered));
            }
            Some(FlowControl::Match {
                arms,
                default,
                is_expression: false,
                ..
            }) => {
                if let Some(first) = arms.first() {
                    self.state.targets.push(expr);
                    pending.push(Read::AfterSwitchArm(SwitchProgress {
                        switch: expr,
                        arms,
                        after: Liveness::Dead,
                        has_default: *default,
                        enhanced: false,
                    }));
                    pending.push(Read::Expr(first.body, Liveness::Alive));
                } else {
                    *result = Liveness::Alive;
                }
            }
            // Ordinary expression statements and expressions of local
            // initializers complete normally for JLS statement reachability.
            // Their operand switch expressions are judged separately.
            _ => *result = entered,
        }
    }

    fn record_jump(&mut self, graph: &FlowSkeleton<'db>, expr: ExprId<'db>, kind: FlowJumpKind) {
        let target = graph
            .jump_targets()
            .owner(expr)
            .filter(|target| self.state.targets.contains(target));
        match kind {
            FlowJumpKind::Break => self.state.jumps.broken.extend(target),
            FlowJumpKind::Continue => self.state.jumps.continued.extend(target),
            // A malformed `yield` with no switch still ends its path.
            FlowJumpKind::Yield => self.state.jumps.yielded = true,
            FlowJumpKind::Return | FlowJumpKind::Throw => {}
        }
    }

    fn enter_sequence<'g>(
        &mut self,
        stmts: &'g [StmtId<'db>],
        entered: Liveness,
        pending: &mut Reads<'g, 'db>,
        result: &mut Liveness,
    ) {
        let Some((&stmt, rest)) = stmts.split_first() else {
            *result = entered;
            return;
        };
        let entered = if entered.is_dead() && self.state.revive_dead_code {
            self.state.unreachable.push(stmt);
            if self.is_empty_statement(stmt) {
                pending.push(Read::Sequence(rest, Liveness::Dead));
                return;
            }
            Liveness::Recovery
        } else {
            entered
        };
        pending.push(Read::AfterStatement(rest, entered));
        pending.push(Read::Stmt(stmt, entered));
    }

    fn is_empty_statement(&self, stmt: StmtId<'db>) -> bool {
        self.bwsm
            .source_map
            .stmt_source(stmt)
            .and_then(Option::as_ref)
            .is_some_and(|ptr| ptr.kind() == SyntaxKind::EMPTY_STMT)
    }

    fn begin_subregion(
        &mut self,
        walk_dead_code: bool,
        revive_dead_code: bool,
    ) -> Box<RegionState<'db>> {
        let nested = RegionState {
            targets: self.state.targets.clone(),
            walk_dead_code,
            revive_dead_code,
            ..RegionState::default()
        };
        Box::new(std::mem::replace(&mut self.state, nested))
    }

    /// javac scans unreachable code for switch-group and cleanup judgments
    /// only. Its jumps and unreachable diagnoses do not reach this region.
    fn read_dead_regions<'g>(&mut self, stmts: &'g [StmtId<'db>], pending: &mut Reads<'g, 'db>) {
        if !self.state.walk_dead_code || stmts.is_empty() {
            return;
        }
        let outer = self.begin_subregion(true, false);
        pending.push(Read::AfterDeadRegion(outer));
        pending.extend(
            stmts
                .iter()
                .rev()
                .map(|&stmt| Read::Stmt(stmt, Liveness::Alive)),
        );
    }

    /// Value operands of a region, excluding independently evaluated
    /// statements. Conditions, loop tests, `try` header operands, and monitor
    /// locks are evaluated outside the contained statements, so switch
    /// expression jumps in those operands reach the enclosing region just as
    /// jumps in local initializers do.
    fn region_operands(&self, graph: &FlowSkeleton<'db>, expr: ExprId<'db>) -> Vec<HirNode<'db>> {
        let node = HirNode::Expr(expr);
        match graph.control(node) {
            Some(FlowControl::If { condition, .. }) => vec![HirNode::Expr(*condition)],
            Some(FlowControl::Synchronized { lock, .. }) => vec![HirNode::Expr(*lock)],
            Some(FlowControl::Match {
                arms,
                is_expression: false,
                ..
            }) => Self::match_operands(graph, node, arms).collect(),
            Some(FlowControl::Loop { body, step, .. }) => {
                let mut operands = Vec::new();
                if let Some((test, _)) = self.loop_test(graph, *body, *step)
                    && let Some(cond) = Self::loop_condition_expr(graph, test)
                {
                    operands.push(HirNode::Expr(cond));
                }
                if let Some(step) = *step
                    && !self.bwsm.body.loop_condition_tests.contains(&step)
                {
                    if let Some(FlowControl::Block { stmts, .. }) =
                        graph.control(HirNode::Expr(step))
                    {
                        operands.extend(
                            stmts
                                .iter()
                                .filter_map(|&s| Self::statement_expression(graph, s))
                                .map(HirNode::Expr),
                        );
                    } else {
                        operands.push(HirNode::Expr(step));
                    }
                }
                operands
            }
            Some(FlowControl::Try {
                body,
                catches,
                finally,
                ..
            }) => graph
                .children(node)
                .iter()
                .copied()
                .filter(|child| {
                    let child_expr = child.as_expr();
                    child_expr != Some(*body)
                        && child_expr != *finally
                        && !child_expr.is_some_and(|e| catches.contains(&e))
                })
                .collect(),
            Some(FlowControl::Block { .. } | FlowControl::Lambda { .. }) => Vec::new(),
            _ => vec![node],
        }
    }

    fn loop_test(
        &self,
        graph: &FlowSkeleton<'db>,
        body: ExprId<'db>,
        step: Option<ExprId<'db>>,
    ) -> Option<(ExprId<'db>, bool)> {
        let is_test = |expr: &ExprId<'db>| self.bwsm.body.loop_condition_tests.contains(expr);
        if let Some(do_test) = step.filter(is_test) {
            return Some((do_test, true));
        }
        let Some(FlowControl::Block { stmts, .. }) = graph.control(HirNode::Expr(body)) else {
            return None;
        };
        let test = Self::statement_expression(graph, *stmts.first()?).filter(is_test)?;
        Some((test, false))
    }

    fn loop_condition_expr(graph: &FlowSkeleton<'db>, test: ExprId<'db>) -> Option<ExprId<'db>> {
        let Some(FlowControl::If { condition, .. }) = graph.control(HirNode::Expr(test)) else {
            return None;
        };
        match graph.control(HirNode::Expr(*condition)) {
            Some(FlowControl::Not(value)) => Some(*value),
            _ => Some(*condition),
        }
    }

    fn match_operands<'g>(
        graph: &'g FlowSkeleton<'db>,
        node: HirNode<'db>,
        arms: &[FlowArm<'db>],
    ) -> impl Iterator<Item = HirNode<'db>> + 'g {
        let bodies: FxHashSet<_> = arms.iter().map(|arm| HirNode::Expr(arm.body)).collect();
        graph
            .children(node)
            .iter()
            .copied()
            .filter(move |child| !bodies.contains(child))
    }

    /// The arms of switch expressions evaluated by value operands. Each
    /// independently controlled arm owns its own statements, and shared
    /// synthetic expressions are read only once in the surrounding region.
    fn operand_arms(graph: &FlowSkeleton<'db>, mut work: Vec<HirNode<'db>>) -> Vec<ExprId<'db>> {
        if work.is_empty() {
            return Vec::new();
        }
        let mut arms = Vec::new();
        let mut visited = FxHashSet::default();
        while let Some(node) = work.pop() {
            if !visited.insert(node) || node.as_expr().is_none() {
                continue;
            }
            match graph.control(node) {
                Some(FlowControl::Match {
                    arms: found,
                    is_expression: true,
                    ..
                }) => {
                    arms.extend(found.iter().map(|arm| arm.body));
                    work.extend(Self::match_operands(graph, node, found));
                }
                Some(
                    FlowControl::Block { .. }
                    | FlowControl::Loop { .. }
                    | FlowControl::Try { .. }
                    | FlowControl::Match { .. }
                    | FlowControl::Synchronized { .. }
                    | FlowControl::Lambda { .. },
                ) => {}
                _ => work.extend_from_slice(graph.children(node)),
            }
        }
        arms
    }

    fn statement_expression(graph: &FlowSkeleton<'db>, stmt: StmtId<'db>) -> Option<ExprId<'db>> {
        graph
            .children(HirNode::Stmt(stmt))
            .first()
            .and_then(|node| node.as_expr())
    }

    fn read_operand_arm<'g>(
        &mut self,
        graph: &'g FlowSkeleton<'db>,
        mut progress: OperandRegions<'db>,
        pending: &mut Reads<'g, 'db>,
        result: &mut Liveness,
    ) {
        if let Some(arm) = progress.remaining.pop() {
            let outer = self.begin_subregion(false, self.state.revive_dead_code);
            pending.push(Read::AfterOperandArm {
                progress,
                arm,
                outer,
            });
            pending.push(Read::Expr(arm, Liveness::Alive));
            return;
        }
        // A switch yielding a value starts an alive path even after a
        // recovery-only statement, as javac's Flow.AliveAnalyzer does.
        let entered = progress.entered.or(Liveness::from(progress.given));
        if let Some(expr) = progress.region {
            self.enter_region(graph, expr, entered, pending, result);
        } else {
            *result = entered;
        }
    }

    /// Java loop regions contain a lowered test that breaks on !condition.
    /// Ordinary if branches remain reachable regardless of the constant.
    fn enter_loop<'g>(
        &mut self,
        graph: &'g FlowSkeleton<'db>,
        loop_expr: ExprId<'db>,
        body: ExprId<'db>,
        step: Option<ExprId<'db>>,
        entered: Liveness,
        pending: &mut Reads<'g, 'db>,
    ) {
        let is_test = |expr: &ExprId<'db>| self.bwsm.body.loop_condition_tests.contains(expr);
        let do_test = step.filter(is_test);
        let stmts = match graph.control(HirNode::Expr(body)) {
            Some(FlowControl::Block { stmts, .. }) if do_test.is_none() => Some(stmts.as_ref()),
            _ => None,
        };
        let test =
            do_test.or_else(|| Self::statement_expression(graph, *stmts?.first()?).filter(is_test));
        let condition = test.and_then(|test| match graph.control(HirNode::Expr(test)) {
            Some(FlowControl::If { condition, .. }) => {
                // Strip the synthetic negation to ask for the written test.
                match graph.control(HirNode::Expr(*condition)) {
                    Some(FlowControl::Not(value)) => Some(*value),
                    _ => None,
                }
            }
            _ => None,
        });
        let constant = condition.and_then(|condition| match self.constant(condition) {
            Some(Constant::Boolean(value)) => Some(value),
            _ => None,
        });
        pending.push(Read::AfterLoop {
            loop_expr,
            test: test.is_some(),
            constant,
            do_loop: do_test.is_some(),
        });
        if do_test.is_some() {
            pending.push(Read::Expr(body, entered));
        } else if let Some(stmts) = stmts {
            let contained = &stmts[usize::from(test.is_some())..];
            if constant == Some(false) {
                self.state.unreachable.extend(contained.first().copied());
                if self.state.revive_dead_code {
                    pending.push(Read::Sequence(contained, Liveness::Recovery));
                } else {
                    self.read_dead_regions(contained, pending);
                }
            } else {
                pending.push(Read::Sequence(contained, Liveness::Alive));
            }
        } else {
            // A recovered loop may contain a single expression rather than
            // a block; that region still owns any abrupt exits in its body.
            pending.push(Read::Expr(body, Liveness::Alive));
        }
    }

    fn after_try_part<'g>(
        &mut self,
        mut progress: TryProgress<'g, 'db>,
        pending: &mut Reads<'g, 'db>,
        result: &mut Liveness,
    ) {
        progress.after = progress.after.or(*result);
        if let Some((&catch, rest)) = progress.catches.split_first() {
            progress.catches = rest;
            pending.push(Read::AfterTryPart(progress));
            // JLS considers each catch reachable independently of which
            // exceptions the protected region actually throws.
            pending.push(Read::Expr(catch, Liveness::Alive));
            return;
        }
        let guarded = std::mem::replace(&mut self.state.jumps, progress.outer);
        if let Some(clause) = progress.finally {
            pending.push(Read::AfterFinally {
                clause,
                after: progress.after,
                guarded,
            });
            pending.push(Read::Expr(clause, Liveness::Alive));
        } else {
            self.state.jumps.extend(guarded);
            *result = progress.after;
        }
    }

    fn after_switch_arm<'g>(
        &mut self,
        graph: &'g FlowSkeleton<'db>,
        mut progress: SwitchProgress<'g, 'db>,
        pending: &mut Reads<'g, 'db>,
        result: &mut Liveness,
    ) {
        let Some((arm, rest)) = progress.arms.split_first() else {
            return;
        };
        progress.enhanced |= self.has_enhanced_label(arm.pat);
        let completes = !result.is_dead();
        match rest.first() {
            Some(next) if arm.falls_through => {
                if completes {
                    self.state.completing_groups.push(arm.body);
                    if matches!(
                        graph.control(HirNode::Expr(arm.body)),
                        Some(FlowControl::Block { stmts, .. }) if !stmts.is_empty()
                    ) {
                        self.state.fall_throughs.push(next.body);
                    }
                }
            }
            _ if self.is_switch_rule(arm) => {
                progress.after = progress.after.or(Liveness::from(completes));
            }
            _ => progress.after = progress.after.or(*result),
        }
        if let Some(next) = rest.first() {
            progress.arms = rest;
            pending.push(Read::AfterSwitchArm(progress));
            pending.push(Read::Expr(next.body, Liveness::Alive));
        } else {
            self.state.targets.pop();
            *result = if progress.after == Liveness::Alive || self.breaks_to(progress.switch) {
                Liveness::Alive
            } else if progress.has_default
                || progress.enhanced
                || (self.is_enhanced)(progress.switch)
            {
                progress.after
            } else {
                // A legacy switch without a default can miss all labels.
                Liveness::Alive
            };
        }
    }

    fn is_switch_rule(&self, arm: &FlowArm<'db>) -> bool {
        self.bwsm
            .source_map
            .expr_source(arm.body)
            .is_some_and(Option::is_some)
    }

    /// Whether a written label makes the switch enhanced (JLS 14.11.2).
    /// The structural graph supplies the no-match continuation and default.
    fn has_enhanced_label(&self, pat: PatId<'db>) -> bool {
        let body = &self.bwsm.body;
        let mut pending = vec![pat];
        while let Some(pat) = pending.pop() {
            match &body.pats[pat] {
                Pat::TypeTest { .. } | Pat::Destructure { .. } | Pat::Bind { .. } => return true,
                Pat::Literal(expr) => {
                    if matches!(
                        body.exprs[*expr],
                        Expr::Literal(vlie_hir::Literal {
                            kind: vlie_hir::LiteralKind::Null,
                        })
                    ) {
                        return true;
                    }
                }
                Pat::Or(pats) => pending.extend(pats.iter().copied()),
                Pat::Wild | Pat::Missing => {}
            }
        }
        false
    }
}

#[cfg(test)]
pub(super) mod tests {
    std::thread_local! {
        /// The statement regions read on this thread by the JLS judgments.
        pub(crate) static STATEMENTS_READ: std::cell::Cell<usize> =
            const { std::cell::Cell::new(0) };
    }
}
