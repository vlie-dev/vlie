// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Statement, block, loop, and exception lowering steps for [`JavaLowerDriver`].

use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_item_tree::TypeRef;
use vlie_parse_queries::ast::java::{self, HasDeclarators, HasModifierList};
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

use super::{
    BlockLowerState, DoWhileLowerState, IfLowerState, JavaLowerDriver, JavaLowerTask,
    LocalVarLowerState, WhileLowerState,
};
use crate::lower::annotations;
use crate::lower::lower_java::stmt::{
    lower_break_stmt, lower_continue_stmt, record_introductions, record_loop_introductions,
};
use crate::lower::lower_java::{
    declarator_initializer, extract_java_type_ref, introduced_when, is_java_type,
    lower_local_type_decl_expr, node_ident_range, node_ident_text, open_introduced_scopes, ptr_of,
    with_declarator_dims,
};
use crate::scopes::{IntroductionRule, ScopeKind};
use crate::{Binding, Expr, ExprId, Pat, Stmt, StmtId};

/// Each declarator opens its own lexical continuation scope. Recovery can
/// also lower a flat declaration that has no DECLARATOR child.
pub(super) fn local_declaration_scope_count(node: &SyntaxNode) -> usize {
    java::LocalVarDecl::cast(node.clone())
        .map_or(0, |decl| decl.declarators().count())
        .max(1)
}

