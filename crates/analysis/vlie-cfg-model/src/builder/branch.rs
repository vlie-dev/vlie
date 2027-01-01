// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::FxHashMap;
use smallvec::smallvec;
use vlie_hir_queries::flow::{
    FlowArm, FlowControl, FlowEdge, FlowEdgeKind as Edge, FlowPoint, PatternTest,
};
use vlie_hir_queries::{Expr, ExprId, HirNode, PatId};
use vlie_type_model::constant::Constant;

use super::{CfgBuilder, ConditionTargets, LoopFrame, SwitchBreakFrame, SwitchJoinFrame, Task};
use crate::{BasicBlockId, CfgOp, Terminator};

pub(super) fn enter<'db>(expr: ExprId<'db>) -> FlowPoint<'db> {
    FlowPoint::Enter(HirNode::Expr(expr))
}

pub(super) fn exit<'db>(expr: ExprId<'db>) -> FlowPoint<'db> {
    FlowPoint::Exit(HirNode::Expr(expr))
}

fn outcome<'db>(expr: ExprId<'db>, value: bool) -> FlowPoint<'db> {
    FlowPoint::Outcome { expr, value }
}

pub(super) fn entered_expression<'db>(point: FlowPoint<'db>) -> Option<ExprId<'db>> {
    if let FlowPoint::Enter(HirNode::Expr(expr)) = point {
        Some(expr)
    } else {
        None
    }
}

