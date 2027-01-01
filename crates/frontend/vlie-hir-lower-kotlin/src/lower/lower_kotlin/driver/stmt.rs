// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Block, declaration, control-flow, exception, jump, label, and `when`
//! lowering steps for [`KtLowerDriver`].

use smol_str::SmolStr;
use vlie_parse_queries::ast::kotlin::{KtDestructuringDecl, KtForStmt};
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

use super::{
    KtBlockState, KtDoWhileBlockTail, KtForState, KtLowerDriver, KtLowerTask, KtPropertyState,
    KtWhileState,
};
use crate::lower::annotations;
use crate::lower::lower_kotlin::kind::{is_kt_type, kt_type_after_colon, kt_type_ref};
use crate::lower::lower_kotlin::stmt::empty_block;
use crate::lower::lower_kotlin::{
    Destructured, alloc_param_binding_pat, delegate_expr_node, is_lateinit,
    lower_kt_destructuring_component, members, property_initializer_node, record_brace,
    significant_range,
};
use crate::lower::{child_node, node_ident_range, node_ident_text, ptr_of};
use crate::{Binding, BindingId, ConventionSiteKind, Expr, ExprId, Pat, Stmt, StmtId};

impl<'db> KtLowerDriver<'_, 'db> {
    pub(super) fn step_stmt_or_expr(&mut self, node: SyntaxNode) {
        match node.kind() {
            SyntaxKind::KT_FOR_STMT => self.start_for_stmt(&node),
            SyntaxKind::KT_WHILE_STMT => self.start_while_stmt(&node),
            SyntaxKind::KT_DO_WHILE_STMT => self.start_do_while_stmt(node),
            SyntaxKind::KT_ASSIGNMENT_STMT => self.start_assign_stmt(&node),
            SyntaxKind::KT_IF_EXPR => self.start_if_expr(&node),
            SyntaxKind::KT_WHEN_EXPR => self.start_when_expr(node),
            SyntaxKind::KT_TRY_EXPR => self.start_try_expr(node),
            SyntaxKind::KT_JUMP_EXPR => self.start_jump_expr(node),
            SyntaxKind::KT_LABELED_EXPR => self.start_labeled_expr(node),
            SyntaxKind::KT_BLOCK => self.start_block(node, true, None),
            _ => self.step_expr(node),
        }
    }

    pub(super) fn start_block(
        &mut self,
        node: SyntaxNode,
        wrap_expr: bool,
        do_while: Option<KtDoWhileBlockTail>,
    ) {
        self.stmts.push(Vec::new());
        let children: Vec<SyntaxNode> = node.children().collect();
        let state = Box::new(KtBlockState {
            node,
            children,
            index: 0,
            opened_for_locals: 0,
            tail: None,
            wrap_expr,
            do_while,
        });
        self.step_block_loop(state);
    }

    pub(super) fn step_block_loop(&mut self, mut state: Box<KtBlockState<'db>>) {
        while state.index < state.children.len() {
            let is_last = state.index == state.children.len() - 1;
            let child = state.children[state.index].clone();
            state.index += 1;
            if matches!(
                child.kind(),
                SyntaxKind::KT_PROPERTY_DECL
                    | SyntaxKind::KT_DESTRUCTURING_DECL
                    | SyntaxKind::KT_FUN_DECL
                    | SyntaxKind::KT_TYPEALIAS_DECL
            ) {
                let ann_args = annotations::kotlin_args_on(&child);
                if !ann_args.is_empty() {
                    self.tasks
                        .push(KtLowerTask::BlockAfterDeclAnn { state, child });
                    self.push_kotlin_ann_args(ann_args);
                    return;
                }
            }
            match child.kind() {
                SyntaxKind::KT_PROPERTY_DECL
                | SyntaxKind::KT_DESTRUCTURING_DECL
                | SyntaxKind::KT_FUN_DECL
                | SyntaxKind::KT_TYPEALIAS_DECL => {
                    state = match self.dispatch_block_decl(state, child) {
                        Some(s) => s,
                        None => return,
                    };
                }
                SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL => {
                    self.ctx.record_unlowered_capture_names(&child);
                    let ann_args = members::register_local_class(self.ctx, &child, None, None);
                    if !ann_args.is_empty() {
                        self.tasks.push(KtLowerTask::BlockStep(state));
                        self.push_kotlin_ann_args(ann_args);
                        return;
                    }
                }
                _ => {
                    self.tasks.push(KtLowerTask::BlockAfterStmt {
                        state,
                        child: child.clone(),
                        is_last,
                    });
                    self.tasks.push(KtLowerTask::StmtOrExpr(child));
                    return;
                }
            }
        }

        if let Some(tail) = state.do_while.take() {
            let cond = tail.cond_node.clone();
            let loop_node = tail.loop_node.clone();
            self.tasks.push(KtLowerTask::BlockDoWhileAfterCond {
                state,
                tail: Box::new(tail),
            });
            self.push_expr_or_absent(cond, &loop_node);
            return;
        }

        for _ in 0..state.opened_for_locals {
            self.ctx.pop_scope();
        }
        if state.wrap_expr {
            let stmts = self
                .stmts
                .pop()
                .expect("invariant: Block has active stmt buffer");
            let block = self.ctx.alloc_expr_with_ptr(
                Expr::Block {
                    stmts: stmts.into_boxed_slice(),
                    tail: state.tail,
                    label: None,
                },
                &state.node,
            );
            record_brace(self.ctx, block, &state.node);
            self.exprs.push(block);
        } else {
            self.last_tail = Some(state.tail);
        }
    }

    pub(super) fn step_block_decl(&mut self, state: Box<KtBlockState<'db>>, child: SyntaxNode) {
        if let Some(state) = self.dispatch_block_decl(state, child) {
            self.step_block_loop(state);
        }
    }

    fn dispatch_block_decl(
        &mut self,
        mut state: Box<KtBlockState<'db>>,
        child: SyntaxNode,
    ) -> Option<Box<KtBlockState<'db>>> {
        match child.kind() {
            SyntaxKind::KT_PROPERTY_DECL => {
                state.opened_for_locals += 1;
                self.tasks.push(KtLowerTask::BlockAfterProp(state));
                if child_node(&child, SyntaxKind::KT_DESTRUCTURING_DECL).is_some() {
                    self.start_property_destructuring(child);
                } else {
                    self.start_property_decl(child);
                }
                None
            }
            SyntaxKind::KT_DESTRUCTURING_DECL => {
                state.opened_for_locals += 1;
                self.tasks.push(KtLowerTask::BlockAfterProp(state));
                self.start_destructuring_decl(child);
                None
            }
            SyntaxKind::KT_FUN_DECL => {
                self.ctx.push_kotlin_declaration_scope();
                state.opened_for_locals += 1;
                let name = node_ident_text(&child).unwrap_or_else(|| SmolStr::new_inline("_"));
                let binding = self.ctx.alloc_binding(
                    Binding {
                        name,
                        is_mutable: false,
                        annotations: Box::new([]),
                    },
                    Some(ptr_of(&child)),
                    node_ident_range(&child),
                );
                self.tasks.push(KtLowerTask::BlockAfterLocalFun {
                    state,
                    node: child.clone(),
                    binding,
                });
                self.start_fun_as_lambda(child, false);
                None
            }
            SyntaxKind::KT_TYPEALIAS_DECL => {
                self.ctx.record_unlowered_capture_names(&child);
                Some(state)
            }
            _ => Some(state),
        }
    }

    pub(super) fn step_block_after_local_fun(
        &mut self,
        state: Box<KtBlockState<'db>>,
        node: &SyntaxNode,
        binding: BindingId<'db>,
    ) {
        let lambda = self.pop_expr();
        let pat = self.ctx.alloc_pat_with_ptr(
            Pat::Bind {
                binding,
                subpat: None,
            },
            node,
        );
        let stmt = self.ctx.alloc_stmt_with_ptr(
            Stmt::Let {
                pat,
                type_ref: None,
                initializer: Some(lambda),
                delegate: None,
                is_mutable: false,
            },
            node,
        );
        self.stmts
            .last_mut()
            .expect("invariant: Block has active stmt buffer")
            .push(stmt);
        self.step_block_loop(state);
    }

    pub(super) fn step_block_after_stmt(
        &mut self,
        mut state: Box<KtBlockState<'db>>,
        child: &SyntaxNode,
        is_last: bool,
    ) {
        let expr = self.pop_expr();
        if is_last {
            state.tail = Some(expr);
        } else {
            let stmt = self.ctx.alloc_stmt_with_ptr(Stmt::Expr(expr), child);
            self.stmts
                .last_mut()
                .expect("invariant: Block has active stmt buffer")
                .push(stmt);
        }
        self.step_block_loop(state);
    }

    pub(super) fn step_block_do_while_after_cond(
        &mut self,
        state: &KtBlockState<'db>,
        tail: &KtDoWhileBlockTail,
    ) {
        let cond = self.pop_expr();
        for _ in 0..state.opened_for_locals {
            self.ctx.pop_scope();
        }
        let stmts = self
            .stmts
            .pop()
            .expect("invariant: Block has active stmt buffer");
        let body_inner = self.ctx.alloc_expr_with_ptr(
            Expr::Block {
                stmts: stmts.into_boxed_slice(),
                tail: state.tail,
                label: None,
            },
            &state.node,
        );
        record_brace(self.ctx, body_inner, &state.node);
        let test = self.ctx.break_unless(cond);
        let loop_expr = self.ctx.alloc_expr_with_ptr(
            Expr::Loop {
                body: body_inner,
                step: Some(test),
                label: tail.loop_label,
            },
            &tail.loop_node,
        );
        self.exprs.push(loop_expr);
    }

    // ── Local property & destructuring declarations ───────────────────────

    pub(super) fn start_property_decl(&mut self, node: SyntaxNode) {
        let is_member = std::mem::take(&mut self.ctx.declares_members);
        let is_var = node.children_with_tokens().any(
            |it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::KT_VAR_KW),
        );
        let name = node_ident_text(&node).unwrap_or_else(|| SmolStr::new_inline("_"));
        let type_ref = child_node(&node, SyntaxKind::KT_BACKING_FIELD)
            .and_then(|field| kt_type_after_colon(&field))
            .or_else(|| kt_type_after_colon(&node));
        let init_node = property_initializer_node(&node);
        let delegate_node = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_PROPERTY_DELEGATE);
        let state = Box::new(KtPropertyState {
            node,
            is_member,
            is_var,
            name,
            type_ref,
            initializer: None,
            delegate_node,
        });
        if let Some(init) = init_node {
            self.tasks.push(KtLowerTask::PropertyAfterInit(state));
            self.tasks.push(KtLowerTask::Expr(init));
        } else {
            self.enter_property_delegate(state, None);
        }
    }

    pub(super) fn step_property_after_init(&mut self, state: Box<KtPropertyState<'db>>) {
        let init = self.pop_expr();
        self.enter_property_delegate(state, Some(init));
    }

    fn enter_property_delegate(
        &mut self,
        state: Box<KtPropertyState<'db>>,
        initializer: Option<ExprId<'db>>,
    ) {
        let mut state = state;
        state.initializer = initializer;
        if let Some(ref del) = state.delegate_node
            && let Some(expr_node) = delegate_expr_node(del)
        {
            self.tasks.push(KtLowerTask::PropertyAfterDelegate(state));
            self.tasks.push(KtLowerTask::Expr(expr_node));
            return;
        }
        self.finish_property_decl(*state, None);
    }

    pub(super) fn step_property_after_delegate(&mut self, state: KtPropertyState<'db>) {
        let delegate = self.pop_expr();
        if let Some(ref del_node) = state.delegate_node
            && let Some(by) = del_node
                .children_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .find(|token| !token.kind().is_trivia())
        {
            self.ctx.record_convention_site(
                delegate,
                by.text_range(),
                ConventionSiteKind::Delegate,
            );
        }
        self.finish_property_decl(state, Some(delegate));
    }

    fn finish_property_decl(&mut self, state: KtPropertyState<'db>, delegate: Option<ExprId<'db>>) {
        let declared = Binding {
            name: state.name,
            is_mutable: state.is_var,
            annotations: Box::new([]),
        };
        let binding = if state.is_member {
            self.ctx.alloc_synthetic_binding(declared)
        } else {
            self.ctx.push_kotlin_declaration_scope();
            let local = self.ctx.alloc_binding(
                declared,
                Some(ptr_of(&state.node)),
                node_ident_range(&state.node),
            );
            if is_lateinit(&state.node) {
                self.ctx.lateinit_locals.push(local);
            }
            local
        };
        let pat = self.ctx.alloc_pat_with_ptr(
            Pat::Bind {
                binding,
                subpat: None,
            },
            &state.node,
        );
        let stmt = self.ctx.alloc_stmt_with_ptr(
            Stmt::Let {
                pat,
                type_ref: state.type_ref,
                initializer: state.initializer,
                delegate,
                is_mutable: state.is_var,
            },
            &state.node,
        );
        self.stmts
            .last_mut()
            .expect("invariant: PropertyDecl has active stmt buffer")
            .push(stmt);
        self.last_binding = Some(binding);
    }

    pub(super) fn start_destructuring_decl(&mut self, node: SyntaxNode) {
        let is_var = node.children_with_tokens().any(
            |it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::KT_VAR_KW),
        );
        let value_node = node.children().find(|c| {
            !matches!(
                c.kind(),
                SyntaxKind::KT_MODIFIER_LIST
                    | SyntaxKind::KT_DESTRUCTURING_COMPONENT
                    | SyntaxKind::KT_ANNOTATION
                    | SyntaxKind::KT_TYPE_PARAM_LIST
                    | SyntaxKind::KT_CONTEXT_RECEIVER_LIST
            ) && !is_kt_type(c.kind())
        });
        if let Some(val) = value_node {
            self.tasks.push(KtLowerTask::DestructuringAfterValue {
                node,
                value_node: val.clone(),
                is_var,
                wrapped_in_prop: false,
            });
            self.tasks.push(KtLowerTask::Expr(val));
        } else {
            self.finish_destructuring(&node, None, is_var, false);
        }
    }

    pub(super) fn start_property_destructuring(&mut self, node: SyntaxNode) {
        let is_var = node.children_with_tokens().any(
            |it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::KT_VAR_KW),
        );
        let value_node = node.children().find(|c| {
            !matches!(
                c.kind(),
                SyntaxKind::KT_MODIFIER_LIST
                    | SyntaxKind::KT_DESTRUCTURING_DECL
                    | SyntaxKind::KT_PROPERTY_DELEGATE
                    | SyntaxKind::KT_ANNOTATION
                    | SyntaxKind::KT_TYPE_PARAM_LIST
                    | SyntaxKind::KT_CONTEXT_RECEIVER_LIST
            ) && !is_kt_type(c.kind())
        });
        if let Some(val) = value_node {
            self.tasks.push(KtLowerTask::DestructuringAfterValue {
                node,
                value_node: val.clone(),
                is_var,
                wrapped_in_prop: true,
            });
            self.tasks.push(KtLowerTask::Expr(val));
        } else {
            self.finish_destructuring(&node, None, is_var, true);
        }
    }

    pub(super) fn step_destructuring_after_value(
        &mut self,
        node: &SyntaxNode,
        value_node: SyntaxNode,
        is_var: bool,
        wrapped_in_prop: bool,
    ) {
        let initializer = self.pop_expr();
        let (binding, stmt) = self.ctx.alloc_synthetic_let("$destructured", initializer);
        self.stmts
            .last_mut()
            .expect("invariant: Destructuring has active stmt buffer")
            .push(stmt);
        let destructured = Destructured {
            binding,
            site: Some(value_node),
        };
        self.finish_destructuring(node, Some(&destructured), is_var, wrapped_in_prop);
    }

    fn finish_destructuring(
        &mut self,
        node: &SyntaxNode,
        destructured: Option<&Destructured<'db>>,
        is_var: bool,
        wrapped_in_prop: bool,
    ) {
        let target = if wrapped_in_prop {
            let Some(destr) = child_node(node, SyntaxKind::KT_DESTRUCTURING_DECL) else {
                return;
            };
            destr
        } else {
            node.clone()
        };
        self.ctx.push_kotlin_declaration_scope();
        let buf = self
            .stmts
            .last_mut()
            .expect("invariant: Destructuring has active stmt buffer");
        for (i, comp) in target
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_DESTRUCTURING_COMPONENT)
            .enumerate()
        {
            lower_kt_destructuring_component(self.ctx, &comp, destructured, i, is_var, buf);
        }
    }

    // ── Control flow ──────────────────────────────────────────────────────

    pub(super) fn start_for_stmt(&mut self, node: &SyntaxNode) {
        let loop_label = self.ctx.pending_label.take();
        let param_node = KtForStmt::cast(node.clone())
            .and_then(|f| f.param())
            .map(|p| p.syntax().clone());
        let destr_node = param_node
            .as_ref()
            .and_then(|p| child_node(p, SyntaxKind::KT_DESTRUCTURING_DECL));
        let has_rparen = node
            .children_with_tokens()
            .any(|e| e.kind() == SyntaxKind::R_PAREN);
        let mut iterable_node: Option<SyntaxNode> = None;
        let mut body_node: Option<SyntaxNode> = None;
        if has_rparen {
            let mut after_rparen = false;
            for item in node.children_with_tokens() {
                match item {
                    rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::R_PAREN => {
                        after_rparen = true;
                    }
                    rowan::NodeOrToken::Node(n) if after_rparen => {
                        body_node.get_or_insert(n);
                    }
                    rowan::NodeOrToken::Node(n)
                        if !after_rparen
                            && !matches!(n.kind(), SyntaxKind::KT_PARAM | SyntaxKind::KT_BLOCK) =>
                    {
                        iterable_node.get_or_insert(n);
                    }
                    _ => {}
                }
            }
        } else {
            for child in node.children().filter(|c| c.kind() != SyntaxKind::KT_PARAM) {
                if child.kind() == SyntaxKind::KT_BLOCK {
                    body_node.get_or_insert(child);
                } else if iterable_node.is_none() {
                    iterable_node = Some(child);
                } else {
                    body_node.get_or_insert(child);
                }
            }
        }

        let state = Box::new(KtForState {
            node: node.clone(),
            loop_label,
            iterable_node: iterable_node.clone(),
            param_node,
            destr_node,
            body_node,
            let_iter: None,
        });
        self.tasks.push(KtLowerTask::ForAfterIterable(state));
        self.push_expr_or_absent(iterable_node, node);
    }

    pub(super) fn step_for_after_iterable(&mut self, mut state: Box<KtForState<'db>>) {
        let iterable = self.pop_expr();
        let iter_expr = Expr::Call {
            receiver: Some(iterable),
            method_name: SmolStr::new_inline("iterator"),
            args: Box::new([]),
            arg_names: Box::new([]),
            type_args: Box::new([]),
            outer: None,
        };
        let iter_call = match state.iterable_node.as_ref() {
            Some(site) => self.ctx.alloc_expr_reported_at(iter_expr, site),
            None => self.ctx.alloc_expr(iter_expr, None),
        };
        let iterable_range = state.iterable_node.as_ref().and_then(significant_range);
        if let Some(range) = iterable_range {
            self.ctx
                .record_convention_site(iter_call, range, ConventionSiteKind::Unnamed);
        }
        let (iter_binding, let_iter) = self.ctx.alloc_synthetic_let("$iter", iter_call);
        state.let_iter = Some(let_iter);

        let step_call = |ctx: &mut crate::lower::LoweringCtx<'db>, name: &'static str| {
            let iterator = ctx.alloc_expr(Expr::LocalRef(iter_binding), None);
            let call = Expr::Call {
                receiver: Some(iterator),
                method_name: SmolStr::new_inline(name),
                args: Box::new([]),
                arg_names: Box::new([]),
                type_args: Box::new([]),
                outer: None,
            };
            let call = match state.iterable_node.as_ref() {
                Some(site) => ctx.alloc_expr_reported_at(call, site),
                None => ctx.alloc_expr(call, None),
            };
            if let Some(range) = iterable_range {
                ctx.record_convention_site(call, range, ConventionSiteKind::Unnamed);
            }
            call
        };
        let has_next_call = step_call(self.ctx, "hasNext");
        let test = self.ctx.break_unless(has_next_call);
        let mut loop_stmts: Vec<StmtId<'db>> = vec![self.ctx.alloc_stmt(Stmt::Expr(test), None)];
        let next_call = step_call(self.ctx, "next");

        self.ctx.push_scope(crate::scopes::ScopeKind::For);
        if let Some(destr_syn) = state.destr_node.take()
            && let Some(destr) = KtDestructuringDecl::cast(destr_syn)
        {
            let (binding, let_value) = self.ctx.alloc_synthetic_let("$destructured", next_call);
            loop_stmts.push(let_value);
            let value = Destructured {
                binding,
                site: state.iterable_node.clone(),
            };
            for (i, comp) in destr.destructuring_components().enumerate() {
                lower_kt_destructuring_component(
                    self.ctx,
                    comp.syntax(),
                    Some(&value),
                    i,
                    false,
                    &mut loop_stmts,
                );
            }
            self.stmts.push(loop_stmts);
            self.enter_for_body(state);
            return;
        }
        let type_ref = state
            .param_node
            .as_ref()
            .and_then(|p| p.children().find(|c| is_kt_type(c.kind())))
            .map(|t| kt_type_ref(&t));
        // Loop parameters cannot declare default values; do not lower any
        // malformed `= expr` into the enclosing function's `param_defaults`.
        let param = match state.param_node.take() {
            Some(param_node) => alloc_param_binding_pat(self.ctx, &param_node),
            None => self.ctx.absent_pat(&state.node),
        };
        let stmt = self.ctx.alloc_stmt(
            Stmt::Let {
                pat: param,
                type_ref,
                initializer: Some(next_call),
                delegate: None,
                is_mutable: false,
            },
            None,
        );
        loop_stmts.push(stmt);
        self.stmts.push(loop_stmts);
        self.enter_for_body(state);
    }

    fn enter_for_body(&mut self, mut state: Box<KtForState<'db>>) {
        if let Some(body) = state.body_node.take() {
            self.tasks.push(KtLowerTask::ForAfterBody(state));
            self.tasks.push(KtLowerTask::StmtOrBlock(body));
        } else {
            let body = empty_block(self.ctx);
            self.exprs.push(body);
            self.step_for_after_body(&state);
        }
    }

    pub(super) fn step_for_after_body(&mut self, state: &KtForState<'db>) {
        let body = self.pop_expr();
        let mut loop_stmts = self
            .stmts
            .pop()
            .expect("invariant: For has loop_stmts buffer");
        loop_stmts.push(self.ctx.alloc_stmt(Stmt::Expr(body), None));
        let loop_body = self.ctx.alloc_expr(
            Expr::Block {
                stmts: loop_stmts.into_boxed_slice(),
                tail: None,
                label: None,
            },
            None,
        );
        let loop_expr = self.ctx.alloc_expr(
            Expr::Loop {
                body: loop_body,
                step: None,
                label: state.loop_label,
            },
            None,
        );
        let loop_stmt = self.ctx.alloc_stmt(Stmt::Expr(loop_expr), None);
        let let_iter = state
            .let_iter
            .expect("invariant: let_iter set in ForAfterIterable");
        let result = self.ctx.alloc_expr_with_ptr(
            Expr::Block {
                stmts: Box::new([let_iter, loop_stmt]),
                tail: None,
                label: None,
            },
            &state.node,
        );
        self.ctx.pop_scope();
        self.exprs.push(result);
    }

    pub(super) fn start_while_stmt(&mut self, node: &SyntaxNode) {
        let loop_label = self.ctx.pending_label.take();
        let mut children = node.children();
        let cond_node = children.next();
        let body_node = children.next();
        let state = Box::new(KtWhileState {
            node: node.clone(),
            loop_label,
            body_node,
            cond: None,
        });
        self.tasks.push(KtLowerTask::WhileAfterCond(state));
        self.push_expr_or_absent(cond_node, node);
    }

    pub(super) fn step_while_after_cond(&mut self, mut state: Box<KtWhileState<'db>>) {
        state.cond = Some(self.pop_expr());
        if let Some(body) = state.body_node.take() {
            self.tasks.push(KtLowerTask::WhileAfterBody(state));
            self.tasks.push(KtLowerTask::StmtOrBlock(body));
        } else {
            let body = empty_block(self.ctx);
            self.exprs.push(body);
            self.step_while_after_body(&state);
        }
    }

    pub(super) fn step_while_after_body(&mut self, state: &KtWhileState<'db>) {
        let body_inner = self.pop_expr();
        let cond = state.cond.expect("invariant: cond set in WhileAfterCond");
        let test = self.ctx.break_unless(cond);
        let if_stmt = self.ctx.alloc_stmt(Stmt::Expr(test), None);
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
        self.exprs.push(loop_expr);
    }
}