impl<'db> JavaLowerDriver<'_, 'db> {
    pub(super) fn push_expr_or_absent(&mut self, child: Option<SyntaxNode>, owner: &SyntaxNode) {
        if let Some(c) = child {
            self.tasks.push(JavaLowerTask::Expr(c));
        } else {
            self.tasks.push(JavaLowerTask::AbsentExpr(owner.clone()));
        }
    }

    pub(super) fn step_block(
        &mut self,
        node: SyntaxNode,
        insert: Option<(SyntaxNode, StmtId<'db>)>,
    ) {
        self.ctx.push_scope(ScopeKind::Block);
        self.stmts.push(Vec::new());
        let children: Vec<SyntaxNode> = node.children().collect();
        let state = Box::new(BlockLowerState {
            node,
            children,
            index: 0,
            opened_for_locals: 0,
            insert,
        });
        self.step_block_loop(state);
    }

    pub(super) fn step_block_loop(&mut self, mut state: Box<BlockLowerState<'db>>) {
        while state.index < state.children.len() {
            let child = state.children[state.index].clone();
            state.index += 1;
            match child.kind() {
                SyntaxKind::LOCAL_VAR_DECL => {
                    state.opened_for_locals += local_declaration_scope_count(&child);
                    self.tasks.push(JavaLowerTask::BlockAfterLocalVar {
                        state,
                        child: child.clone(),
                    });
                    self.start_local_var_decl(child);
                    return;
                }
                SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL => {
                    let (expr, ann_exprs) = lower_local_type_decl_expr(self.ctx, &child);
                    let stmt = self.ctx.alloc_stmt_with_ptr(Stmt::Expr(expr), &child);
                    let buf = self
                        .stmts
                        .last_mut()
                        .expect("invariant: Block has active stmt buffer");
                    buf.push(stmt);
                    if !ann_exprs.is_empty() {
                        self.tasks
                            .push(JavaLowerTask::BlockAfterLocalVar { state, child });
                        self.push_java_ann_exprs(ann_exprs);
                        return;
                    }
                    if let Some((_, ins)) =
                        state.insert.as_ref().filter(|(after, _)| *after == child)
                    {
                        buf.push(*ins);
                    }
                }
                _ => {
                    self.tasks.push(JavaLowerTask::BlockAfterStmt {
                        state,
                        child: child.clone(),
                    });
                    self.tasks.push(JavaLowerTask::StmtOrExpr(child));
                    return;
                }
            }
        }
        for _ in 0..state.opened_for_locals {
            self.ctx.pop_scope();
        }
        let stmts = self
            .stmts
            .pop()
            .expect("invariant: Block has active stmt buffer");
        let id = self.ctx.alloc_expr_with_ptr(
            Expr::Block {
                stmts: stmts.into_boxed_slice(),
                tail: None,
                label: None,
            },
            &state.node,
        );
        self.ctx.pop_scope();
        self.exprs.push(id);
    }

    pub(super) fn step_block_after_local_var(
        &mut self,
        state: Box<BlockLowerState<'db>>,
        child: &SyntaxNode,
    ) {
        if let Some((_, ins)) = state.insert.as_ref().filter(|(after, _)| after == child) {
            self.stmts
                .last_mut()
                .expect("invariant: Block has active stmt buffer")
                .push(*ins);
        }
        self.step_block_loop(state);
    }

    pub(super) fn step_block_after_stmt(
        &mut self,
        mut state: Box<BlockLowerState<'db>>,
        child: &SyntaxNode,
    ) {
        let expr = self.pop_expr();
        let stmt = self.ctx.alloc_stmt_with_ptr(Stmt::Expr(expr), child);
        {
            let buf = self
                .stmts
                .last_mut()
                .expect("invariant: Block has active stmt buffer");
            buf.push(stmt);
        }
        state.opened_for_locals += open_introduced_scopes(self.ctx, expr);
        if let Some((_, ins)) = state.insert.as_ref().filter(|(after, _)| after == child) {
            self.stmts
                .last_mut()
                .expect("invariant: Block has active stmt buffer")
                .push(*ins);
        }
        self.step_block_loop(state);
    }

    pub(super) fn step_stmt_or_expr(&mut self, node: SyntaxNode) {
        match node.kind() {
            SyntaxKind::IF_STMT => self.start_if_stmt(node),
            SyntaxKind::FOR_STMT => self.start_for_stmt(node),
            SyntaxKind::FOR_EACH_STMT => self.start_for_each_stmt(node),
            SyntaxKind::WHILE_STMT => self.start_while_stmt(node),
            SyntaxKind::DO_WHILE_STMT => self.start_do_while_stmt(node),
            SyntaxKind::RETURN_STMT => self.start_return_stmt(node),
            SyntaxKind::THROW_STMT => self.step_throw_stmt(node),
            SyntaxKind::TRY_STMT => self.start_try_stmt(node),
            SyntaxKind::BREAK_STMT => {
                let id = lower_break_stmt(self.ctx, &node);
                self.exprs.push(id);
            }
            SyntaxKind::CONTINUE_STMT => {
                let id = lower_continue_stmt(self.ctx, &node);
                self.exprs.push(id);
            }
            SyntaxKind::ASSERT_STMT => self.start_assert_stmt(&node),
            SyntaxKind::SYNCHRONIZED_STMT => self.start_synchronized_stmt(&node),
            SyntaxKind::LABELED_STMT => self.start_labeled_stmt(node),
            SyntaxKind::LOCAL_VAR_DECL => self.start_local_var_expr(node, false),
            SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL => {
                let (id, ann_exprs) = lower_local_type_decl_expr(self.ctx, &node);
                self.exprs.push(id);
                if !ann_exprs.is_empty() {
                    self.push_java_ann_exprs(ann_exprs);
                }
            }
            SyntaxKind::EXPR_STMT => {
                if let Some(inner) = node.children().next() {
                    self.tasks.push(JavaLowerTask::FinishExprStmt);
                    self.tasks.push(JavaLowerTask::Expr(inner));
                } else {
                    let id = self.ctx.alloc_expr_with_ptr(Expr::Missing, &node);
                    self.exprs.push(id);
                }
            }
            SyntaxKind::SWITCH_STMT => self.start_switch(&node, false),
            SyntaxKind::YIELD_STMT => self.start_yield_stmt(node),
            SyntaxKind::EMPTY_STMT => {
                let id = self.ctx.alloc_expr_with_ptr(
                    Expr::Block {
                        stmts: Box::new([]),
                        tail: None,
                        label: None,
                    },
                    &node,
                );
                self.exprs.push(id);
            }
            SyntaxKind::BLOCK => self.step_block(node, None),
            _ => self.step_expr(node),
        }
    }

    /// Lower a declaration as an expression. A switch colon group retains
    /// its declarators' scopes, while recovery elsewhere confines them to
    /// the synthetic declaration block.
    pub(super) fn start_local_var_expr(&mut self, node: SyntaxNode, retain_scopes: bool) {
        self.stmts.push(Vec::new());
        let pop_scopes = if retain_scopes {
            0
        } else {
            local_declaration_scope_count(&node)
        };
        self.tasks.push(JavaLowerTask::FinishLocalVarDeclExpr {
            node: node.clone(),
            pop_scopes,
        });
        self.start_local_var_decl(node);
    }

    pub(super) fn start_local_var_decl(&mut self, node: SyntaxNode) {
        self.ctx.push_scope(ScopeKind::Declaration);
        let ann_exprs = annotations::java_exprs_on(&node);
        if !ann_exprs.is_empty() {
            self.tasks.push(JavaLowerTask::LocalVarContinue(node));
            self.push_java_ann_exprs(ann_exprs);
            return;
        }
        self.continue_local_var_decl(node);
    }

    pub(super) fn continue_local_var_decl(&mut self, node: SyntaxNode) {
        let lv = java::LocalVarDecl::cast(node.clone());
        // A local always states its type, `var` included, so the parser reported
        // one that is absent.
        let type_ref = extract_java_type_ref(&node).or(Some(TypeRef::Error));
        let is_final = lv
            .as_ref()
            .and_then(|lv| lv.modifier_list())
            .map(|mods| {
                mods.syntax()
                    .children_with_tokens()
                    .any(|it| matches!(it, rowan::NodeOrToken::Token(t) if t.text() == "final"))
            })
            .unwrap_or(false);
        let declarators: Vec<SyntaxNode> = lv
            .as_ref()
            .map(|lv| lv.declarators().map(|d| d.syntax().clone()).collect())
            .unwrap_or_default();

        let state = Box::new(LocalVarLowerState {
            node,
            type_ref,
            is_final,
            declarators,
            index: 0,
        });
        self.step_local_var_loop(state);
    }

    pub(super) fn step_local_var_loop(&mut self, mut state: Box<LocalVarLowerState>) {
        if state.declarators.is_empty() {
            if state.index > 0 {
                return;
            }
            state.index = 1;
            let init_node = state.node.children().find(|c| {
                c.kind() != SyntaxKind::MODIFIER_LIST
                    && c.kind() != SyntaxKind::ANNOTATION
                    && !is_java_type(c.kind())
            });
            let decl = state.node.clone();
            if let Some(init) = init_node {
                self.tasks.push(JavaLowerTask::LocalVarAfterInit {
                    state,
                    decl,
                    flat: true,
                });
                self.tasks.push(JavaLowerTask::Expr(init));
            } else {
                self.finish_one_local_var(&state, &decl, None);
            }
            return;
        }

        while state.index < state.declarators.len() {
            if state.index != 0 {
                self.ctx.push_scope(ScopeKind::Declaration);
            }
            let decl = state.declarators[state.index].clone();
            state.index += 1;
            if let Some(init) = declarator_initializer(&decl) {
                self.tasks.push(JavaLowerTask::LocalVarAfterInit {
                    state,
                    decl,
                    flat: false,
                });
                self.tasks.push(JavaLowerTask::Expr(init));
                return;
            }
            self.finish_one_local_var(&state, &decl, None);
        }
    }

    pub(super) fn step_local_var_after_init(
        &mut self,
        state: Box<LocalVarLowerState>,
        decl: &SyntaxNode,
        flat: bool,
    ) {
        let init = self.pop_expr();
        self.finish_one_local_var(&state, decl, Some(init));
        if !flat {
            self.step_local_var_loop(state);
        }
    }

    fn finish_one_local_var(
        &mut self,
        state: &LocalVarLowerState,
        decl: &SyntaxNode,
        initializer: Option<ExprId<'db>>,
    ) {
        let name = node_ident_text(decl).unwrap_or_else(|| SmolStr::new_inline("_"));
        let binding = self.ctx.alloc_binding(
            Binding {
                name,
                is_mutable: !state.is_final,
                annotations: Box::new([]),
            },
            Some(ptr_of(decl)),
            node_ident_range(decl),
        );
        let pat = self.ctx.alloc_pat_with_ptr(
            Pat::Bind {
                binding,
                subpat: None,
            },
            decl,
        );
        let stmt = self.ctx.alloc_stmt_with_ptr(
            Stmt::Let {
                pat,
                type_ref: with_declarator_dims(state.type_ref.clone(), decl),
                initializer,
                delegate: None,
                is_mutable: !state.is_final,
            },
            decl,
        );
        self.stmts
            .last_mut()
            .expect("invariant: LocalVarDecl has active stmt buffer")
            .push(stmt);
    }

    pub(super) fn start_if_stmt(&mut self, node: SyntaxNode) {
        let mut children = node.children();
        let cond_node = children.next();
        let then_node = children.next();
        let else_node = children.next();
        let state = Box::new(IfLowerState {
            node,
            then_node,
            else_node,
            condition: None,
            then_branch: None,
            when_true: SmallVec::new(),
            when_false: SmallVec::new(),
            pushed: false,
        });
        if let Some(cond) = cond_node {
            self.tasks.push(JavaLowerTask::IfAfterCond(state));
            self.tasks.push(JavaLowerTask::Expr(cond));
        } else {
            let absent = self.ctx.absent_expr(&state.node);
            self.exprs.push(absent);
            self.step_if_after_cond(state);
        }
    }

    pub(super) fn step_if_after_cond(&mut self, mut state: Box<IfLowerState<'db>>) {
        let condition = self.pop_expr();
        state.condition = Some(condition);
        state.when_true = introduced_when(self.ctx, condition, true);
        state.when_false = introduced_when(self.ctx, condition, false);
        state.pushed = self.ctx.push_pattern_scope(&state.when_true);
        if let Some(then_node) = state.then_node.take() {
            self.tasks.push(JavaLowerTask::IfAfterThen(state));
            self.tasks.push(JavaLowerTask::StmtOrBlock(then_node));
        } else {
            let absent = self.ctx.absent_expr(&state.node);
            self.exprs.push(absent);
            self.step_if_after_then(state);
        }
    }

    pub(super) fn step_if_after_then(&mut self, mut state: Box<IfLowerState<'db>>) {
        let then_branch = self.pop_expr();
        self.ctx.pop_pattern_scope(state.pushed);
        state.then_branch = Some(then_branch);
        if let Some(else_node) = state.else_node.take() {
            state.pushed = self.ctx.push_pattern_scope(&state.when_false);
            self.tasks.push(JavaLowerTask::IfAfterElse(state));
            self.tasks.push(JavaLowerTask::StmtOrBlock(else_node));
        } else {
            self.finish_if(*state, None);
        }
    }

    pub(super) fn step_if_after_else(&mut self, state: IfLowerState<'db>) {
        let else_branch = self.pop_expr();
        self.ctx.pop_pattern_scope(state.pushed);
        self.finish_if(state, Some(else_branch));
    }

    fn finish_if(&mut self, state: IfLowerState<'db>, else_branch: Option<ExprId<'db>>) {
        let condition = state
            .condition
            .expect("invariant: condition set in IfAfterCond");
        let then_branch = state
            .then_branch
            .expect("invariant: then_branch set in IfAfterThen");
        let id = self.ctx.alloc_expr_with_ptr(
            Expr::If {
                condition,
                then_branch,
                else_branch,
            },
            &state.node,
        );
        let mut introduced = vec![(
            state.when_false,
            IntroductionRule::If {
                abrupt: then_branch,
                normal: else_branch,
            },
        )];
        if let Some(else_branch) = else_branch {
            introduced.push((
                state.when_true,
                IntroductionRule::If {
                    abrupt: else_branch,
                    normal: Some(then_branch),
                },
            ));
        }
        record_introductions(self.ctx, id, introduced);
        self.exprs.push(id);
    }

    fn start_while_stmt(&mut self, node: SyntaxNode) {
        let loop_label = self.ctx.pending_label.take();
        let mut children = node.children();
        let cond_node = children.next();
        let body_node = children.next();
        let state = Box::new(WhileLowerState {
            node,
            loop_label,
            body_node,
            condition: None,
            pushed: false,
        });
        if let Some(cond) = cond_node {
            self.tasks.push(JavaLowerTask::WhileAfterCond(state));
            self.tasks.push(JavaLowerTask::Expr(cond));
        } else {
            let absent = self.ctx.absent_expr(&state.node);
            self.exprs.push(absent);
            self.step_while_after_cond(state);
        }
    }

    pub(super) fn step_while_after_cond(&mut self, mut state: Box<WhileLowerState<'db>>) {
        let cond = self.pop_expr();
        state.condition = Some(cond);
        let when_true = introduced_when(self.ctx, cond, true);
        state.pushed = self.ctx.push_pattern_scope(&when_true);
        if let Some(body) = state.body_node.take() {
            self.tasks.push(JavaLowerTask::WhileAfterBody(state));
            self.tasks.push(JavaLowerTask::StmtOrBlock(body));
        } else {
            let absent = self.ctx.absent_expr(&state.node);
            self.exprs.push(absent);
            self.step_while_after_body(&state);
        }
    }

    pub(super) fn step_while_after_body(&mut self, state: &WhileLowerState<'db>) {
        let body_inner = self.pop_expr();
        self.ctx.pop_pattern_scope(state.pushed);
        let cond = state
            .condition
            .expect("invariant: condition set in WhileAfterCond");
        let if_break = self.ctx.break_unless(cond);
        let if_stmt = self.ctx.alloc_stmt(Stmt::Expr(if_break), None);
        let body_stmt = self.ctx.alloc_stmt(Stmt::Expr(body_inner), None);
        let loop_block = self.ctx.alloc_expr(
            Expr::Block {
                stmts: Box::new([if_stmt, body_stmt]),
                tail: None,
                label: None,
            },
            None,
        );
        let loop_expr = self.ctx.alloc_expr_with_ptr(
            Expr::Loop {
                body: loop_block,
                step: None,
                label: state.loop_label,
            },
            &state.node,
        );
        record_loop_introductions(self.ctx, loop_expr, loop_expr, Some(cond));
        self.exprs.push(loop_expr);
    }

    fn start_do_while_stmt(&mut self, node: SyntaxNode) {
        let loop_label = self.ctx.pending_label.take();
        let mut children = node.children();
        let body_node = children.next();
        let cond_node = children.next();
        let state = Box::new(DoWhileLowerState {
            node,
            loop_label,
            cond_node,
            body_inner: None,
        });
        if let Some(body) = body_node {
            self.tasks.push(JavaLowerTask::DoWhileAfterBody(state));
            self.tasks.push(JavaLowerTask::StmtOrBlock(body));
        } else {
            let absent = self.ctx.absent_expr(&state.node);
            self.exprs.push(absent);
            self.step_do_while_after_body(state);
        }
    }

    pub(super) fn step_do_while_after_body(&mut self, mut state: Box<DoWhileLowerState<'db>>) {
        let body_inner = self.pop_expr();
        state.body_inner = Some(body_inner);
        if let Some(cond) = state.cond_node.take() {
            self.tasks.push(JavaLowerTask::DoWhileAfterCond(state));
            self.tasks.push(JavaLowerTask::Expr(cond));
        } else {
            let absent = self.ctx.absent_expr(&state.node);
            self.exprs.push(absent);
            self.step_do_while_after_cond(&state);
        }
    }

    pub(super) fn step_do_while_after_cond(&mut self, state: &DoWhileLowerState<'db>) {
        let cond = self.pop_expr();
        let body_inner = state
            .body_inner
            .expect("invariant: body_inner set in DoWhileAfterBody");
        let test = self.ctx.break_unless(cond);
        let loop_expr = self.ctx.alloc_expr_with_ptr(
            Expr::Loop {
                body: body_inner,
                step: Some(test),
                label: state.loop_label,
            },
            &state.node,
        );
        record_loop_introductions(self.ctx, loop_expr, loop_expr, Some(cond));
        self.exprs.push(loop_expr);
    }
}