impl<'a, 'db> CfgBuilder<'a, 'db> {
    /// Find a typed edge by the structural port that owns it. A typed
    /// dead edge retains its destination and polarity; when materializing
    /// lexical recovery after an abrupt value that edge still names the
    /// continuation to lower, even though no runtime path takes it.
    pub(super) fn edge_by_kind(&self, from: FlowPoint<'db>, kind: Edge) -> Option<FlowEdge<'db>> {
        self.typed_flow.structural_edge(from, kind)
    }

    pub(super) fn entered_successor(&self, point: FlowPoint<'db>) -> Option<ExprId<'db>> {
        self.successors(point)
            .into_iter()
            .filter(|edge| matches!(edge.kind, Edge::Normal | Edge::Branch))
            .find_map(|edge| entered_expression(edge.target))
    }

    /// An attributed outcome already names the next evaluation point. The
    /// materializer supplies only its physical operation block.
    fn outcome_target(&self, expr: ExprId<'db>, value: bool) -> FlowPoint<'db> {
        let point = outcome(expr, value);
        let Some(edge) = self.successors(point).first().copied() else {
            unreachable!("structural boolean outcome has no continuation: {point:?}");
        };
        edge.target
    }

    fn condition_ports(
        &self,
        tested: ExprId<'db>,
        ports: &[(FlowPoint<'db>, BasicBlockId<'db>)],
    ) -> ConditionTargets<'db> {
        let block_for = |value| {
            let target = self.outcome_target(tested, value);
            let Some((_, block)) = ports.iter().find(|(point, _)| *point == target) else {
                unreachable!("boolean outcome targets an unbound port: {target:?}");
            };
            *block
        };
        ConditionTargets {
            then_block: block_for(true),
            else_block: block_for(false),
            fold: false,
        }
    }

    pub(super) fn schedule_condition(
        &mut self,
        current: BasicBlockId<'db>,
        expr: ExprId<'db>,
        then_block: BasicBlockId<'db>,
        else_block: BasicBlockId<'db>,
        fold: bool,
    ) {
        self.tasks.push(Task::Condition {
            current,
            expr,
            targets: ConditionTargets {
                then_block,
                else_block,
                fold,
            },
        });
    }

    pub(super) fn lower_if(&mut self, outer: ExprId<'db>, current: BasicBlockId<'db>) {
        let Some(condition) = self.entered_successor(enter(outer)) else {
            return;
        };
        let then_point = self.outcome_target(condition, true);
        let else_point = self.outcome_target(condition, false);
        let then_block = self.new_block();
        let else_block = self.new_block();
        self.tasks.push(Task::IfElse {
            else_expr: entered_expression(else_point),
            else_block,
        });
        self.tasks
            .push(Task::ExprAt(entered_expression(then_point), then_block));
        let fold = self.body.loop_condition_tests.contains(&outer);
        self.schedule_condition(current, condition, then_block, else_block, fold);
    }

    /// Evaluate a condition with its true and false continuations kept
    /// separate, so assignments reach only the paths that evaluate them.
    pub(super) fn lower_condition(
        &mut self,
        current: BasicBlockId<'db>,
        expr: ExprId<'db>,
        targets: ConditionTargets<'db>,
    ) {
        let ConditionTargets {
            then_block,
            else_block,
            fold,
        } = targets;
        let constant = match (self.constants.get(expr), &self.body.exprs[expr]) {
            (Some(Constant::Boolean(value)), _) => Some(*value),
            (None, Expr::Literal(lit)) => match lit.kind {
                vlie_hir_queries::LiteralKind::Bool(value) => Some(value),
                _ => None,
            },
            _ => None,
        };
        // Only the whole loop test folds: `while (x || true)` keeps its
        // exit unless the whole expression is a constant (JLS 14.22).
        if fold && constant.is_some() {
            self.tasks.push(Task::Branch {
                expr,
                targets,
                constant,
            });
            self.tasks.push(Task::ExprAt(Some(expr), current));
            return;
        }

        let result_ports = [
            (outcome(expr, true), then_block),
            (outcome(expr, false), else_block),
            // A boolean evaluated as a value joins its outcomes at Exit.
            (exit(expr), then_block),
        ];
        let skeleton = self.skeleton;
        match skeleton.control(HirNode::Expr(expr)) {
            Some(FlowControl::Boolean { lhs, rhs, .. }) => {
                self.record_block(expr, current);
                let mid = self.new_block();
                let lhs_ports = [
                    result_ports[0],
                    result_ports[1],
                    result_ports[2],
                    (enter(*rhs), mid),
                ];
                let left = self.condition_ports(*lhs, &lhs_ports);
                let right = self.condition_ports(*rhs, &result_ports);
                self.tasks.push(Task::Condition {
                    current: mid,
                    expr: *rhs,
                    targets: right,
                });
                self.tasks.push(Task::Condition {
                    current,
                    expr: *lhs,
                    targets: left,
                });
            }
            Some(FlowControl::Not(inner)) => {
                self.record_block(expr, current);
                let mut next = self.condition_ports(*inner, &result_ports);
                next.fold = fold;
                self.tasks.push(Task::Condition {
                    current,
                    expr: *inner,
                    targets: next,
                });
            }
            // A conditional's value preserves each selected arm's true and
            // false continuation (JLS 16.1.5). The same outcome ports apply
            // to Kotlin blocks used as branch values.
            Some(FlowControl::If {
                condition,
                then_branch,
                else_branch: Some(else_branch),
            }) => {
                self.record_block(expr, current);
                let tb = self.new_block();
                let eb = self.new_block();
                let ports = [(enter(*then_branch), tb), (enter(*else_branch), eb)];
                let select = self.condition_ports(*condition, &ports);
                let when_true = self.condition_ports(*then_branch, &result_ports);
                let when_false = self.condition_ports(*else_branch, &result_ports);
                self.tasks.push(Task::Condition {
                    current: eb,
                    expr: *else_branch,
                    targets: when_false,
                });
                self.tasks.push(Task::Condition {
                    current: tb,
                    expr: *then_branch,
                    targets: when_true,
                });
                self.tasks.push(Task::Condition {
                    current,
                    expr: *condition,
                    targets: select,
                });
            }
            Some(FlowControl::Block {
                stmts,
                tail: Some(tail),
                ..
            }) => {
                self.record_block(expr, current);
                let tail_block = self.new_block();
                let next = self.condition_ports(*tail, &result_ports);
                self.current = Some(current);
                self.tasks.push(Task::Condition {
                    current: tail_block,
                    expr: *tail,
                    targets: next,
                });
                self.tasks.push(Task::Goto(tail_block));
                self.tasks.push(Task::Block { stmts, tail: None });
            }
            _ => {
                self.tasks.push(Task::Branch {
                    expr,
                    targets,
                    constant,
                });
                self.tasks.push(Task::ExprAt(Some(expr), current));
            }
        }
    }

    pub(super) fn finish_condition(
        &mut self,
        expr: ExprId<'db>,
        targets: ConditionTargets<'db>,
        constant: Option<bool>,
    ) {
        let Some(block) = self.current else {
            return;
        };
        let ConditionTargets {
            then_block,
            else_block,
            fold,
        } = targets;
        if fold && let Some(value) = constant {
            let (taken, untaken) = if value {
                (then_block, else_block)
            } else {
                (else_block, then_block)
            };
            self.set_goto(block, taken);
            // Kotlin DA checks unreachable code from the condition's end state.
            if self.kotlin.is_some() {
                self.blocks[block].dead_successor = Some(untaken);
            }
        } else {
            // A constant source `if` keeps a reachable vacuous edge, which is
            // both definitely assigned and definitely unassigned (JLS 16.1.1).
            let (then_block, else_block) = match constant {
                Some(true) => (then_block, self.vacuous_edge(else_block)),
                Some(false) => (self.vacuous_edge(then_block), else_block),
                None => (then_block, else_block),
            };
            self.set_terminator(
                block,
                Terminator::Branch {
                    condition: expr,
                    then_block,
                    else_block,
                },
            );
        }
    }

    pub(super) fn lower_null_branch(&mut self, outer: ExprId<'db>) {
        let Some(block) = self.current else { return };
        let Some(tested) = self.entered_successor(enter(outer)) else {
            return;
        };
        let null = self.edge_by_kind(exit(tested), Edge::Null);
        let non_null = self.edge_by_kind(exit(tested), Edge::NonNull);
        let run = self.new_block();
        let skip = self.new_block();
        let block_for = |edge: Option<FlowEdge<'db>>| {
            edge.and_then(|edge| entered_expression(edge.target))
                .map_or(skip, |_| run)
        };
        // Both destinations come from the earlier null split. A selector
        // only runs on the non-null branch, an Elvis fallback on the null
        // branch. The operation expansion of the selector reuses the value
        // already tested, without evaluating its receiver twice.
        let then_block = block_for(non_null);
        let else_block = block_for(null);
        let non_null_dead = non_null.is_some_and(|edge| edge.kind == Edge::Dead);
        let null_dead = null.is_some_and(|edge| edge.kind == Edge::Dead);
        if non_null_dead != null_dead {
            let (taken, untaken) = if non_null_dead {
                (else_block, then_block)
            } else {
                (then_block, else_block)
            };
            self.set_goto(block, taken);
            self.blocks[block].dead_successor = Some(untaken);
        } else {
            self.set_terminator(
                block,
                Terminator::Branch {
                    condition: tested,
                    then_block,
                    else_block,
                },
            );
        }
        self.tasks.push(Task::Join(Some(skip)));
        if let Some(selector) = non_null.and_then(|edge| entered_expression(edge.target)) {
            self.tasks.push(Task::SelectorAt {
                receiver: tested,
                selector,
                block: run,
            });
        } else if let Some(fallback) = null.and_then(|edge| entered_expression(edge.target)) {
            self.tasks.push(Task::ExprAt(Some(fallback), run));
        }
    }

    pub(super) fn lower_loop(&mut self, expr: ExprId<'db>, current: BasicBlockId<'db>) {
        let Some(body) = self.entered_successor(enter(expr)) else {
            return;
        };
        let Some(back) = self.edge_by_kind(exit(body), Edge::Back) else {
            return;
        };
        let Some(next_expr) = entered_expression(back.target) else {
            return;
        };
        let header = self.new_block();
        self.set_goto(current, header);
        // The back edge of the body identifies the continue point. When
        // the skeleton has a separate step, materialize its own back edge
        // as well. A dead back edge is still lowered for lexical recovery.
        let step = (next_expr != body).then(|| (next_expr, self.new_block()));
        let break_target = self.new_block();
        let next = step.map_or(header, |(_, block)| block);
        self.loop_stack.push(LoopFrame {
            expr,
            continue_target: next,
            break_target,
        });
        self.tasks.push(Task::FinishLoop(break_target));
        if let Some((step, block)) = step {
            if self
                .edge_by_kind(exit(step), Edge::Back)
                .is_some_and(|edge| edge.target == enter(body))
            {
                self.tasks.push(Task::Goto(header));
            }
            self.tasks.push(Task::ExprAt(Some(step), block));
        }
        self.tasks.push(Task::Goto(next));
        self.tasks.push(Task::ExprAt(Some(body), header));
    }

    pub(super) fn lower_assert(&mut self, outer: ExprId<'db>, current: BasicBlockId<'db>) {
        let Some(condition) = self.entered_successor(enter(outer)) else {
            return;
        };
        let enabled = self.new_block();
        let failed = self.new_block();
        let after = self.new_block();
        let message = entered_expression(self.outcome_target(condition, false));
        // Disabled assertions evaluate neither operand (JLS 16.2.10).
        self.set_terminator(
            current,
            Terminator::Switch {
                scrutinee: condition,
                arms: Box::new([(None, enabled)]),
                default: Some(after),
            },
        );
        let ports = [
            (self.outcome_target(condition, true), after),
            (self.outcome_target(condition, false), failed),
        ];
        let targets = self.condition_ports(condition, &ports);
        self.tasks.push(Task::FinishAssert(after));
        self.tasks.push(Task::ExprAt(message, failed));
        self.tasks.push(Task::Condition {
            current: enabled,
            expr: condition,
            targets,
        });
    }
}

enum MatchJoin<'db> {
    Yield(BasicBlockId<'db>),
    Break(BasicBlockId<'db>),
    Normal,
}

/// The physical blocks allocated for a structural match region. Its ports
/// name all label alternatives, guards, arm bodies and the unmatched path.
pub(super) struct MatchState<'a, 'db> {
    outer: ExprId<'db>,
    scrutinee: ExprId<'db>,
    scrutinee_end: BasicBlockId<'db>,
    arms: &'a [FlowArm<'db>],
    ports: FxHashMap<FlowPoint<'db>, BasicBlockId<'db>>,
    routes: Vec<Vec<WhenRoute<'a, 'db>>>,
    join: MatchJoin<'db>,
    conts: Vec<Option<BasicBlockId<'db>>>,
    index: usize,
}

impl<'db> MatchState<'_, 'db> {
    fn port(&self, point: FlowPoint<'db>) -> Option<BasicBlockId<'db>> {
        self.ports.get(&point).copied()
    }

    fn required_port(&self, point: FlowPoint<'db>) -> BasicBlockId<'db> {
        let Some(block) = self.port(point) else {
            unreachable!("match continuation has no operation block: {point:?}");
        };
        block
    }
}

#[derive(Copy, Clone)]
struct WhenRoute<'a, 'db> {
    test: &'a PatternTest<'db>,
    entry: BasicBlockId<'db>,
    matched: BasicBlockId<'db>,
    rejected: Option<BasicBlockId<'db>>,
    rejected_is_dead: bool,
}

/// A materialized sequence of structural pattern tests. Each route's success
/// or failure block was bound to its graph edge before any operand is lowered.
pub(super) struct WhenTest<'a, 'db> {
    scrutinee: ExprId<'db>,
    routes: Vec<WhenRoute<'a, 'db>>,
    index: usize,
}

impl<'a, 'db> CfgBuilder<'a, 'db> {
    pub(super) fn lower_match(&mut self, outer: ExprId<'db>, scrutinee_end: BasicBlockId<'db>) {
        let skeleton = self.skeleton;
        let Some(FlowControl::Match {
            arms,
            is_expression,
            ..
        }) = skeleton.control(HirNode::Expr(outer))
        else {
            unreachable!("match continuation belongs to a match expression");
        };
        let Some(scrutinee) = self.entered_successor(enter(outer)) else {
            return;
        };
        let arms = arms.as_slice();
        // Every entry to a Java switch block resets its directly declared
        // locals, including entry along a loop back edge (JLS 16.2.9).
        if self.kotlin.is_none() {
            for arm in arms {
                for binding in self.block_declared_locals(arm.body) {
                    self.emit(scrutinee_end, CfgOp::Unassign(binding));
                }
            }
        }
        let mut ports = FxHashMap::default();
        let miss = FlowPoint::MatchMiss(outer);
        if self
            .successors(miss)
            .iter()
            .any(|edge| edge.target == exit(outer) && edge.kind != Edge::Dead)
        {
            ports.insert(miss, self.new_block());
        }
        for arm in arms {
            ports.insert(arm.entry(), self.new_block());
        }
        let join = if self.kotlin.is_some() {
            MatchJoin::Normal
        } else if *is_expression {
            let target = self.new_block();
            self.switch_join_stack.push(SwitchJoinFrame {
                expr: outer,
                target,
                yielded: false,
            });
            MatchJoin::Yield(target)
        } else {
            let target = self.new_block();
            self.switch_break_stack.push(SwitchBreakFrame {
                expr: outer,
                target,
            });
            MatchJoin::Break(target)
        };
        for arm in arms {
            ports.insert(enter(arm.body), self.new_block());
        }
        for arm in arms {
            if let Some(guard) = arm.guard {
                ports.insert(enter(guard), self.new_block());
            }
            if self.kotlin.is_some() {
                for test in arm.alternatives().iter().skip(1) {
                    ports.insert(test.entry(), self.new_block());
                }
            }
        }
        let routes = if self.kotlin.is_some() {
            arms.iter()
                .map(|arm| {
                    arm.alternatives()
                        .iter()
                        .map(|test| self.when_route(test, &ports))
                        .collect()
                })
                .collect()
        } else {
            Vec::new()
        };
        self.lower_match_arm(Box::new(MatchState {
            outer,
            scrutinee,
            scrutinee_end,
            arms,
            ports,
            routes,
            join,
            conts: Vec::new(),
            index: 0,
        }));
    }

    fn when_route(
        &self,
        test: &'a PatternTest<'db>,
        ports: &FxHashMap<FlowPoint<'db>, BasicBlockId<'db>>,
    ) -> WhenRoute<'a, 'db> {
        let decision = FlowPoint::Pattern(test.pattern());
        let Some(accepted) = self.edge_by_kind(decision, Edge::True) else {
            unreachable!("pattern test has no successful continuation: {decision:?}");
        };
        let rejected = if let Some(condition) = test.boolean_test() {
            // A subjectless boolean condition already has separate outcomes,
            // including the short-circuit paths that made the test false.
            self.successors(outcome(condition, false)).first().copied()
        } else {
            self.edge_by_kind(decision, Edge::False)
                .or_else(|| self.edge_by_kind(decision, Edge::Dead))
        };
        WhenRoute {
            test,
            entry: ports[&test.entry()],
            matched: ports[&accepted.target],
            rejected: rejected.and_then(|edge| ports.get(&edge.target).copied()),
            rejected_is_dead: rejected.is_some_and(|edge| edge.kind == Edge::Dead),
        }
    }

    fn lower_match_arm(&mut self, mut state: Box<MatchState<'a, 'db>>) {
        let Some(arm) = state.arms.get(state.index) else {
            self.finish_match(*state);
            return;
        };
        self.current = Some(state.required_port(arm.entry()));
        if self.kotlin.is_some() {
            let routes = std::mem::take(&mut state.routes[state.index]);
            let Some(first) = routes.first() else {
                unreachable!("Kotlin match arm has no structural pattern test");
            };
            let matched = first.matched;
            let test = WhenTest {
                scrutinee: state.scrutinee,
                routes,
                index: 0,
            };
            self.tasks.push(Task::MatchPatternDone(state));
            self.tasks.push(Task::SetCurrent(matched));
            self.tasks.push(Task::StartWhenTest(test));
        } else {
            // The Java dispatch has selected this label group. Lower its
            // constant operands and pattern operations before the guard.
            self.tasks.push(Task::MatchPatternDone(state));
            self.tasks.push(Task::Pattern(smallvec![arm.pat]));
        }
    }

    pub(super) fn start_when_test(&mut self, test: WhenTest<'a, 'db>) {
        let Some(route) = test.routes.get(test.index).copied() else {
            return;
        };
        let part = route.test.pattern();
        self.current = Some(route.entry);
        self.tasks.push(Task::FinishWhenTest { test, part });
        if let Some(condition) = route.test.boolean_test() {
            // An absent rejected edge is impossible to take at runtime, so
            // allocate a detached block without inheriting the active handler.
            let fail = route
                .rejected
                .unwrap_or_else(|| self.blocks.alloc(crate::cfg::empty_block(None)));
            self.schedule_condition(route.entry, condition, route.matched, fail, false);
        } else {
            self.tasks.push(Task::Pattern(smallvec![part]));
        }
    }

    pub(super) fn finish_when_test(&mut self, mut test: WhenTest<'a, 'db>, part: PatId<'db>) {
        let route = test.routes[test.index];
        if route.test.boolean_test().is_none()
            && let Some(end) = self.current
        {
            // A structural rejected edge may be dead (an irrefutable label
            // before a later label, or a lexical continuation). Kotlin's
            // assignment recovery follows it without making the code live.
            let rejected = route.rejected;
            self.set_terminator(
                end,
                Terminator::Switch {
                    scrutinee: test.scrutinee,
                    arms: Box::new([(Some(part), route.matched)]),
                    default: if route.rejected_is_dead {
                        None
                    } else {
                        rejected
                    },
                },
            );
            if route.rejected_is_dead {
                self.blocks[end].dead_successor = rejected;
            }
        }
        test.index += 1;
        if test.index < test.routes.len() {
            self.tasks.push(Task::StartWhenTest(test));
        }
    }

    pub(super) fn lower_match_arm_body(&mut self, state: Box<MatchState<'a, 'db>>) {
        let Some(matched) = self.current else {
            unreachable!("pattern lowering supplies a block even after divergence");
        };
        let arm = &state.arms[state.index];
        let body = state.required_port(enter(arm.body));
        // Pattern variables have their values before a guard can read them.
        for binding in self.pat_bindings(arm.pat) {
            self.declare(matched, binding, Some(arm.body));
        }
        let selected = if self.kotlin.is_some() {
            matched
        } else {
            let Some(edge) = self.edge_by_kind(FlowPoint::Pattern(arm.pat), Edge::True) else {
                unreachable!("selected Java label group has no continuation");
            };
            let next = state.required_port(edge.target);
            if matched != next {
                self.set_goto(matched, next);
            }
            next
        };
        if let Some(guard) = arm.guard {
            let true_port = self.outcome_target(guard, true);
            let false_port = self.outcome_target(guard, false);
            let accepted = state.required_port(true_port);
            let rejected = state
                .port(false_port)
                .unwrap_or_else(|| self.blocks.alloc(crate::cfg::empty_block(None)));
            self.tasks.push(Task::MatchArmDone(state));
            self.tasks.push(Task::ExprAt(Some(arm.body), body));
            // Kotlin treats a guard like an if-test for reachability; Java
            // folds constant guards for its switch rules.
            self.schedule_condition(selected, guard, accepted, rejected, self.kotlin.is_none());
        } else {
            if selected != body {
                self.set_goto(selected, body);
            }
            self.tasks.push(Task::MatchArmDone(state));
            self.tasks.push(Task::ExprAt(Some(arm.body), body));
        }
    }

    pub(super) fn finish_match_arm(&mut self, mut state: Box<MatchState<'a, 'db>>) {
        let arm = &state.arms[state.index];
        state.index += 1;
        let Some(edge) = self.edge_by_kind(exit(arm.body), Edge::Normal) else {
            unreachable!("match arm has no structural completion port");
        };
        if edge.target == exit(state.outer) {
            // A block arm can complete without yielding a value. JLS 14.22
            // decides this separately from CFG continuation through finally.
            if matches!(state.join, MatchJoin::Yield(_))
                && matches!(self.body.exprs[arm.body], Expr::Block { .. })
            {
                self.switch_arm_blocks.push((state.outer, arm.body));
            }
            state.conts.push(self.current);
        } else if let Some(block) = self.current {
            let next = state.required_port(edge.target);
            self.set_goto(block, next);
        }
        self.lower_match_arm(state);
    }

    fn finish_match(&mut self, mut state: MatchState<'a, 'db>) {
        let miss = FlowPoint::MatchMiss(state.outer);
        let miss_block = state.port(miss);
        let dispatch = self.successors(exit(state.scrutinee));
        if self.kotlin.is_some() {
            if let Some(first) = dispatch.iter().find_map(|edge| state.port(edge.target)) {
                self.set_goto(state.scrutinee_end, first);
            } else {
                // An exhaustive empty when has no normal label continuation.
                self.set_terminator(
                    state.scrutinee_end,
                    Terminator::Switch {
                        scrutinee: state.scrutinee,
                        arms: Box::new([]),
                        default: None,
                    },
                );
            }
        } else {
            let labels: FxHashMap<_, _> = state
                .arms
                .iter()
                .map(|arm| (arm.entry(), arm.pat))
                .collect();
            let arms = dispatch
                .iter()
                .filter_map(|edge| {
                    let pat = labels.get(&edge.target).copied()?;
                    Some((Some(pat), state.required_port(edge.target)))
                })
                .collect();
            let default = dispatch
                .iter()
                .find(|edge| edge.target == miss)
                .and_then(|edge| state.port(edge.target));
            self.set_terminator(
                state.scrutinee_end,
                Terminator::Switch {
                    scrutinee: state.scrutinee,
                    arms,
                    default,
                },
            );
        }
        self.current = match state.join {
            MatchJoin::Yield(join) => {
                let yielded = self
                    .switch_join_stack
                    .pop()
                    .is_some_and(|frame| frame.yielded);
                // javac's `Flow.AssignAnalyzer` takes the path out of the last
                // group as dead when the groups miss a selector value. The
                // code after the switch stays reachable along it. Run this
                // before appending `miss_block` so `last_mut()` always names
                // the last switch arm.
                if self.uncovered_groups.contains(&state.outer)
                    && let Some(end) = state.conts.last_mut()
                    && let Some(block) = *end
                {
                    let vacuous = self.vacuous_edge(join);
                    self.set_goto(block, vacuous);
                    *end = None;
                }
                if let Some(default) = miss_block {
                    state.conts.push(Some(default));
                }
                for &block in state.conts.iter().flatten() {
                    self.set_goto(block, join);
                }
                self.switch_joins.push((state.scrutinee_end, join));
                // A loop's exit block stands in `conts` even when nothing
                // reaches it, so the result expressions are read off the arms.
                let gives_result = yielded
                    || state.arms.iter().any(|arm| {
                        !matches!(
                            self.body.exprs[arm.body],
                            Expr::Block { .. } | Expr::Throw { .. }
                        )
                    });
                if !gives_result {
                    self.switch_no_result.push(state.outer);
                }
                // The switch is an expression, so what follows it is reached
                // whenever it is, also when no arm gives a value.
                Some(join)
            }
            MatchJoin::Break(target) => {
                self.switch_break_stack.pop();
                if let Some(default) = miss_block {
                    state.conts.push(Some(default));
                }
                for &block in state.conts.iter().flatten() {
                    self.set_goto(block, target);
                }
                // A switch statement can continue via break even when every
                // arm diverges. With no breaks the target stays unreachable.
                Some(target)
            }
            MatchJoin::Normal => {
                if let Some(default) = miss_block {
                    state.conts.push(Some(default));
                }
                self.join(&state.conts)
            }
        };
    }
}
