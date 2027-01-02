// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Control-flow, array, and deferred-callable steps for Java `this`-escape
//! abstract evaluation (`J24011`).

use std::sync::Arc;

use vlie_hir_queries::{Expr, ExprId, StmtId};

use super::refs::{RefVal, extend_unique, push_unique};
use super::resolve::expr_class_type;
use super::state::{DeferredState, LoopKind, Scope, Step};

impl<'a, 'db> Scope<'a, 'db> {
    pub(super) fn step_control_expr(
        &mut self,
        bwsm: &vlie_hir_queries::BodyWithSourceMap<'db>,
        id: ExprId<'db>,
    ) {
        let body = &bwsm.body;
        match &body.exprs[id] {
            Expr::Block { stmts, tail, .. } => {
                if self.is_for_stmt(bwsm, id) {
                    let before = self
                        .frames
                        .last()
                        .map_or((0, 0, 0, 0), |f| f.refs.persistent_count());
                    self.steps.push(Step::LoopEnd {
                        kind: LoopKind::ForBlock(id),
                        before,
                    });
                    self.push_block_statements(stmts, *tail, true);
                    return;
                }
                if let Some(t) = *tail {
                    self.steps.push(Step::Expr(t));
                } else {
                    self.steps.push(Step::PushEmpty);
                }
                for &s in stmts.iter().rev() {
                    self.steps.push(Step::Stmt(s));
                }
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.steps.push(Step::FinishIf {
                    has_else: else_branch.is_some(),
                    is_ternary: self.is_ternary(bwsm, id),
                });
                if let Some(eb) = *else_branch {
                    self.steps.push(Step::Expr(eb));
                }
                self.steps.push(Step::Expr(*then_branch));
                self.steps.push(Step::Discard);
                self.steps.push(Step::Expr(*condition));
            }
            Expr::Loop {
                body: loop_body,
                step,
                ..
            } => {
                let before = self
                    .frames
                    .last()
                    .map_or((0, 0, 0, 0), |f| f.refs.persistent_count());
                self.steps.push(Step::LoopEnd {
                    kind: LoopKind::Loop {
                        body: *loop_body,
                        step: *step,
                    },
                    before,
                });
                self.push_loop_iteration(*loop_body, *step);
            }
            Expr::Match {
                scrutinee,
                arms,
                is_expression,
            } => {
                // Match javac's `ThisEscapeAnalyzer.visitCase`: scan case
                // statements and skip case labels and pattern guards.
                let outer_yields = self
                    .frames
                    .last_mut()
                    .map(|f| std::mem::take(&mut f.refs.yield_refs))
                    .unwrap_or_default();
                self.steps.push(Step::FinishMatch { outer_yields });
                for arm in arms.iter().rev() {
                    self.steps.push(Step::MatchArmEnd {
                        is_expression: *is_expression,
                    });
                    self.steps.push(Step::Expr(arm.body));
                }
                self.steps.push(Step::PushEmpty);
                self.steps.push(Step::Discard);
                self.steps.push(Step::Expr(*scrutinee));
            }
            Expr::Yield { value } => {
                self.steps.push(Step::FinishYield);
                self.steps.push(Step::Expr(*value));
            }
            Expr::Return { value, .. } => {
                if let Some(v) = *value {
                    self.steps.push(Step::FinishReturn);
                    self.steps.push(Step::Expr(v));
                } else if let Some(frame) = self.frames.last_mut() {
                    frame.push_val(Vec::new());
                }
            }
            Expr::Throw(inner) => {
                self.steps.push(Step::FinishThrow(id));
                self.steps.push(Step::Expr(*inner));
            }
            _ => {}
        }
    }

    pub(super) fn step_array_expr(
        &mut self,
        bwsm: &vlie_hir_queries::BodyWithSourceMap<'db>,
        id: ExprId<'db>,
    ) {
        match &bwsm.body.exprs[id] {
            Expr::ArrayInit { elements, .. } => {
                self.steps.push(Step::FinishArrayInit {
                    count: elements.len(),
                });
                for &el in elements.iter().rev() {
                    self.steps.push(Step::Expr(el));
                }
            }
            Expr::ArrayNew {
                dimensions,
                initializer,
                ..
            } => {
                if let Some(init) = *initializer {
                    self.steps.push(Step::Expr(init));
                } else {
                    self.steps.push(Step::PushEmpty);
                }
                for &d in dimensions.iter().rev() {
                    self.steps.push(Step::Discard);
                    self.steps.push(Step::Expr(d));
                }
            }
            Expr::Index { base, index } => {
                self.steps.push(Step::FinishIndex(id));
                self.steps.push(Step::Expr(*base));
                self.steps.push(Step::Discard);
                self.steps.push(Step::Expr(*index));
            }
            Expr::ForEach { source, op } => {
                self.steps.push(Step::FinishForEach {
                    id,
                    source: *source,
                    op: *op,
                });
                self.steps.push(Step::Expr(*source));
            }
            _ => {}
        }
    }

