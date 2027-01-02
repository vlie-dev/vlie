// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `for`, `for-each`, jump, `assert`, `synchronized`, `labeled`, and `yield`
//! statement lowering steps for [`JavaLowerDriver`].

use smol_str::SmolStr;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use super::stmt::local_declaration_scope_count;
use super::{ForEachLowerState, ForLowerState, JavaLowerDriver, JavaLowerTask};
use crate::lower::annotations;
use crate::lower::lower_java::stmt::record_loop_introductions;
use crate::lower::lower_java::{
    introduced_when, is_java_type, node_ident_range, node_ident_text, ptr_of,
};
use crate::scopes::ScopeKind;
use crate::{Binding, Expr, ExprId, ForEachOp, LabelId, Pat, Stmt, StmtId};

impl<'db> JavaLowerDriver<'_, 'db> {
    pub(super) fn start_for_stmt(&mut self, node: SyntaxNode) {
        let loop_label = self.ctx.pending_label.take();
        let mut init_nodes: Vec<SyntaxNode> = Vec::new();
        let mut cond_node: Option<SyntaxNode> = None;
        let mut update_nodes: Vec<SyntaxNode> = Vec::new();
        let mut body_node: Option<SyntaxNode> = None;
        let mut semicolons_seen: u8 = 0;
        let mut after_rparen = false;

        for item in node.children_with_tokens() {
            match item {
                rowan::NodeOrToken::Token(t) => match t.kind() {
                    SyntaxKind::SEMICOLON if !after_rparen => {
                        semicolons_seen = semicolons_seen.saturating_add(1);
                    }
                    SyntaxKind::R_PAREN => {
                        after_rparen = true;
                    }
                    _ => {}
                },
                rowan::NodeOrToken::Node(n) => {
                    if after_rparen {
                        if body_node.is_none() {
                            body_node = Some(n);
                        }
                    } else {
                        match semicolons_seen {
                            0 => init_nodes.push(n),
                            1 => {
                                if cond_node.is_none() {
                                    cond_node = Some(n);
                                }
                            }
                            2 => update_nodes.push(n),
                            _ => {}
                        }
                    }
                }
            }
        }

        if body_node.is_none()
            && init_nodes.is_empty()
            && cond_node.is_none()
            && update_nodes.is_empty()
        {
            let id = self.ctx.alloc_expr_with_ptr(Expr::Missing, &node);
            self.exprs.push(id);
            return;
        }

        self.ctx.push_scope(ScopeKind::For);
        self.stmts.push(Vec::new()); // init_stmts
        let state = Box::new(ForLowerState {
            node,
            loop_label,
            init_nodes,
            init_index: 0,
            opened_for_locals: 0,
            cond_node,
            condition: None,
            update_nodes,
            update_index: 0,
            body_node,
            pushed: false,
        });
        self.step_for_init(state);
    }

    pub(super) fn step_for_init(&mut self, mut state: Box<ForLowerState<'db>>) {
        if state.init_index < state.init_nodes.len() {
            let init = state.init_nodes[state.init_index].clone();
            state.init_index += 1;
            if init.kind() == SyntaxKind::LOCAL_VAR_DECL {
                state.opened_for_locals += local_declaration_scope_count(&init);
                self.tasks.push(JavaLowerTask::ForInitStep(state));
                self.start_local_var_decl(init);
                return;
            }
            self.tasks.push(JavaLowerTask::ForInitAfterExpr {
                state,
                init_node: init.clone(),
            });
            self.tasks.push(JavaLowerTask::Expr(init));
            return;
        }
        if let Some(cond) = state.cond_node.take() {
            self.tasks.push(JavaLowerTask::ForAfterCond(state));
            self.tasks.push(JavaLowerTask::Expr(cond));
        } else {
            self.enter_for_updates(state, None);
        }
    }

    pub(super) fn step_for_init_after_expr(
        &mut self,
        state: Box<ForLowerState<'db>>,
        init_node: &SyntaxNode,
    ) {
        let expr = self.pop_expr();
        self.ctx.statement_exprs.push(expr);
        let stmt = self
            .ctx
            .alloc_stmt(Stmt::Expr(expr), Some(ptr_of(init_node)));
        self.stmts
            .last_mut()
            .expect("invariant: For has init_stmts buffer")
            .push(stmt);
        self.step_for_init(state);
    }

    pub(super) fn step_for_after_cond(&mut self, state: Box<ForLowerState<'db>>) {
        let cond = self.pop_expr();
        self.enter_for_updates(state, Some(cond));
    }

    fn enter_for_updates(
        &mut self,
        mut state: Box<ForLowerState<'db>>,
        condition: Option<ExprId<'db>>,
    ) {
        state.condition = condition;
        let when_true = condition
            .map(|c| introduced_when(self.ctx, c, true))
            .unwrap_or_default();
        state.pushed = self.ctx.push_pattern_scope(&when_true);
        self.stmts.push(Vec::new()); // update_stmts
        self.step_for_update(state);
    }

    pub(super) fn step_for_update(&mut self, mut state: Box<ForLowerState<'db>>) {
        if state.update_index < state.update_nodes.len() {
            let u = state.update_nodes[state.update_index].clone();
            state.update_index += 1;
            self.tasks.push(JavaLowerTask::ForUpdateAfterExpr {
                state,
                update_node: u.clone(),
            });
            self.tasks.push(JavaLowerTask::Expr(u));
            return;
        }
        if let Some(body) = state.body_node.take() {
            self.tasks.push(JavaLowerTask::ForAfterBody(state));
            self.tasks.push(JavaLowerTask::StmtOrBlock(body));
        } else {
            let absent = self.ctx.alloc_expr(Expr::Missing, None);
            self.exprs.push(absent);
            self.step_for_after_body(&state);
        }
    }

    pub(super) fn step_for_update_after_expr(
        &mut self,
        state: Box<ForLowerState<'db>>,
        update_node: &SyntaxNode,
    ) {
        let expr = self.pop_expr();
        self.ctx.for_update_exprs.push(expr);
        self.ctx.statement_exprs.push(expr);
        let stmt = self
            .ctx
            .alloc_stmt(Stmt::Expr(expr), Some(ptr_of(update_node)));
        self.stmts
            .last_mut()
            .expect("invariant: For has update_stmts buffer")
            .push(stmt);
        self.step_for_update(state);
    }

    pub(super) fn step_for_after_body(&mut self, state: &ForLowerState<'db>) {
        let body_inner = self.pop_expr();
        self.ctx.pop_pattern_scope(state.pushed);
        let update_stmts = self
            .stmts
            .pop()
            .expect("invariant: For has update_stmts buffer");
        let mut init_stmts = self
            .stmts
            .pop()
            .expect("invariant: For has init_stmts buffer");

        let mut loop_stmts: Vec<StmtId<'db>> = Vec::new();
        if let Some(cond) = state.condition {
            let if_break = self.ctx.break_unless(cond);
            loop_stmts.push(self.ctx.alloc_stmt(Stmt::Expr(if_break), None));
        }
        loop_stmts.push(self.ctx.alloc_stmt(Stmt::Expr(body_inner), None));
        let loop_body = self.ctx.alloc_expr(
            Expr::Block {
                stmts: loop_stmts.into_boxed_slice(),
                tail: None,
                label: None,
            },
            None,
        );
        let step = (!update_stmts.is_empty()).then(|| {
            self.ctx.alloc_expr(
                Expr::Block {
                    stmts: update_stmts.into_boxed_slice(),
                    tail: None,
                    label: None,
                },
                None,
            )
        });
        let loop_expr = self.ctx.alloc_expr_with_ptr(
            Expr::Loop {
                body: loop_body,
                step,
                label: state.loop_label,
            },
            &state.node,
        );
        init_stmts.push(self.ctx.alloc_stmt(Stmt::Expr(loop_expr), None));
        let result = self.ctx.alloc_expr_with_ptr(
            Expr::Block {
                stmts: init_stmts.into_boxed_slice(),
                tail: None,
                label: None,
            },
            &state.node,
        );
        for _ in 0..state.opened_for_locals {
            self.ctx.pop_scope();
        }
        self.ctx.pop_scope();
        record_loop_introductions(self.ctx, result, loop_expr, state.condition);
        self.exprs.push(result);
    }

    pub(super) fn start_for_each_stmt(&mut self, node: SyntaxNode) {
        let loop_label = self.ctx.pending_label.take();
        let ann_exprs = annotations::java_exprs_on(&node);
        let name_node = node.children().find(|c| c.kind() == SyntaxKind::NAME);
        let var_name: SmolStr = name_node
            .as_ref()
            .and_then(|name_node| {
                name_node
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)
                    .map(|t| SmolStr::new(t.text()))
            })
            .unwrap_or_else(|| SmolStr::new_inline("_"));

        let mut after_colon = false;
        let mut nodes_after_colon: Vec<SyntaxNode> = Vec::new();
        for item in node.children_with_tokens() {
            match item {
                rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::COLON => {
                    after_colon = true;
                }
                rowan::NodeOrToken::Node(n) if after_colon => {
                    nodes_after_colon.push(n);
                }
                _ => {}
            }
        }
        let mut post_colon = nodes_after_colon.into_iter();
        let iterable_node = post_colon.next();
        let body_node = post_colon.next();

        let state = Box::new(ForEachLowerState {
            node,
            loop_label,
            name_node,
            var_name,
            iterable_node: iterable_node.clone(),
            iterable_expr: None,
            body_node,
            binding_pat: None,
        });
        if let Some(iterable) = iterable_node {
            self.tasks.push(JavaLowerTask::ForEachAfterIterable(state));
            self.tasks.push(JavaLowerTask::Expr(iterable));
            if !ann_exprs.is_empty() {
                self.push_java_ann_exprs(ann_exprs);
            }
        } else if !ann_exprs.is_empty() {
            self.tasks.push(JavaLowerTask::ForEachContinue(state));
            self.push_java_ann_exprs(ann_exprs);
        } else {
            self.enter_for_each_body(state, None);
        }
    }

    pub(super) fn step_for_each_after_iterable(&mut self, state: Box<ForEachLowerState<'db>>) {
        let iterable = self.pop_expr();
        self.enter_for_each_body(state, Some(iterable));
    }

    pub(super) fn enter_for_each_body(
        &mut self,
        mut state: Box<ForEachLowerState<'db>>,
        iterable_expr: Option<ExprId<'db>>,
    ) {
        state.iterable_expr = iterable_expr;
        self.ctx.push_scope(ScopeKind::For);
        let is_final = state
            .node
            .children()
            .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
            .flat_map(|ml| ml.children_with_tokens())
            .any(|e| e.kind() == SyntaxKind::FINAL_KW);
        let binding = self.ctx.alloc_binding(
            Binding {
                name: state.var_name.clone(),
                is_mutable: !is_final,
                annotations: Box::new([]),
            },
            None,
            state.name_node.as_ref().and_then(node_ident_range),
        );
        let binding_pat = self.ctx.alloc_pat(
            Pat::Bind {
                binding,
                subpat: None,
            },
            None,
        );
        state.binding_pat = Some(binding_pat);
        if let Some(body) = state.body_node.take() {
            self.tasks.push(JavaLowerTask::ForEachAfterBody(state));
            self.tasks.push(JavaLowerTask::StmtOrBlock(body));
        } else {
            let absent = self.ctx.absent_expr(&state.node);
            self.exprs.push(absent);
            self.step_for_each_after_body(&state);
        }
    }

    pub(super) fn step_for_each_after_body(&mut self, state: &ForEachLowerState<'db>) {
        let body_expr = self.pop_expr();
        let binding_pat = state
            .binding_pat
            .expect("invariant: binding_pat set in enter_for_each_body");
        let is_mutable = match self.ctx.pats[binding_pat] {
            Pat::Bind { binding, .. } => self.ctx.bindings[binding].is_mutable,
            _ => false,
        };
        let start = if let Some(source) = state.iterable_expr {
            self.ctx.alloc_expr(
                Expr::ForEach {
                    source,
                    op: ForEachOp::Start,
                },
                None,
            )
        } else {
            self.ctx.alloc_expr_with_ptr(Expr::Missing, &state.node)
        };
        let iter_binding = self.ctx.alloc_synthetic_binding(Binding {
            name: SmolStr::new_inline("$iter"),
            is_mutable: false,
            annotations: Box::new([]),
        });
        let iter_ref = self.ctx.alloc_expr(Expr::LocalRef(iter_binding), None);
        let has_next = self.ctx.alloc_expr(
            Expr::ForEach {
                source: iter_ref,
                op: ForEachOp::HasNext,
            },
            None,
        );
        let if_break = self.ctx.break_unless(has_next);
        let if_break_stmt = self.ctx.alloc_stmt(Stmt::Expr(if_break), None);

        let next = Expr::ForEach {
            source: iter_ref,
            op: ForEachOp::Next,
        };
        let next = match state.iterable_node.as_ref() {
            Some(node) => self.ctx.alloc_expr_reported_at(next, node),
            None => self.ctx.alloc_expr(next, None),
        };
        let name_end = state.name_node.as_ref().map(|n| n.text_range().end());
        let after_name = state
            .node
            .children_with_tokens()
            .skip_while(|part| !name_end.is_some_and(|end| part.text_range().start() >= end))
            .take_while(|part| part.kind() != SyntaxKind::COLON)
            .flat_map(|part| match part {
                rowan::NodeOrToken::Node(node) if node.kind() == SyntaxKind::DIMENSIONS => {
                    node.children_with_tokens().collect()
                }
                part => vec![part],
            });
        let extra_dims = vlie_item_tree::java_dimensions(after_name);
        let declared_type = state
            .node
            .children()
            .find(|c| is_java_type(c.kind()))
            .map(|t| vlie_item_tree::java_type_ref(&t))
            .map(|t| vlie_item_tree::java_array_of(t, &extra_dims));
        let let_stmt = self.ctx.alloc_stmt(
            Stmt::Let {
                pat: binding_pat,
                type_ref: declared_type,
                initializer: Some(next),
                delegate: None,
                is_mutable,
            },
            None,
        );
        let body_stmt = self.ctx.alloc_stmt(Stmt::Expr(body_expr), None);
        let inner_block = self.ctx.alloc_expr(
            Expr::Block {
                stmts: Box::new([if_break_stmt, let_stmt, body_stmt]),
                tail: None,
                label: None,
            },
            None,
        );
        let loop_expr = self.ctx.alloc_expr(
            Expr::Loop {
                body: inner_block,
                step: None,
                label: state.loop_label,
            },
            None,
        );
        self.ctx.pop_scope();
        let iter_binding_pat = self.ctx.alloc_pat(
            Pat::Bind {
                binding: iter_binding,
                subpat: None,
            },
            None,
        );
        let iter_let_stmt = self.ctx.alloc_stmt(
            Stmt::Let {
                pat: iter_binding_pat,
                type_ref: None,
                initializer: Some(start),
                delegate: None,
                is_mutable: false,
            },
            None,
        );
        let loop_stmt = self.ctx.alloc_stmt(Stmt::Expr(loop_expr), None);
        let id = self.ctx.alloc_expr_with_ptr(
            Expr::Block {
                stmts: Box::new([iter_let_stmt, loop_stmt]),
                tail: None,
                label: None,
            },
            &state.node,
        );
        self.exprs.push(id);
    }

    pub(super) fn start_return_stmt(&mut self, node: SyntaxNode) {
        if let Some(child) = node.children().next() {
            self.tasks.push(JavaLowerTask::FinishReturn {
                node,
                has_value: true,
            });
            self.tasks.push(JavaLowerTask::Expr(child));
        } else {
            let id = self.ctx.alloc_expr_with_ptr(
                Expr::Return {
                    value: None,
                    target: None,
                },
                &node,
            );
            self.exprs.push(id);
        }
    }

    pub(super) fn step_throw_stmt(&mut self, node: SyntaxNode) {
        if let Some(child) = node.children().next() {
            self.tasks.push(JavaLowerTask::FinishThrow { node });
            self.tasks.push(JavaLowerTask::Expr(child));
        } else {
            let expr = self.ctx.absent_expr(&node);
            let id = self.ctx.alloc_expr_with_ptr(Expr::Throw(expr), &node);
            self.exprs.push(id);
        }
    }

    pub(super) fn start_assert_stmt(&mut self, node: &SyntaxNode) {
        let mut children = node.children();
        let cond = children.next();
        let msg = children.next();
        let has_msg = msg.is_some();
        self.tasks.push(JavaLowerTask::FinishAssert {
            node: node.clone(),
            has_msg,
        });
        if let Some(m) = msg {
            self.tasks.push(JavaLowerTask::Expr(m));
        }
        self.push_expr_or_absent(cond, node);
    }

    pub(super) fn start_synchronized_stmt(&mut self, node: &SyntaxNode) {
        let mut children = node.children();
        let lock = children.next();
        let body = children.next();
        self.tasks
            .push(JavaLowerTask::FinishSynchronized { node: node.clone() });
        if let Some(b) = body {
            self.tasks.push(JavaLowerTask::StmtOrBlock(b));
        } else {
            self.tasks.push(JavaLowerTask::AbsentExpr(node.clone()));
        }
        self.push_expr_or_absent(lock, node);
    }

    pub(super) fn step_finish_synchronized(&mut self, node: &SyntaxNode) {
        let body = self.pop_expr();
        let lock = self.pop_expr();
        let id = self
            .ctx
            .alloc_expr_with_ptr(Expr::Synchronized { lock, body }, node);
        if let Some(keyword) = node
            .children_with_tokens()
            .filter_map(|it| it.into_token())
            .find(|t| t.kind() == SyntaxKind::SYNCHRONIZED_KW)
        {
            self.ctx
                .source_map
                .statement_keywords
                .insert(id, keyword.text_range());
        }
        self.exprs.push(id);
    }

    pub(super) fn start_labeled_stmt(&mut self, node: SyntaxNode) {
        let label_name = node_ident_text(&node).unwrap_or_else(|| SmolStr::new_inline("__label__"));
        let label_id = self.ctx.alloc_label(label_name.clone());
        self.ctx.named_labels.push((label_name, label_id));

        let inner_node = node
            .children()
            .find(|c| !matches!(c.kind(), SyntaxKind::NAME | SyntaxKind::NAME_REF));
        let labels_a_loop = inner_node.as_ref().is_some_and(|n| {
            matches!(
                n.kind(),
                SyntaxKind::WHILE_STMT
                    | SyntaxKind::DO_WHILE_STMT
                    | SyntaxKind::FOR_STMT
                    | SyntaxKind::FOR_EACH_STMT
            )
        });
        let prev_pending = if labels_a_loop {
            self.ctx.pending_label.replace(label_id)
        } else {
            self.ctx.pending_label.take()
        };
        if let Some(inner) = inner_node {
            self.tasks.push(JavaLowerTask::FinishLabeled {
                node,
                label_id,
                prev_pending,
            });
            self.tasks.push(JavaLowerTask::StmtOrExpr(inner));
        } else {
            let absent = self.ctx.absent_expr(&node);
            self.exprs.push(absent);
            self.step_finish_labeled(&node, label_id, prev_pending);
        }
    }

    pub(super) fn step_finish_labeled(
        &mut self,
        node: &SyntaxNode,
        label_id: LabelId,
        prev_pending: Option<LabelId>,
    ) {
        let inner = self.pop_expr();
        self.ctx.pending_label = prev_pending;
        self.ctx.named_labels.pop();

        let stmt = self.ctx.alloc_stmt(Stmt::Expr(inner), None);
        let block = self.ctx.alloc_expr_with_ptr(
            Expr::Block {
                stmts: Box::new([stmt]),
                tail: None,
                label: Some(label_id),
            },
            node,
        );
        if let Some(mut introduced) = self.ctx.statement_introductions.remove(&inner) {
            for each in &mut introduced {
                each.introduction.labeled.push(block);
            }
            self.ctx.statement_introductions.insert(block, introduced);
        }
        self.exprs.push(block);
    }

    pub(super) fn start_yield_stmt(&mut self, node: SyntaxNode) {
        let value = node.children().next();
        if let Some(paren) = value
            .as_ref()
            .filter(|c| c.kind() == SyntaxKind::PAREN_EXPR)
            && vlie_salsa::resolve_target_versions(self.ctx.db, self.ctx.func.file(self.ctx.db))
                .java
                < vlie_core::JavaVersion(14)
            && !node
                .ancestors()
                .skip(1)
                .take_while(|ancestor| {
                    !matches!(
                        ancestor.kind(),
                        SyntaxKind::METHOD_DECL
                            | SyntaxKind::CONSTRUCTOR_DECL
                            | SyntaxKind::LAMBDA_EXPR
                            | SyntaxKind::CLASS_BODY
                    )
                })
                .any(|ancestor| ancestor.kind() == SyntaxKind::SWITCH_EXPR)
        {
            let arg = paren.children().next();
            self.tasks.push(JavaLowerTask::FinishYieldCall {
                node,
                paren: paren.clone(),
            });
            self.push_expr_or_absent(arg, paren);
            return;
        }
        self.tasks
            .push(JavaLowerTask::FinishYield { node: node.clone() });
        self.push_expr_or_absent(value, &node);
    }

    pub(super) fn step_finish_yield_call(&mut self, node: &SyntaxNode, paren: &SyntaxNode) {
        let argument = self.pop_expr();
        let call = self.ctx.alloc_expr_with_ptr(
            Expr::Call {
                receiver: None,
                method_name: SmolStr::new_inline("yield"),
                args: Box::new([argument]),
                arg_names: Box::new([None]),
                type_args: Box::new([]),
                outer: None,
            },
            node,
        );
        if let Some(range) = node_ident_range(node) {
            self.ctx.source_map.member_names.insert(call, range);
        }
        if let Some(open) = paren
            .children_with_tokens()
            .filter_map(|element| element.into_token())
            .find(|token| token.kind() == SyntaxKind::L_PAREN)
        {
            self.ctx
                .source_map
                .invocation_sites
                .insert(call, open.text_range());
        }
        self.ctx.statement_exprs.push(call);
        self.exprs.push(call);
    }
}
