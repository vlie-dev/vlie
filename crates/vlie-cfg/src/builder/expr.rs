// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smallvec::SmallVec;
use vlie_hir::{
    BinaryOp, BindingId, ClassRefTarget, Expr, ExprId, Pat, PatId, SafeSelector, Stmt, StmtId,
};

use super::{CfgBuilder, Jump, Task};
use crate::{BasicBlockId, CfgOp};

impl<'a, 'db> CfgBuilder<'a, 'db> {
    /// Record that `expr` is evaluated from `current`.
    pub(super) fn record_block(&mut self, expr: ExprId<'db>, current: BasicBlockId<'db>) {
        match self.expr_block_map.entry(expr) {
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(current);
            }
            std::collections::hash_map::Entry::Occupied(_) => {
                self.expr_copy_blocks.entry(expr).or_default().push(current);
            }
        }
    }

    /// Schedule the arguments of the call `expr` and then the call.
    fn schedule_call(&mut self, expr: ExprId<'db>, args: &'a [ExprId<'db>]) {
        self.tasks.push(Task::Emit(CfgOp::Expr(expr)));
        self.schedule_exprs(args);
    }

    /// A typed value with no normal exit takes the same exceptional path as
    /// a throw, including the dead continuation used by assignment analysis.
    fn schedule_typed_exit(&mut self, expr: ExprId<'db>) {
        if self.kotlin.as_ref().is_some_and(|flow| flow.dead_normal_exits.contains(&expr)) {
            self.tasks.push(Task::Jump(Jump::Throw));
        }
    }

    /// Lower the selector of a safe call on `receiver`, which the null test
    /// has evaluated: everything the selector evaluates except `receiver`.
    pub(super) fn lower_selector(
        &mut self,
        receiver: ExprId<'db>,
        selector: ExprId<'db>,
        current: BasicBlockId<'db>,
    ) {
        let Some(shape) = self.body.safe_selector(receiver, selector) else {
            self.lower_expr(selector, current);
            return;
        };
        self.record_block(selector, current);
        self.schedule_typed_exit(selector);
        match shape {
            SafeSelector::Property => self.emit(current, CfgOp::Expr(selector)),
            SafeSelector::Method { args } => self.schedule_call(selector, args),
            SafeSelector::Invoke {
                function,
                receiver: passed,
                args,
            } => {
                self.schedule_call(selector, args);
                self.tasks.push(Task::Evaluated(passed));
                self.tasks.push(Task::Expr(function));
            }
        }
    }

    pub(super) fn lower_expr(&mut self, expr: ExprId<'db>, current: BasicBlockId<'db>) {
        self.record_block(expr, current);
        self.schedule_typed_exit(expr);

        // Arena entries outlive the worklist, so a sequence can borrow its
        // operands directly while the builder allocates blocks and edges.
        match &self.body.exprs[expr] {
            Expr::Missing
            | Expr::Literal(_)
            | Expr::This { .. }
            | Expr::Super { .. }
            | Expr::ClassLiteral(_)
            | Expr::ClassRef(ClassRefTarget::Type(_))
            | Expr::MethodRef { receiver: None, .. }
            | Expr::Foreign(_) => self.emit(current, CfgOp::Expr(expr)),
            // A method reference evaluates its receiver where it appears (JLS
            // 15.13.3). WhenIn's subject has already been evaluated.
            Expr::MethodRef {
                receiver: Some(inner),
                ..
            }
            | Expr::ClassRef(ClassRefTarget::Expr(inner))
            | Expr::FieldAccess {
                receiver: inner, ..
            }
            | Expr::Cast { expr: inner, .. }
            | Expr::NotNullAssert(inner)
            | Expr::SuspendPoint(inner)
            | Expr::Dynamic(inner)
            | Expr::Opaque { expr: inner, .. }
            | Expr::Spread(inner)
            | Expr::Annotated { expr: inner, .. }
            | Expr::UnaryOp { expr: inner, .. }
            | Expr::WhenIn {
                container: inner, ..
            }
            | Expr::ForEach { source: inner, .. } => {
                self.tasks.push(Task::Emit(CfgOp::Expr(expr)));
                self.tasks.push(Task::Expr(*inner));
            }
            Expr::LocalRef(_) | Expr::Path(_) => {
                let op = self
                    .local_of(expr)
                    .map_or(CfgOp::Expr(expr), |b| CfgOp::Read(b, expr));
                self.emit(current, op);
            }

            Expr::Call {
                receiver,
                args,
                outer,
                ..
            } => {
                self.schedule_call(expr, args);
                if let Some(binding) = self
                    .kotlin
                    .as_ref()
                    .and_then(|flow| flow.value_callees.get(&expr))
                {
                    // A selected callable value is read after its receiver and before its arguments.
                    self.tasks.push(Task::Emit(CfgOp::Read(*binding, expr)));
                }
                if let Some(receiver) = receiver {
                    self.tasks.push(Task::Expr(*receiver));
                }
                self.tasks.extend(outer.map(Task::Expr));
            }
            // JLS 15.9.4: evaluate the outer instance before the arguments.
            Expr::New { args, outer, .. } | Expr::NewAnonymous { args, outer, .. } => {
                self.tasks.push(Task::Emit(CfgOp::Expr(expr)));
                self.schedule_exprs(args);
                self.tasks.extend(outer.map(Task::Expr));
            }
            Expr::Index { base, index } => {
                self.tasks.push(Task::Emit(CfgOp::Expr(expr)));
                self.tasks.push(Task::Expr(*index));
                self.tasks.push(Task::Expr(*base));
            }
            Expr::TypeCheck {
                expr: inner,
                binding,
                pattern,
                ..
            } => {
                self.tasks.push(Task::TypeCheck {
                    expr,
                    binding: *binding,
                    pattern: *pattern,
                });
                self.tasks.push(Task::Expr(*inner));
            }
            Expr::StringConcat(parts)
            | Expr::ArrayInit {
                elements: parts, ..
            } => {
                self.tasks.push(Task::Emit(CfgOp::Expr(expr)));
                self.schedule_exprs(parts);
            }
            Expr::ArrayNew {
                dimensions,
                initializer,
                ..
            } => {
                self.tasks.push(Task::Emit(CfgOp::Expr(expr)));
                self.tasks.extend(initializer.map(Task::Expr));
                self.schedule_exprs(dimensions);
            }
            Expr::Synchronized { lock, body } => {
                self.tasks.push(Task::Expr(*body));
                self.tasks.push(Task::Expr(*lock));
            }
            Expr::Yield { value } => {
                self.tasks.push(Task::Yield(expr));
                self.tasks.push(Task::Expr(*value));
            }
            Expr::Lambda { body, params, .. } => self.start_lambda(expr, *body, params, current),

            // Write a local once its value is computed. A nonlocal target's
            // operands run before the right-hand side (JLS 15.26.1).
            Expr::Assign { target, value } => {
                if let Some(binding) = self.local_of(*target) {
                    let writes = self.writes_local(expr, binding);
                    if writes {
                        self.tasks.push(Task::Emit(CfgOp::Write(binding, expr)));
                    }
                    self.tasks.push(Task::Expr(*value));
                    // A call in place of the assignment reads its target.
                    if !writes {
                        self.tasks.push(Task::Expr(*target));
                    }
                } else {
                    self.tasks.push(Task::Emit(CfgOp::Store(expr)));
                    self.tasks.push(Task::Expr(*value));
                    self.tasks.push(Task::Expr(*target));
                }
            }
            Expr::CompoundAssign { target, value, .. } => {
                self.tasks.push(Task::CompoundWrite {
                    expr,
                    target: *target,
                });
                self.tasks.push(Task::Expr(*value));
                self.tasks.push(Task::Expr(*target));
            }
            Expr::PreIncrement { target }
            | Expr::PreDecrement { target }
            | Expr::PostIncrement { target }
            | Expr::PostDecrement { target } => {
                if let Some(b) = self.local_of(*target) {
                    self.emit(current, CfgOp::Read(b, *target));
                    self.emit(current, CfgOp::Write(b, expr));
                } else {
                    self.tasks.push(Task::Emit(CfgOp::Store(expr)));
                    self.tasks.push(Task::Expr(*target));
                }
            }
            Expr::BinaryOp {
                op: BinaryOp::And | BinaryOp::Or,
                ..
            } => {
                let merge = self.new_block();
                self.tasks.push(Task::SetCurrent(merge));
                // A folded condition can evaluate this expression as a value.
                // Its short circuits run here before the caller wires the taken edge.
                self.schedule_condition(current, expr, merge, merge, false);
            }
            Expr::BinaryOp { lhs, rhs, .. } => {
                self.tasks.push(Task::Emit(CfgOp::Expr(expr)));
                self.tasks.push(Task::Expr(*rhs));
                self.tasks.push(Task::Expr(*lhs));
            }
            Expr::SafeCall { receiver, call } => {
                self.tasks.push(Task::NullBranch {
                    tested: *receiver,
                    deferred: *call,
                    run_when_non_null: true,
                });
                self.tasks.push(Task::Expr(*receiver));
            }
            Expr::Elvis {
                expr: tested,
                fallback,
            } => {
                self.tasks.push(Task::NullBranch {
                    tested: *tested,
                    deferred: *fallback,
                    run_when_non_null: false,
                });
                self.tasks.push(Task::Expr(*tested));
            }

            Expr::Block { stmts, tail, label } => {
                self.schedule_block(expr, stmts, *tail, label.is_some());
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.lower_if(expr, *condition, *then_branch, *else_branch, current);
            }
            Expr::Loop { body, step, .. } => {
                self.lower_loop(expr, *body, *step, current);
            }
            Expr::Assert { condition, message } => self.lower_assert(*condition, *message, current),
            Expr::Match { scrutinee, .. } => {
                self.tasks.push(Task::Match(expr));
                self.tasks.push(Task::Expr(*scrutinee));
            }
            Expr::Try {
                body,
                catches,
                finally,
                resource,
            } => {
                self.lower_try(*body, catches, *finally, resource.is_some(), current);
            }

            Expr::Return { value, .. } => {
                let jump = self.return_jump(expr);
                self.schedule_jump(jump, *value);
            }
            Expr::Throw(operand) => self.schedule_jump(Jump::Throw, Some(*operand)),
            Expr::Break { .. } | Expr::Continue { .. }
                if self
                    .kotlin
                    .as_ref()
                    .is_some_and(|kotlin| kotlin.names_unknown_label(expr)) =>
            {
                self.schedule_jump(Jump::Nowhere, None);
            }
            Expr::Break { value, .. } => {
                let jump = self.external_jump(expr).unwrap_or_else(|| self.jump_targets.owner(expr).map_or(Jump::Nowhere, Jump::Break));
                self.schedule_jump(jump, *value);
            }
            Expr::Continue { .. } => {
                let jump = self.external_jump(expr).unwrap_or_else(|| self.jump_targets.owner(expr).map_or(Jump::Nowhere, Jump::Continue));
                self.schedule_jump(jump, None);
            }
        }
    }

    fn schedule_exprs(&mut self, exprs: &'a [ExprId<'db>]) {
        if !exprs.is_empty() {
            self.tasks.push(Task::Exprs(exprs));
        }
    }

    /// Where the `return` expression `expr` goes: a Kotlin one leaves the
    /// lambda whose graph this is, one around it, or the function around them.
    fn return_jump(&mut self, expr: ExprId<'db>) -> Jump<'db> {
        let Some(flow) = &self.kotlin else {
            return Jump::Return;
        };
        let scopes = flow.literals.iter().map(|(_, scope)| scope);
        let left = flow.source.returned_scope(expr, scopes);
        let left = left.and_then(|index| flow.literals.get(index).map(|&(literal, _)| literal));
        self.route_return(expr, left)
    }

    /// Where the Kotlin `return` expression `expr`, which returns from the
    /// lambda `left` or from the function around every lambda, goes in this
    /// graph: to its end, or on to the graph around it.
    pub(super) fn route_return(
        &mut self,
        expr: ExprId<'db>,
        left: Option<ExprId<'db>>,
    ) -> Jump<'db> {
        if self.enclosing_lambda == left {
            return Jump::Return;
        }
        self.outer_returns.push((expr, left));
        Jump::External(expr)
    }

    /// A `break` or `continue` out of the graph currently being lowered.
    fn external_jump(&self, expr: ExprId<'db>) -> Option<Jump<'db>> {
        let lambda = self.enclosing_lambda?;
        let flow = self.kotlin.as_ref()?;
        (flow.nonlocal_loop_jumps)(lambda)
            .iter()
            .any(|jump| jump.source == expr)
            .then_some(Jump::External(expr))
    }

    fn schedule_jump(&mut self, jump: Jump<'db>, value: Option<ExprId<'db>>) {
        self.tasks.push(Task::Jump(jump));
        self.tasks.extend(value.map(Task::Expr));
    }

    fn schedule_block(
        &mut self,
        expr: ExprId<'db>,
        stmts: &'a [StmtId<'db>],
        tail: Option<ExprId<'db>>,
        labeled: bool,
    ) {
        if labeled {
            let break_target = self.new_block();
            self.labeled_block_stack.push(super::LabeledBlockFrame {
                expr,
                break_target,
                finally_depth: self.finally_stack.len(),
            });
            // An unreferenced target can stay predecessor-less after divergence.
            self.tasks.push(Task::FinishLabel(break_target));
        }
        self.tasks.push(Task::Block { stmts, tail });
    }

    pub(super) fn lower_block(&mut self, stmts: &'a [StmtId<'db>], tail: Option<ExprId<'db>>) {
        if let Some((&stmt, stmts)) = stmts.split_first() {
            if !stmts.is_empty() || tail.is_some() {
                self.tasks.push(Task::Block { stmts, tail });
            }
            self.tasks.push(Task::Stmt(stmt));
            self.tasks.push(Task::EnsureBlock);
        } else if let Some(tail) = tail {
            self.tasks.push(Task::Expr(tail));
            // Allocate an unreachable block only when there is code to lower
            // after a Java divergence. Kotlin jumps supply a dead successor.
            self.tasks.push(Task::EnsureBlock);
        }
    }

    pub(super) fn lower_stmt(&mut self, stmt: StmtId<'db>) {
        match self.body.stmts[stmt] {
            Stmt::Expr(expr) => self.tasks.push(Task::Expr(expr)),
            Stmt::Let {
                pat,
                initializer,
                delegate,
                ..
            } => {
                // A delegated local receives its value after the delegate runs.
                let value = initializer.or(delegate);
                let loop_variable = initializer.is_some_and(|i| self.is_for_each_step(i));
                self.tasks.push(Task::Declare {
                    pat,
                    value,
                    loop_variable,
                });
                self.tasks.extend(value.map(Task::Expr));
            }
        }
    }

    pub(super) fn finish_declaration(
        &mut self,
        pat: PatId<'db>,
        value: Option<ExprId<'db>>,
        loop_variable: bool,
    ) {
        let Some(block) = self.current else {
            return;
        };
        for binding in self.pat_bindings(pat) {
            if loop_variable {
                // The loop assigns an enhanced for variable. A `final` one
                // is blank at its declaration (JLS 14.14.2, 16).
                self.emit(block, CfgOp::Declare(binding));
                if let Some(v) = value {
                    self.emit(block, CfgOp::Write(binding, v));
                }
            } else {
                self.declare(block, binding, value);
            }
        }
    }

    pub(super) fn finish_type_check(
        &mut self,
        expr: ExprId<'db>,
        binding: Option<BindingId<'db>>,
        pattern: Option<PatId<'db>>,
    ) {
        let Some(block) = self.current else {
            return;
        };
        // A type test assigns its binding and the bindings of a record pattern.
        if let Some(b) = binding {
            self.declare(block, b, Some(expr));
        }
        if let Some(pat) = pattern {
            for b in self.pat_bindings(pat) {
                self.declare(block, b, Some(expr));
            }
        }
        self.emit(block, CfgOp::Expr(expr));
    }

    /// Whether the assignment `expr`, plain or compound, writes the local
    /// `binding` it targets rather than calling an assignment operator on the
    /// value it holds.
    fn writes_local(&self, expr: ExprId<'db>, binding: BindingId<'db>) -> bool {
        self.kotlin
            .as_ref()
            .is_none_or(|flow| (flow.assignment_rebinds)(expr, binding))
    }

    pub(super) fn finish_compound_write(&mut self, expr: ExprId<'db>, target: ExprId<'db>) {
        if let Some(block) = self.current {
            if let Some(b) = self.local_of(target) {
                if self.writes_local(expr, b) {
                    self.emit(block, CfgOp::Write(b, expr));
                }
            } else {
                self.emit(block, CfgOp::Store(expr));
            }
        }
    }

    pub(super) fn finish_yield(&mut self, expr: ExprId<'db>) {
        if let Some(block) = self.current {
            self.emit(block, CfgOp::Expr(expr));
            if let Some((join, yielded)) = self.switch_join_stack.last_mut() {
                *yielded = true;
                let target = *join;
                self.set_goto(block, target);
                self.current = None;
            } else {
                self.lower_jump(Jump::Nowhere);
            }
        }
    }

    pub(super) fn lower_pattern_exprs(&mut self, mut pending: SmallVec<[PatId<'db>; 4]>) {
        while let Some(pat) = pending.pop() {
            match &self.body.pats[pat] {
                Pat::Literal(expr) => {
                    if !pending.is_empty() {
                        self.tasks.push(Task::Pattern(pending));
                    }
                    // Pattern tests continue in a fresh dead block when a
                    // Java operand diverges.
                    self.tasks.push(Task::EnsureBlock);
                    self.tasks.push(Task::Expr(*expr));
                    return;
                }
                Pat::Or(parts) | Pat::Destructure { fields: parts, .. } => {
                    pending.extend(parts.iter().rev().copied());
                }
                Pat::Bind {
                    subpat: Some(inner),
                    ..
                } => pending.push(*inner),
                _ => {}
            }
        }
    }
}