    fn push_block_statements(
        &mut self,
        stmts: &[StmtId<'db>],
        tail: Option<ExprId<'db>>,
        discard_tail: bool,
    ) {
        if let Some(t) = tail {
            if discard_tail {
                self.steps.push(Step::Discard);
            }
            self.steps.push(Step::Expr(t));
        }
        for &s in stmts.iter().rev() {
            self.steps.push(Step::Stmt(s));
        }
    }

    fn push_loop_iteration(&mut self, body: ExprId<'db>, step: Option<ExprId<'db>>) {
        if let Some(s) = step {
            self.steps.push(Step::Discard);
            self.steps.push(Step::Expr(s));
        }
        self.steps.push(Step::Discard);
        self.steps.push(Step::Expr(body));
    }

    pub(super) fn finish_if(&mut self, has_else: bool, is_ternary: bool) {
        let Some(frame) = self.frames.last_mut() else {
            return;
        };
        let else_val = if has_else {
            frame.pop_val()
        } else {
            Vec::new()
        };
        let mut then_val = frame.pop_val();
        if is_ternary {
            extend_unique(&mut then_val, else_val);
            frame.push_val(then_val);
        } else {
            frame.push_val(Vec::new());
        }
    }

    pub(super) fn finish_loop(
        &mut self,
        kind: LoopKind<'db>,
        before: (usize, usize, usize, usize),
    ) {
        let Some(frame) = self.frames.last() else {
            return;
        };
        let now = frame.refs.persistent_count();
        if now == before {
            if let Some(f) = self.frames.last_mut() {
                f.push_val(Vec::new());
            }
            return;
        }
        // Strictly monotonic over a finite per-body reference lattice: iterate
        // until convergence without an arbitrary pass cap (`REQ-5159`).
        let bwsm = Arc::clone(&frame.bwsm);
        self.steps.push(Step::LoopEnd { kind, before: now });
        match kind {
            LoopKind::ForBlock(block_id) => {
                if let Expr::Block { stmts, tail, .. } = &bwsm.body.exprs[block_id] {
                    self.push_block_statements(stmts, *tail, true);
                }
            }
            LoopKind::Loop { body, step } => {
                self.push_loop_iteration(body, step);
            }
        }
    }

    pub(super) fn finish_match_arm(&mut self, is_expression: bool) {
        let Some(frame) = self.frames.last_mut() else {
            return;
        };
        let arm_val = frame.pop_val();
        let yields = std::mem::take(&mut frame.refs.yield_refs);
        if is_expression && let Some(acc) = frame.values.last_mut() {
            extend_unique(acc, arm_val);
            extend_unique(acc, yields);
        }
    }

    pub(super) fn finish_throw(&mut self, id: ExprId<'db>) {
        let val = {
            let Some(frame) = self.frames.last_mut() else {
                return;
            };
            let val = frame.pop_val();
            frame.push_val(Vec::new());
            val
        };
        if !val.is_empty()
            && let Some(site) = self.expr_range(id)
        {
            self.leak_at_current(site);
        }
    }

    pub(super) fn finish_array_init(&mut self, count: usize) {
        let Some(frame) = self.frames.last_mut() else {
            return;
        };
        let mut elems = Vec::with_capacity(count);
        for _ in 0..count {
            elems.push(frame.pop_val());
        }
        let mut out = Vec::new();
        for vals in elems.into_iter().rev() {
            for r in vals {
                if let Some(ind) = r.to_indirect(None) {
                    push_unique(&mut out, ind);
                }
            }
        }
        frame.push_val(out);
    }

    pub(super) fn finish_index(&mut self, id: ExprId<'db>) {
        let Some(frame) = self.frames.last_mut() else {
            return;
        };
        let base_refs = frame.pop_val();
        let elem_ty = expr_class_type(self.db, &frame.inference, id);
        let mut out = Vec::new();
        for r in base_refs {
            if let Some(direct) = r.to_direct(elem_ty) {
                push_unique(&mut out, direct);
            }
        }
        frame.push_val(out);
    }

    pub(super) fn finish_deferred(&mut self, state: DeferredState<'db>) {
        let Some(frame) = self.frames.last_mut() else {
            return;
        };
        let val = frame.pop_val();
        let leaked = self.warnings.len() > state.prev_warnings
            || !val.is_empty()
            || !frame.refs.return_refs.is_empty();
        self.warnings.truncate(state.prev_warnings);
        frame.refs = state.prev_refs;
        if leaked {
            frame.push_val(vec![RefVal::indirect(None)]);
        } else {
            frame.push_val(Vec::new());
        }
    }
}
