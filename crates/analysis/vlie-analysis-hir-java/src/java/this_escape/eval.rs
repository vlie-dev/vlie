// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Iterative expression and statement evaluation for Java `this`-escape
//! analysis (`J24011`).
//!
//! Drives both intraprocedural HIR traversal and interprocedural body calls on
//! explicit heap stacks (`frames` and `steps`) with zero Rust call recursion,
//! satisfying the 2 MiB default-stack contract (`SPC-0200`, `REQ-9889`).

use std::sync::Arc;

use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{Expr, ExprId, FunctionLoc, HirNode, Pat, Stmt, StmtId};
use vlie_item_tree::{ClassItem, ClassKind, MemberItem, Visibility};

use super::refs::{RefSet, RefVal};
use super::resolve::expr_class_type;
use super::state::{BodyEntry, CallFrame, DeferredState, ReturnMode, Scope, Step};
use super::{extensible, source_type_id};

impl<'a, 'db> Scope<'a, 'db> {
    /// Analyze every public or protected constructor (or implicit default
    /// constructor) of an externally extendable class.
    pub(super) fn analyze_class(&mut self, class: &ClassItem, loc: &ItemLoc) {
        if class.kind != ClassKind::Class || !extensible(class) {
            return;
        }
        let Some(class_id) = source_type_id(self.db, self.file_id, self.tree, loc) else {
            return;
        };
        let constructors: Vec<u32> = class
            .members
            .iter()
            .enumerate()
            .filter(|(_, m)| matches!(m, MemberItem::Constructor(_)))
            .map(|(i, _)| i as u32)
            .collect();

        self.target_class = Some(class_id);
        if constructors.is_empty() {
            let initial = vec![RefVal::direct(Some(class_id))];
            let site = self.class_range(class);
            self.enqueue_source_initializers(class_id, loc, &initial, site, true);
            self.run_worklist();
        } else {
            for index in constructors {
                let MemberItem::Constructor(ctor) = &class.members[index as usize] else {
                    continue;
                };
                if !matches!(ctor.visibility, Visibility::Public | Visibility::Protected) {
                    continue;
                }
                let func = FunctionLoc::of_member(self.db, self.file_id, loc.clone(), index);
                let mut refs = RefSet::default();
                refs.add_this(RefVal::direct(Some(class_id)));
                self.enter_body(BodyEntry {
                    func,
                    class: class_id,
                    is_constructor: true,
                    is_initializer: false,
                    refs,
                    pushed_call_stack: false,
                    pushed_active: false,
                    return_mode: ReturnMode::Discard,
                });
                self.run_worklist();
            }
        }
        self.target_class = None;
    }

    /// Push a new [`CallFrame`] onto `self.frames` and schedule its body (and
    /// implicit `super()` initializers, when applicable) on `self.steps`.
    pub(super) fn enter_body(&mut self, entry: BodyEntry<'db>) {
        let bwsm = vlie_hir_queries::function_body(self.db, entry.func);
        let inference = vlie_inference_bodies::inference(self.db, entry.func);
        let root_expr = bwsm.body.body_expr;
        let run_implicit_inits = entry.is_constructor
            && root_expr.is_some()
            && !self.has_explicit_ctor_invocation(entry.func, &bwsm);
        let implicit_site = root_expr
            .and_then(|root| bwsm.source_map.expr_source(root)?.as_ref())
            .map(|ptr| ptr.file_range(vlie_hir_queries::body_base_offset(self.db, entry.func)))
            .unwrap_or_default();
        let initial_this = if run_implicit_inits {
            entry.refs.this_refs.clone()
        } else {
            Vec::new()
        };
        let suppressible = entry.is_initializer
            || (entry.is_constructor && Some(entry.class) == self.target_class);
        let class = entry.class;

        self.frames.push(CallFrame {
            func: entry.func,
            bwsm,
            inference,
            class,
            is_constructor: entry.is_constructor,
            is_initializer: entry.is_initializer,
            ran_initializers: run_implicit_inits,
            refs: entry.refs,
            values: Vec::new(),
            pushed_call_stack: entry.pushed_call_stack,
            pushed_active: entry.pushed_active,
            return_mode: entry.return_mode,
        });
        self.steps.push(Step::ExitBody);
        if let Some(root) = root_expr {
            self.steps.push(Step::Discard);
            self.steps.push(Step::Expr(root));
        }
        if run_implicit_inits {
            self.enqueue_initializers_for_type(class, &initial_this, implicit_site, suppressible);
        }
    }

    fn run_worklist(&mut self) {
        while let Some(step) = self.steps.pop() {
            self.execute_step(step);
        }
        self.frames.clear();
        self.call_stack.clear();
        self.active.clear();
    }

