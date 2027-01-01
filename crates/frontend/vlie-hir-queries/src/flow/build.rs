// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Materialization of the shared structural instructions as directed edges.

use std::sync::Arc;

use super::plan::PatternTest;
use super::{
    FlowArm, FlowControl, FlowEdgeKind as Edge, FlowPlan, FlowPoint, FlowSkeleton, FlowTransfer,
    enter, exit, outcome,
};
use crate::{ExprId, HirNode};

pub(super) fn build_skeleton<'db>(plan: &Arc<FlowPlan<'db>>) -> FlowSkeleton<'db> {
    let mut builder = Builder {
        graph: FlowSkeleton {
            plan: Arc::clone(plan),
            ..FlowSkeleton::default()
        },
        route: 0,
    };
    for transfer in &plan.exceptions {
        let entry = builder.route_entry(transfer);
        builder.graph.exception_entries.push(entry);
    }
    let first = plan.root.map_or(FlowPoint::BodyExit, enter);
    builder.defaults(FlowPoint::BodyEntry, Edge::Normal, &plan.defaults, first);
    if let Some(root) = plan.root {
        builder
            .graph
            .edge(exit(root), FlowPoint::BodyExit, Edge::Normal);
    }
    for instruction in &plan.nodes {
        builder.control(instruction.node, &instruction.control, plan);
    }
    builder.graph
}

struct Builder<'db> {
    graph: FlowSkeleton<'db>,
    route: usize,
}

impl<'db> Builder<'db> {
    fn sequence(
        &mut self,
        start: FlowPoint<'db>,
        children: &[(FlowPoint<'db>, FlowPoint<'db>)],
        end: FlowPoint<'db>,
    ) {
        let mut previous = start;
        for &(entry, exit) in children {
            self.graph.edge(previous, entry, Edge::Normal);
            previous = exit;
        }
        self.graph.edge(previous, end, Edge::Normal);
    }

    fn defaults(
        &mut self,
        from: FlowPoint<'db>,
        kind: Edge,
        defaults: &[ExprId<'db>],
        end: FlowPoint<'db>,
    ) -> FlowPoint<'db> {
        let first = defaults
            .first()
            .copied()
            .map_or(end, FlowPoint::DefaultArgument);
        self.graph.edge(from, first, kind);
        for (index, &default) in defaults.iter().enumerate() {
            let decision = FlowPoint::DefaultArgument(default);
            let next = defaults
                .get(index + 1)
                .copied()
                .map_or(end, FlowPoint::DefaultArgument);
            self.graph.edge(decision, enter(default), Edge::Branch);
            self.graph.edge(decision, next, Edge::Branch);
            self.graph.edge(exit(default), next, Edge::Normal);
        }
        first
    }

