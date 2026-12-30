// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smallvec::smallvec;
use vlie_hir::{BinaryOp, Expr, ExprId, LabelId, MatchArm, Pat, PatId, UnaryOp};
use vlie_types::constant::Constant;

use super::{CfgBuilder, ConditionTargets, LoopFrame, SwitchBreakFrame, Task};
use crate::{BasicBlockId, CfgOp, Terminator};

impl<'a, 'db> CfgBuilder<'a, 'db> {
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

    pub(super) fn lower_if(
        &mut self,
        outer: ExprId<'db>,
        condition: ExprId<'db>,
        then_branch: ExprId<'db>,
        else_branch: Option<ExprId<'db>>,
        current: BasicBlockId<'db>,
    ) {
        let then_block = self.new_block();
        let else_block = self.new_block();
        self.tasks.push(Task::IfElse {
            else_expr: else_branch,
            else_block,
        });
        self.tasks.push(Task::ExprAt(Some(then_branch), then_block));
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
                vlie_hir::LiteralKind::Bool(value) => Some(value),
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

        match self.body.exprs[expr] {
            Expr::BinaryOp {
                lhs,
                rhs,
                op: op @ (BinaryOp::And | BinaryOp::Or),
            } => {
                let mid = self.new_block();
                let (t, f) = if op == BinaryOp::And {
                    (mid, else_block)
                } else {
                    (then_block, mid)
                };
                self.schedule_condition(mid, rhs, then_block, else_block, false);
                self.schedule_condition(current, lhs, t, f, false);
            }
            Expr::UnaryOp {
                expr: inner,
                op: UnaryOp::Not,
            } => {
                self.schedule_condition(current, inner, else_block, then_block, fold);
            }
            // JLS 16.1.5: each result branch of a boolean conditional has its
            // own definitely-assigned state on true and false.
            Expr::If {
                condition,
                then_branch,
                else_branch: Some(else_branch),
            } => {
                let tb = self.new_block();
                let eb = self.new_block();
                self.schedule_condition(eb, else_branch, then_block, else_block, false);
                self.schedule_condition(tb, then_branch, then_block, else_block, false);
                self.schedule_condition(current, condition, tb, eb, false);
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

    pub(super) fn lower_null_branch(
        &mut self,
        tested: ExprId<'db>,
        deferred: ExprId<'db>,
        run_when_non_null: bool,
    ) {
        let Some(block) = self.current else {
            return;
        };
        let run = self.new_block();
        let skip = self.new_block();
        let (then_block, else_block) = if run_when_non_null {
            (run, skip)
        } else {
            (skip, run)
        };
        self.set_terminator(
            block,
            Terminator::Branch {
                condition: tested,
                then_block,
                else_block,
            },
        );
        self.tasks.push(Task::Join(Some(skip)));
        self.tasks.push(if run_when_non_null {
            Task::SelectorAt {
                receiver: tested,
                selector: deferred,
                block: run,
            }
        } else {
            Task::ExprAt(Some(deferred), run)
        });
    }

    pub(super) fn lower_loop(
        &mut self,
        expr: ExprId<'db>,
        body: ExprId<'db>,
        step: Option<ExprId<'db>>,
        label: Option<LabelId>,
        current: BasicBlockId<'db>,
    ) {
        let header = self.new_block();
        self.set_goto(current, header);
        let step = step.map(|step| (step, self.new_block()));
        let next = step.map_or(header, |(_, block)| block);
        let break_target = self.new_block();
        let seq = self.alloc_break_seq();
        self.loop_stack.push(LoopFrame {
            expr,
            label,
            continue_target: next,
            break_target,
            finally_depth: self.finally_stack.len(),
            seq,
        });
        // Both normal completion of the body and `continue` run the step
        // (JLS 14.16). Lower it even when neither edge reaches it.
        self.tasks.push(Task::FinishLoop(break_target));
        if let Some((step, block)) = step {
            self.tasks.push(Task::Goto(header));
            self.tasks.push(Task::ExprAt(Some(step), block));
        }
        self.tasks.push(Task::Goto(next));
        self.tasks.push(Task::ExprAt(Some(body), header));
    }

    pub(super) fn lower_assert(
        &mut self,
        condition: ExprId<'db>,
        message: Option<ExprId<'db>>,
        current: BasicBlockId<'db>,
    ) {
        let enabled = self.new_block();
        let failed = self.new_block();
        let after = self.new_block();
        // Disabled assertions evaluate neither operand (JLS 16.2.10).
        self.set_terminator(
            current,
            Terminator::Switch {
                scrutinee: condition,
                arms: Box::new([(None, enabled)]),
                default: Some(after),
            },
        );
        self.tasks.push(Task::FinishAssert(after));
        self.tasks.push(Task::ExprAt(message, failed));
        self.schedule_condition(enabled, condition, after, failed, false);
    }
}

enum MatchJoin<'db> {
    Yield(BasicBlockId<'db>),
    Break(BasicBlockId<'db>),
    Normal,
}

/// State threaded through the pattern, guard, and body of each arm.
pub(super) struct MatchState<'a, 'db> {
    outer: ExprId<'db>,
    scrutinee: ExprId<'db>,
    scrutinee_end: BasicBlockId<'db>,
    arms: &'a [MatchArm<'db>],
    tests: Vec<BasicBlockId<'db>>,
    bodies: Vec<BasicBlockId<'db>>,
    default: Option<BasicBlockId<'db>>,
    join: MatchJoin<'db>,
    conts: Vec<Option<BasicBlockId<'db>>>,
    index: usize,
}

pub(super) struct WhenTest<'a, 'db> {
    scrutinee: ExprId<'db>,
    remaining: &'a [PatId<'db>],
    matched: BasicBlockId<'db>,
    fail: Option<BasicBlockId<'db>>,
}

impl<'a, 'db> CfgBuilder<'a, 'db> {
    pub(super) fn lower_match(&mut self, outer: ExprId<'db>, scrutinee_end: BasicBlockId<'db>) {
        let Expr::Match {
            scrutinee,
            arms,
            is_expression,
        } = &self.body.exprs[outer]
        else {
            unreachable!("match continuation belongs to a match expression");
        };
        let scrutinee = *scrutinee;
        let arms = arms.as_ref();
        // Every entry to a Java switch block resets its directly declared
        // locals, including entry along a loop back edge (JLS 16.2.9).
        if self.kotlin.is_none() {
            for arm in arms {
                for b in self.block_declared_locals(arm.body) {
                    self.emit(scrutinee_end, CfgOp::Unassign(b));
                }
            }
        }
        let exhaustive = self.expected_exhaustive.contains(&outer)
            || arms
                .iter()
                .any(|arm| arm.guard.is_none() && self.pat_is_irrefutable(arm.pat));
        let default = (!exhaustive).then(|| self.new_block());
        let tests = arms.iter().map(|_| self.new_block()).collect();
        let join = if self.kotlin.is_some() {
            MatchJoin::Normal
        } else if *is_expression {
            let target = self.new_block();
            self.switch_join_stack.push((target, false));
            MatchJoin::Yield(target)
        } else {
            let target = self.new_block();
            let seq = self.alloc_break_seq();
            self.switch_break_stack.push(SwitchBreakFrame {
                target,
                finally_depth: self.finally_stack.len(),
                seq,
            });
            MatchJoin::Break(target)
        };
        // A failed guard goes to the next test. A colon arm falls through
        // directly to the next body, past its pattern and guard (JLS 14.11.3).
        let bodies = arms.iter().map(|_| self.new_block()).collect();
        self.lower_match_arm(Box::new(MatchState {
            outer,
            scrutinee,
            scrutinee_end,
            arms,
            tests,
            bodies,
            default,
            join,
            conts: Vec::new(),
            index: 0,
        }));
    }

    fn lower_match_arm(&mut self, state: Box<MatchState<'a, 'db>>) {
        let i = state.index;
        let Some(arm) = state.arms.get(i) else {
            self.finish_match(*state);
            return;
        };
        let test = state.tests[i];
        if self.kotlin.is_some() {
            let matched = if arm.guard.is_some() {
                self.new_block()
            } else {
                state.bodies[i]
            };
            let remaining = match &self.body.pats[arm.pat] {
                Pat::Or(parts) => parts.as_ref(),
                _ => std::slice::from_ref(&arm.pat),
            };
            let fail = self.match_failure(&state);
            let scrutinee = state.scrutinee;
            self.current = Some(test);
            self.tasks.push(Task::MatchPatternDone(state));
            self.tasks.push(Task::SetCurrent(matched));
            self.tasks.push(Task::StartWhenTest(WhenTest {
                scrutinee,
                remaining,
                matched,
                fail,
            }));
        } else {
            self.current = Some(test);
            self.tasks.push(Task::MatchPatternDone(state));
            self.tasks.push(Task::Pattern(smallvec![arm.pat]));
        }
    }

    fn match_failure(&self, state: &MatchState<'_, 'db>) -> Option<BasicBlockId<'db>> {
        state.tests.get(state.index + 1).copied().or(state.default)
    }

    /// Kotlin tests alternatives in order. A successful test skips the rest;
    /// each failure carries the effects of the test into the next one.
    pub(super) fn start_when_test(&mut self, mut test: WhenTest<'a, 'db>) {
        if let Some((&part, remaining)) = test.remaining.split_first() {
            test.remaining = remaining;
            self.tasks.push(Task::FinishWhenTest { test, part });
            self.tasks.push(Task::Pattern(smallvec![part]));
        }
    }

    pub(super) fn finish_when_test(&mut self, test: WhenTest<'a, 'db>, part: PatId<'db>) {
        if let Some(end) = self.current {
            let next = if test.remaining.is_empty() {
                test.fail
            } else {
                Some(self.new_block())
            };
            self.set_terminator(
                end,
                Terminator::Switch {
                    scrutinee: test.scrutinee,
                    arms: Box::new([(Some(part), test.matched)]),
                    // An exhaustive match has no unmatched continuation. Kotlin
                    // still tests arms after a misplaced `else`.
                    default: next,
                },
            );
            self.current = next;
            if !test.remaining.is_empty() {
                self.tasks.push(Task::StartWhenTest(test));
            }
        }
    }

    pub(super) fn lower_match_arm_body(&mut self, state: Box<MatchState<'a, 'db>>) {
        let Some(matched) = self.current else {
            unreachable!("pattern lowering supplies a block even after divergence");
        };
        let i = state.index;
        let arm = &state.arms[i];
        let body = state.bodies[i];
        let fail = self.match_failure(&state);
        // Pattern variables have their values before a guard can read them.
        for b in self.pat_bindings(arm.pat) {
            self.declare(matched, b, Some(arm.body));
        }
        self.tasks.push(Task::MatchArmDone(state));
        self.tasks.push(Task::ExprAt(Some(arm.body), body));
        if let Some(guard) = arm.guard {
            let fail = fail.unwrap_or_else(|| self.blocks.alloc(crate::cfg::empty_block(None)));
            // Kotlin treats a guard like an if-test for reachability; Java
            // folds constant guards for its switch rules.
            self.schedule_condition(matched, guard, body, fail, self.kotlin.is_none());
        } else if matched != body {
            self.set_goto(matched, body);
        }
    }

    pub(super) fn finish_match_arm(&mut self, mut state: Box<MatchState<'a, 'db>>) {
        let arm = &state.arms[state.index];
        state.index += 1;
        if arm.falls_through
            && let Some(&next) = state.bodies.get(state.index)
        {
            if let Some(block) = self.current {
                self.set_goto(block, next);
            }
        } else {
            // A block arm can complete without yielding a value. JLS 14.22
            // decides this separately from CFG continuation through finally.
            if matches!(state.join, MatchJoin::Yield(_))
                && matches!(self.body.exprs[arm.body], Expr::Block { .. })
            {
                self.switch_arm_blocks.push((state.outer, arm.body));
            }
            state.conts.push(self.current);
        }
        self.lower_match_arm(state);
    }

    fn finish_match(&mut self, mut state: MatchState<'a, 'db>) {
        if let Some(default) = state.default {
            state.conts.push(Some(default));
        }
        if self.kotlin.is_some()
            && let Some(&first) = state.tests.first()
        {
            self.set_goto(state.scrutinee_end, first);
        } else {
            self.set_terminator(
                state.scrutinee_end,
                Terminator::Switch {
                    scrutinee: state.scrutinee,
                    arms: state
                        .arms
                        .iter()
                        .zip(state.tests)
                        .map(|(arm, test)| (Some(arm.pat), test))
                        .collect(),
                    default: state.default,
                },
            );
        }
        self.current = match state.join {
            MatchJoin::Yield(join) => {
                let yielded = self.switch_join_stack.pop().is_some_and(|(_, used)| used);
                // javac's `Flow.AssignAnalyzer` takes the path out of the last
                // group as dead when the groups miss a selector value. The
                // code after the switch stays reachable along it.
                if self.uncovered_groups.contains(&state.outer)
                    && let Some(end) = state.conts.last_mut()
                    && let Some(block) = *end
                {
                    let vacuous = self.vacuous_edge(join);
                    self.set_goto(block, vacuous);
                    *end = None;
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
                for &block in state.conts.iter().flatten() {
                    self.set_goto(block, target);
                }
                // A switch statement can continue via break even when every
                // arm diverges. With no breaks the target stays unreachable.
                Some(target)
            }
            MatchJoin::Normal => self.join(&state.conts),
        };
    }
}