    fn execute_step(&mut self, step: Step<'db>) {
        match step {
            Step::Expr(id) => self.step_expr(id),
            Step::Stmt(stmt) => self.step_stmt(stmt),
            Step::PushEmpty => {
                if let Some(frame) = self.frames.last_mut() {
                    frame.push_val(Vec::new());
                }
            }
            Step::Discard => {
                if let Some(frame) = self.frames.last_mut() {
                    let _ = frame.pop_val();
                }
            }
            Step::BindLocal(binding) => {
                if let Some(frame) = self.frames.last_mut() {
                    let val = frame.pop_val();
                    frame.refs.add_var(binding, val);
                }
            }
            Step::FinishAssign(target) => self.finish_assign(target),
            Step::FinishIf {
                has_else,
                is_ternary,
            } => self.finish_if(has_else, is_ternary),
            Step::LoopEnd { kind, before } => self.finish_loop(kind, before),
            Step::MatchArmEnd { is_expression } => self.finish_match_arm(is_expression),
            Step::FinishMatch { outer_yields } => {
                if let Some(frame) = self.frames.last_mut() {
                    frame.refs.yield_refs = outer_yields;
                }
            }
            Step::FinishYield => {
                if let Some(frame) = self.frames.last_mut() {
                    let val = frame.pop_val();
                    frame.refs.add_yields(val);
                    frame.push_val(Vec::new());
                }
            }
            Step::FinishReturn => {
                if let Some(frame) = self.frames.last_mut() {
                    let val = frame.pop_val();
                    frame.refs.add_returns(val);
                    frame.push_val(Vec::new());
                }
            }
            Step::FinishThrow(id) => self.finish_throw(id),
            Step::FinishArrayInit { count } => self.finish_array_init(count),
            Step::FinishIndex(id) => self.finish_index(id),
            Step::FinishForEach { id, source, op } => self.finish_for_each(id, source, op),
            Step::FinishDeferred(state) => self.finish_deferred(*state),
            Step::FinishMethodRef { id, has_receiver } => self.finish_method_ref(id, has_receiver),
            Step::FinishCall {
                id,
                has_receiver,
                arg_count,
            } => self.finish_call(id, has_receiver, arg_count),
            Step::FinishNew {
                id,
                has_outer,
                arg_count,
            } => self.finish_new(id, has_outer, arg_count),
            Step::FinishNewAnonymous {
                id,
                anonymous_type_id,
                has_outer,
                arg_count,
            } => self.finish_new_anonymous(id, anonymous_type_id, has_outer, arg_count),
            Step::RunInitializer(task) => self.run_initializer_task(*task),
            Step::ExitBody => self.exit_body(),
        }
    }

    fn step_stmt(&mut self, stmt: StmtId<'db>) {
        let Some(frame) = self.frames.last() else {
            return;
        };
        let body = &frame.bwsm.body;
        match &body.stmts[stmt] {
            Stmt::Let {
                pat,
                initializer,
                delegate,
                ..
            } => {
                if let Some(del) = *delegate {
                    self.steps.push(Step::Discard);
                    self.steps.push(Step::Expr(del));
                }
                if let Some(init) = *initializer {
                    if let Pat::Bind { binding, .. } = body.pats[*pat] {
                        self.steps.push(Step::BindLocal(binding));
                    } else {
                        self.steps.push(Step::Discard);
                    }
                    self.steps.push(Step::Expr(init));
                }
            }
            Stmt::Expr(expr) => {
                self.steps.push(Step::Discard);
                self.steps.push(Step::Expr(*expr));
            }
        }
    }

    fn step_expr(&mut self, id: ExprId<'db>) {
        let Some(frame) = self.frames.last() else {
            return;
        };
        let bwsm = Arc::clone(&frame.bwsm);
        let body = &bwsm.body;
        match &body.exprs[id] {
            Expr::LocalRef(_) | Expr::Path(_) => {
                let val = frame
                    .local(id)
                    .map(|b| frame.refs.get_var(b))
                    .unwrap_or_default();
                if let Some(f) = self.frames.last_mut() {
                    f.push_val(val);
                }
            }
            Expr::This { qualifier } => {
                let val = self.eval_this(frame, qualifier.as_deref());
                if let Some(f) = self.frames.last_mut() {
                    f.push_val(val);
                }
            }
            Expr::Super { qualifier, .. } => {
                let val = self.eval_super(frame, id, qualifier.as_deref());
                if let Some(f) = self.frames.last_mut() {
                    f.push_val(val);
                }
            }
            Expr::Assign { target, value } => {
                self.steps.push(Step::FinishAssign(*target));
                self.steps.push(Step::Expr(*value));
                self.steps.push(Step::Discard);
                self.steps.push(Step::Expr(*target));
            }
            Expr::Cast { expr, .. } | Expr::Annotated { expr, .. } => {
                self.steps.push(Step::Expr(*expr));
            }
            Expr::Block { .. }
            | Expr::If { .. }
            | Expr::Loop { .. }
            | Expr::Match { .. }
            | Expr::Yield { .. }
            | Expr::Return { .. }
            | Expr::Throw(_) => self.step_control_expr(&bwsm, id),
            Expr::ArrayInit { .. }
            | Expr::ArrayNew { .. }
            | Expr::Index { .. }
            | Expr::ForEach { .. } => self.step_array_expr(&bwsm, id),
            Expr::Lambda { .. }
            | Expr::MethodRef { .. }
            | Expr::Call { .. }
            | Expr::New { .. }
            | Expr::NewAnonymous { .. } => self.step_call_expr(&bwsm, id),
            _ => self.step_generic_children(&bwsm, id),
        }
    }