    /// Materialize one route through shared finally bodies. The entry may
    /// later be reached by an explicit jump or a typed Nothing value.
    fn route_entry(&mut self, transfer: &FlowTransfer<'db>) -> FlowPoint<'db> {
        let mut target = transfer.target;
        for &clause in transfer.finally.iter().rev() {
            let route = self.route;
            self.route += 1;
            let entry = FlowPoint::FinallyEnter { clause, route };
            let resume = FlowPoint::FinallyResume { clause, route };
            self.graph.edge(entry, enter(clause), Edge::Finally);
            self.graph.edge(exit(clause), resume, Edge::Finally);
            self.graph.edge(resume, target, Edge::Finally);
            target = entry;
        }
        target
    }

    fn transfer(&mut self, from: FlowPoint<'db>, kind: Edge, transfer: &FlowTransfer<'db>) {
        let first = self.route_entry(transfer);
        self.graph.edge(from, first, kind);
        if !transfer.abandoned.is_empty() {
            self.graph
                .abandoned
                .insert((from, first), transfer.abandoned.clone().into_boxed_slice());
        }
    }

    fn normal_try_exit(
        &mut self,
        from: FlowPoint<'db>,
        target: FlowPoint<'db>,
        finally: Option<ExprId<'db>>,
    ) {
        let mut transfer = FlowTransfer::direct(target);
        transfer.finally.extend(finally);
        self.transfer(from, Edge::Normal, &transfer);
    }

    /// A tested leaf completes expression evaluation before splitting its two
    /// outcomes. A composite with separate outcome paths provides these itself.
    fn leaf_outcomes(&mut self, expr: ExprId<'db>) {
        self.graph.edge(exit(expr), outcome(expr, true), Edge::True);
        self.graph
            .edge(exit(expr), outcome(expr, false), Edge::False);
    }

    fn result(&mut self, from: FlowPoint<'db>, expr: ExprId<'db>, tested: bool, value: bool) {
        let to = if tested {
            outcome(expr, value)
        } else {
            exit(expr)
        };
        self.graph.edge(from, to, Edge::Normal);
    }

    fn control(&mut self, node: HirNode<'db>, control: &FlowControl<'db>, plan: &FlowPlan<'db>) {
        let start = FlowPoint::Enter(node);
        let end = FlowPoint::Exit(node);
        let Some(expr) = node.as_expr() else {
            if let FlowControl::Sequence(points) = control {
                self.sequence(start, points, end);
            }
            return;
        };
        let tested = plan.tested.contains(&expr);
        match control {
            FlowControl::Sequence(points) => {
                if let Some(lambdas) = plan.call_lambdas.get(&expr) {
                    self.call_sequence(start, expr, points, lambdas);
                } else {
                    self.sequence(start, points, end);
                }
            }
            FlowControl::Block {
                points,
                tail: Some(tail),
                ..
            } if tested => {
                // A tested block forwards the outcome of its final expression.
                let earlier = &points[..points.len().saturating_sub(1)];
                self.sequence(start, earlier, enter(*tail));
                for value in [true, false] {
                    self.result(outcome(*tail, value), expr, tested, value);
                }
                return;
            }
            FlowControl::Block { points, .. } => self.sequence(start, points, end),
            FlowControl::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.graph.edge(start, enter(*condition), Edge::Normal);
                self.graph
                    .edge(outcome(*condition, true), enter(*then_branch), Edge::Normal);
                self.graph.edge(
                    outcome(*condition, false),
                    else_branch.map_or(end, enter),
                    Edge::Normal,
                );
                if tested && let Some(other) = else_branch {
                    for value in [true, false] {
                        self.result(outcome(*then_branch, value), expr, tested, value);
                        self.result(outcome(*other, value), expr, tested, value);
                    }
                    return;
                }
                self.graph.edge(exit(*then_branch), end, Edge::Normal);
                if let Some(other) = else_branch {
                    self.graph.edge(exit(*other), end, Edge::Normal);
                }
            }
            FlowControl::Loop { body, step, .. } => {
                self.graph.edge(start, enter(*body), Edge::Normal);
                self.graph
                    .edge(exit(*body), step.map_or(enter(*body), enter), Edge::Back);
                if let Some(step) = step {
                    self.graph.edge(exit(*step), enter(*body), Edge::Back);
                }
                self.graph.edge(start, end, Edge::Dead);
            }
            FlowControl::Jump {
                kind,
                value,
                transfer,
            } => {
                let jump = if let Some(value) = value {
                    self.graph.edge(start, enter(*value), Edge::Normal);
                    exit(*value)
                } else {
                    start
                };
                self.transfer(jump, kind.edge(), transfer);
                self.graph.edge(jump, end, Edge::Dead);
            }
            FlowControl::Lambda { body, defaults } => {
                self.graph.edge(start, end, Edge::Normal);
                let invocation = self.graph.lambda_invocation_point(expr);
                let entry = self.defaults(invocation, Edge::LambdaEntry, defaults, enter(*body));
                self.graph.lambdas.insert(expr, (*body, entry));
                let returned = FlowPoint::LambdaReturn(expr);
                self.graph.edge(exit(*body), returned, Edge::Normal);
                if self.graph.lambda_call(expr).is_none() {
                    self.graph.edge(returned, end, Edge::LambdaExit);
                }
            }
            FlowControl::Boolean { lhs, rhs, and } => {
                self.graph.edge(start, enter(*lhs), Edge::Normal);
                self.graph
                    .edge(outcome(*lhs, *and), enter(*rhs), Edge::Normal);
                self.result(outcome(*lhs, !*and), expr, tested, !*and);
                for value in [true, false] {
                    self.result(outcome(*rhs, value), expr, tested, value);
                }
                return;
            }
            FlowControl::Not(inner) if tested => {
                self.graph.edge(start, enter(*inner), Edge::Normal);
                for value in [true, false] {
                    self.result(outcome(*inner, value), expr, tested, !value);
                }
                return;
            }
            FlowControl::Not(inner) => self.sequence(start, &[(enter(*inner), exit(*inner))], end),
            FlowControl::NullBranch {
                first,
                second,
                run_when_non_null,
            } => {
                let (selected, skipped) = if *run_when_non_null {
                    (Edge::NonNull, Edge::Null)
                } else {
                    (Edge::Null, Edge::NonNull)
                };
                self.graph.edge(start, enter(*first), Edge::Normal);
                self.graph.edge(exit(*first), enter(*second), selected);
                self.graph.edge(exit(*first), end, skipped);
                self.graph.edge(exit(*second), end, Edge::Normal);
            }
            FlowControl::Match {
                scrutinee,
                arms,
                default,
                kotlin,
                ..
            } => self.match_expr(expr, *scrutinee, arms, *default, *kotlin),
            FlowControl::Try {
                body,
                catches,
                finally,
                unhandled,
            } => {
                self.graph.edge(start, enter(*body), Edge::Normal);
                self.normal_try_exit(exit(*body), end, *finally);
                if !catches.is_empty() {
                    let dispatch = FlowPoint::CatchDispatch(expr);
                    // Handler entry is structurally possible irrespective of
                    // types. The diagnostic stage adds per-operation throws.
                    self.graph.edge(enter(*body), dispatch, Edge::Catch);
                    for &catch in catches {
                        self.graph.edge(dispatch, enter(catch), Edge::Catch);
                        self.normal_try_exit(exit(catch), end, *finally);
                    }
                    self.transfer(dispatch, Edge::Throw, unhandled);
                }
            }
            FlowControl::Synchronized { lock, body } => self.sequence(
                start,
                &[(enter(*lock), exit(*lock)), (enter(*body), exit(*body))],
                end,
            ),
            FlowControl::Assert {
                condition,
                message,
                failure,
            } => {
                self.graph.edge(start, end, Edge::Branch);
                self.graph.edge(start, enter(*condition), Edge::Branch);
                self.graph
                    .edge(outcome(*condition, true), end, Edge::Normal);
                let failed = outcome(*condition, false);
                let throws = if let Some(message) = message {
                    self.graph.edge(failed, enter(*message), Edge::Normal);
                    exit(*message)
                } else {
                    failed
                };
                self.transfer(throws, Edge::Throw, failure);
            }
        }
        if tested {
            self.leaf_outcomes(expr);
        }
    }

    fn call_sequence(
        &mut self,
        start: FlowPoint<'db>,
        call: ExprId<'db>,
        points: &[(FlowPoint<'db>, FlowPoint<'db>)],
        lambdas: &[ExprId<'db>],
    ) {
        let first = lambdas
            .first()
            .copied()
            .map_or(exit(call), FlowPoint::InvokeLambda);
        self.sequence(start, points, first);
        for (index, &lambda) in lambdas.iter().enumerate() {
            let next = lambdas
                .get(index + 1)
                .copied()
                .map_or(exit(call), FlowPoint::InvokeLambda);
            self.graph
                .edge(FlowPoint::InvokeLambda(lambda), next, Edge::Normal);
            self.graph
                .edge(FlowPoint::LambdaReturn(lambda), next, Edge::LambdaExit);
            let thrown = FlowPoint::LambdaAbruptExit(lambda);
            let handler = self.graph.exception_exit(call);
            self.graph.edge(thrown, handler, Edge::Throw);
            if let Some(transfer) = self.graph.exception_transfer(call)
                && !transfer.abandoned.is_empty()
            {
                let abandoned = transfer.abandoned.clone().into_boxed_slice();
                self.graph.abandoned.insert((thrown, handler), abandoned);
            }
        }
    }

    fn match_expr(
        &mut self,
        expr: ExprId<'db>,
        scrutinee: ExprId<'db>,
        arms: &[FlowArm<'db>],
        default: bool,
        kotlin: bool,
    ) {
        let end = exit(expr);
        let miss = FlowPoint::MatchMiss(expr);
        self.graph.edge(enter(expr), enter(scrutinee), Edge::Normal);
        let dispatch = exit(scrutinee);
        if !default {
            self.graph.edge(miss, end, Edge::Branch);
        }
        if kotlin {
            // Every failed test carries its resulting state into the next
            // test. A successful alternative skips the remaining labels.
            self.graph.edge(
                dispatch,
                arms.first().map_or(miss, FlowArm::entry),
                Edge::Normal,
            );
        } else {
            for arm in arms {
                self.graph.edge(dispatch, arm.entry(), Edge::Branch);
            }
            if !default {
                self.graph.edge(dispatch, miss, Edge::Branch);
            }
        }
        for (index, arm) in arms.iter().enumerate() {
            let next_arm = arms.get(index + 1);
            let fail = next_arm.map_or(miss, FlowArm::entry);
            let matched = arm.guard.map_or(enter(arm.body), enter);
            if kotlin {
                for (alternative, test) in arm.alternatives.iter().enumerate() {
                    let next_test = arm
                        .alternatives
                        .get(alternative + 1)
                        .map_or(fail, PatternTest::entry);
                    // Recovery of a misplaced else still tests later labels,
                    // matching kotlinc's analysis of the malformed when.
                    self.pattern_test(test, matched, next_test, next_test != miss);
                }
            } else {
                // The switch's dispatch selects the whole Java label group.
                // Its label operands are compile-time values; only a guard
                // can fail after selecting that group. Do not duplicate the
                // dispatch as a chain of runtime alternative tests.
                let decision = FlowPoint::Pattern(arm.pat);
                let mut operands = arm
                    .alternatives
                    .iter()
                    .flat_map(|test| test.operands.iter().copied());
                if let Some(first) = operands.next() {
                    let mut previous = exit(first);
                    for operand in operands {
                        self.graph.edge(previous, enter(operand), Edge::Normal);
                        previous = exit(operand);
                    }
                    self.graph.edge(previous, decision, Edge::Normal);
                }
                self.graph.edge(decision, matched, Edge::True);
            }
            if let Some(guard) = arm.guard {
                self.graph
                    .edge(outcome(guard, true), enter(arm.body), Edge::Normal);
                self.graph.edge(outcome(guard, false), fail, Edge::Normal);
            }
            let next = next_arm
                .filter(|_| arm.falls_through)
                .map_or(end, |next| enter(next.body));
            self.graph.edge(exit(arm.body), next, Edge::Normal);
        }
    }

    fn pattern_test(
        &mut self,
        test: &PatternTest<'db>,
        matched: FlowPoint<'db>,
        fail: FlowPoint<'db>,
        later_test: bool,
    ) {
        let decision = FlowPoint::Pattern(test.pat);
        if let Some(condition) = test.boolean_test {
            self.graph
                .edge(outcome(condition, true), decision, Edge::Normal);
            self.graph
                .edge(outcome(condition, false), fail, Edge::Normal);
            self.graph.edge(decision, matched, Edge::True);
            return;
        }
        if let Some((&first, rest)) = test.operands.split_first() {
            let mut previous = exit(first);
            for &operand in rest {
                self.graph.edge(previous, enter(operand), Edge::Normal);
                previous = exit(operand);
            }
            self.graph.edge(previous, decision, Edge::Normal);
        }
        self.graph.edge(decision, matched, Edge::True);
        if test.irrefutable && !later_test {
            self.graph.edge(decision, fail, Edge::Dead);
        } else {
            self.graph.edge(decision, fail, Edge::False);
        }
    }
}