    fn step_call_expr(&mut self, bwsm: &vlie_hir_queries::BodyWithSourceMap<'db>, id: ExprId<'db>) {
        match &bwsm.body.exprs[id] {
            Expr::Lambda {
                body: lambda_body, ..
            } => {
                let Some(frame) = self.frames.last_mut() else {
                    return;
                };
                let state = DeferredState {
                    prev_warnings: self.warnings.len(),
                    prev_refs: frame.refs.clone(),
                };
                frame.refs.return_refs.clear();
                self.steps.push(Step::FinishDeferred(Box::new(state)));
                self.steps.push(Step::Expr(*lambda_body));
            }
            Expr::MethodRef { receiver, .. } => {
                self.steps.push(Step::FinishMethodRef {
                    id,
                    has_receiver: receiver.is_some(),
                });
                if let Some(r) = *receiver {
                    self.steps.push(Step::Expr(r));
                }
            }
            Expr::Call {
                receiver,
                args,
                outer,
                ..
            } => {
                self.steps.push(Step::FinishCall {
                    id,
                    has_receiver: receiver.is_some(),
                    arg_count: args.len(),
                });
                for &a in args.iter().rev() {
                    self.steps.push(Step::Expr(a));
                }
                if let Some(r) = *receiver {
                    self.steps.push(Step::Expr(r));
                }
                if let Some(o) = *outer {
                    self.steps.push(Step::Expr(o));
                }
            }
            Expr::New { args, outer, .. } => {
                self.steps.push(Step::FinishNew {
                    id,
                    has_outer: outer.is_some(),
                    arg_count: args.len(),
                });
                for &a in args.iter().rev() {
                    self.steps.push(Step::Expr(a));
                }
                if let Some(o) = *outer {
                    self.steps.push(Step::Expr(o));
                }
            }
            Expr::NewAnonymous {
                args,
                anonymous_type_id,
                outer,
                ..
            } => {
                self.steps.push(Step::FinishNewAnonymous {
                    id,
                    anonymous_type_id: *anonymous_type_id,
                    has_outer: outer.is_some(),
                    arg_count: args.len(),
                });
                for &a in args.iter().rev() {
                    self.steps.push(Step::Expr(a));
                }
                if let Some(o) = *outer {
                    self.steps.push(Step::Expr(o));
                }
            }
            _ => {}
        }
    }

    fn step_generic_children(
        &mut self,
        bwsm: &vlie_hir_queries::BodyWithSourceMap<'db>,
        id: ExprId<'db>,
    ) {
        self.steps.push(Step::PushEmpty);
        let mut children = Vec::new();
        vlie_hir_queries::each_child(&bwsm.body, HirNode::Expr(id), |c| children.push(c));
        for child in children.into_iter().rev() {
            match child {
                HirNode::Expr(c) => {
                    self.steps.push(Step::Discard);
                    self.steps.push(Step::Expr(c));
                }
                HirNode::Stmt(s) => self.steps.push(Step::Stmt(s)),
            }
        }
    }

    fn finish_assign(&mut self, target: ExprId<'db>) {
        let Some(frame) = self.frames.last_mut() else {
            return;
        };
        let val_refs = frame.pop_val();
        if let Some(binding) = frame.local(target) {
            frame.refs.add_var(binding, val_refs);
        }
        // Match javac's `visitAssign`: `replaceExprs` consumes the expression
        // value into the `VarRef`, leaving no `ExprRef`.
        frame.push_val(Vec::new());
    }

    fn eval_this(&self, frame: &CallFrame<'db>, qualifier: Option<&str>) -> Vec<RefVal<'db>> {
        let Some(q) = qualifier else {
            return frame.refs.this_refs.clone();
        };
        let simple = q.rsplit('.').next().unwrap_or(q);
        if self.type_simple_name(frame.class).as_deref() == Some(simple) {
            return frame.refs.this_refs.clone();
        }
        if let Some(outer) = self.enclosing_class(frame.class)
            && self.type_simple_name(outer).as_deref() == Some(simple)
        {
            return frame.refs.peel_outer(outer);
        }
        Vec::new()
    }

    /// Match javac's `ThisEscapeAnalyzer`: unqualified `super`, interface-
    /// qualified `I.super`, and self-qualified `C.super` track the current
    /// `this`, while enclosing `Outer.super` inside an inner class does not
    /// (`isExplicitOuterThisReference` matches `names._this` only).
    fn eval_super(
        &self,
        frame: &CallFrame<'db>,
        id: ExprId<'db>,
        qualifier: Option<&str>,
    ) -> Vec<RefVal<'db>> {
        let Some(q) = qualifier else {
            return frame.refs.this_refs.clone();
        };
        let simple = q.rsplit('.').next().unwrap_or(q);
        let is_interface =
            expr_class_type(self.db, &frame.inference, id).is_some_and(|ty| self.is_interface(ty));
        if is_interface || self.type_simple_name(frame.class).as_deref() == Some(simple) {
            return frame.refs.this_refs.clone();
        }
        Vec::new()
    }
}
