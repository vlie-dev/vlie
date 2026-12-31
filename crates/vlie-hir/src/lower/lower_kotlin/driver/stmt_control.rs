// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `do`-`while`, `if`, `try`, jump, label, and `when` lowering steps for
//! [`KtLowerDriver`].

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_def::TypeRef;
use vlie_parser::ast::kotlin::labels::{ReturnTarget, return_target};
use vlie_parser::ast::kotlin::{HasBlock, KtCatchClause, KtTryExpr, KtWhenEntry, KtWhenExpr};
use vlie_parser::{AstNode, SyntaxNode};

use super::{
    KtCatchState, KtDoWhileBlockTail, KtDoWhileState, KtIfState, KtLowerDriver, KtLowerTask,
    KtTryState, KtWhenEntryState, KtWhenState,
};
use crate::lower::lower_kotlin::kind::{is_kt_type, kt_type_ref};
use crate::lower::lower_kotlin::stmt::empty_block;
use crate::lower::lower_kotlin::when::{is_used_as_expression, subject_true};
use crate::lower::{child_node, node_ident_range, node_ident_text, ptr_of};
use crate::{Binding, CatchClause, Expr, ExprId, MatchArm, Pat};

impl<'db> KtLowerDriver<'_, 'db> {
    pub(super) fn start_do_while_stmt(&mut self, node: SyntaxNode) {
        let loop_label = self.ctx.pending_label.take();
        let mut body_node: Option<SyntaxNode> = None;
        let mut cond_node: Option<SyntaxNode> = None;
        let mut after_while = false;
        for item in node.children_with_tokens() {
            match item {
                rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::KT_WHILE_KW => {
                    after_while = true;
                }
                rowan::NodeOrToken::Node(n) if after_while => {
                    if cond_node.is_none() {
                        cond_node = Some(n);
                    }
                }
                rowan::NodeOrToken::Node(n) => {
                    if body_node.is_none() {
                        body_node = Some(n);
                    }
                }
                _ => {}
            }
        }
        match body_node {
            Some(block) if block.kind() == SyntaxKind::KT_BLOCK => {
                self.start_block(
                    block,
                    false,
                    Some(KtDoWhileBlockTail {
                        loop_node: node,
                        loop_label,
                        cond_node,
                    }),
                );
            }
            Some(statement) => {
                let state = Box::new(KtDoWhileState {
                    node,
                    loop_label,
                    cond_node,
                    body_inner: None,
                });
                self.tasks.push(KtLowerTask::DoWhileAfterBody(state));
                self.tasks.push(KtLowerTask::StmtOrExpr(statement));
            }
            None => {
                let body = empty_block(self.ctx);
                let state = Box::new(KtDoWhileState {
                    node,
                    loop_label,
                    cond_node,
                    body_inner: None,
                });
                self.exprs.push(body);
                self.step_do_while_after_body(state);
            }
        }
    }

    pub(super) fn step_do_while_after_body(&mut self, mut state: Box<KtDoWhileState<'db>>) {
        state.body_inner = Some(self.pop_expr());
        let cond = state.cond_node.take();
        let node = state.node.clone();
        self.tasks.push(KtLowerTask::DoWhileAfterCond(state));
        self.push_expr_or_absent(cond, &node);
    }

    pub(super) fn step_do_while_after_cond(&mut self, state: &KtDoWhileState<'db>) {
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
        self.exprs.push(loop_expr);
    }

    pub(super) fn start_if_expr(&mut self, node: &SyntaxNode) {
        let mut children = node.children();
        let cond_node = children.next();
        let then_node = children.next();
        let else_node = children.next();
        let state = Box::new(KtIfState {
            node: node.clone(),
            then_node,
            else_node,
            condition: None,
            then_branch: None,
        });
        self.tasks.push(KtLowerTask::IfAfterCond(state));
        self.push_expr_or_absent(cond_node, node);
    }

    pub(super) fn step_if_after_cond(&mut self, mut state: Box<KtIfState<'db>>) {
        state.condition = Some(self.pop_expr());
        if let Some(then_node) = state.then_node.take() {
            self.tasks.push(KtLowerTask::IfAfterThen(state));
            self.tasks.push(KtLowerTask::StmtOrBlock(then_node));
        } else {
            let empty = empty_block(self.ctx);
            self.exprs.push(empty);
            self.step_if_after_then(state);
        }
    }

    pub(super) fn step_if_after_then(&mut self, mut state: Box<KtIfState<'db>>) {
        state.then_branch = Some(self.pop_expr());
        if let Some(else_node) = state.else_node.take() {
            self.tasks.push(KtLowerTask::IfAfterElse(state));
            self.tasks.push(KtLowerTask::StmtOrBlock(else_node));
        } else {
            self.finish_if(&state, None);
        }
    }

    pub(super) fn step_if_after_else(&mut self, state: &KtIfState<'db>) {
        let else_branch = self.pop_expr();
        self.finish_if(state, Some(else_branch));
    }

    fn finish_if(&mut self, state: &KtIfState<'db>, else_branch: Option<ExprId<'db>>) {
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
        self.exprs.push(id);
    }

    pub(super) fn start_try_expr(&mut self, node: SyntaxNode) {
        let kt_try = KtTryExpr::cast(node.clone());
        let body_block = kt_try
            .as_ref()
            .and_then(|t| t.block())
            .map(|b| b.syntax().clone());
        let catch_nodes: Vec<SyntaxNode> = kt_try
            .as_ref()
            .map(|t| t.catch_clauses().map(|cc| cc.syntax().clone()).collect())
            .unwrap_or_default();
        let finally_block = kt_try
            .as_ref()
            .and_then(|t| t.finally_clause())
            .and_then(|f| f.block())
            .map(|b| b.syntax().clone());

        self.catches.push(Vec::new());
        self.tasks
            .push(KtLowerTask::TryClausesStep(Box::new(KtTryState {
                node: node.clone(),
                catch_nodes,
                catch_index: 0,
                finally_block,
            })));
        if let Some(block) = body_block {
            self.tasks.push(KtLowerTask::Block(block));
        } else {
            self.tasks.push(KtLowerTask::AbsentExpr(node));
        }
    }

    pub(super) fn step_try_clauses(&mut self, mut state: Box<KtTryState>) {
        if state.catch_index < state.catch_nodes.len() {
            let cc = state.catch_nodes[state.catch_index].clone();
            state.catch_index += 1;
            self.tasks.push(KtLowerTask::TryClausesStep(state));
            self.start_catch_clause(&cc);
            return;
        }
        if let Some(finally_block) = state.finally_block {
            self.tasks.push(KtLowerTask::TryFinish {
                node: state.node,
                has_finally: true,
            });
            self.tasks.push(KtLowerTask::Block(finally_block));
        } else {
            self.step_try_finish(&state.node, false);
        }
    }

    fn start_catch_clause(&mut self, node: &SyntaxNode) {
        self.ctx.push_scope(crate::scopes::ScopeKind::Catch);
        let param = child_node(node, SyntaxKind::KT_PARAM_LIST)
            .and_then(|list| child_node(&list, SyntaxKind::KT_PARAM));
        let name = param
            .as_ref()
            .and_then(node_ident_text)
            .unwrap_or_else(|| SmolStr::new_inline("_"));
        let exception_types: Box<[TypeRef]> = param
            .iter()
            .flat_map(|param| param.children())
            .filter(|c| is_kt_type(c.kind()))
            .map(|t| kt_type_ref(&t))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let binding = self.ctx.alloc_binding(
            Binding {
                name,
                is_mutable: false,
                annotations: Box::new([]),
            },
            Some(ptr_of(param.as_ref().unwrap_or(node))),
            param.as_ref().and_then(node_ident_range),
        );
        let catch_state = Box::new(KtCatchState {
            binding,
            exception_types,
        });
        if let Some(block) = KtCatchClause::cast(node.clone()).and_then(|c| c.block()) {
            self.tasks.push(KtLowerTask::TryCatchAfterBody(catch_state));
            self.tasks.push(KtLowerTask::Block(block.syntax().clone()));
        } else {
            let empty = self.ctx.alloc_expr_with_ptr(
                Expr::Block {
                    stmts: Box::new([]),
                    tail: None,
                    label: None,
                },
                node,
            );
            self.exprs.push(empty);
            self.step_try_catch_after_body(*catch_state);
        }
    }

    pub(super) fn step_try_catch_after_body(&mut self, state: KtCatchState<'db>) {
        let body = self.pop_expr();
        self.ctx.pop_scope();
        self.catches
            .last_mut()
            .expect("invariant: Try has active catches buffer")
            .push(CatchClause {
                binding: state.binding,
                exception_types: state.exception_types,
                body,
            });
    }

    pub(super) fn step_try_finish(&mut self, node: &SyntaxNode, has_finally: bool) {
        let finally = has_finally.then(|| self.pop_expr());
        let body = self.pop_expr();
        let catches = self
            .catches
            .pop()
            .expect("invariant: Try has active catches buffer");
        let id = self.ctx.alloc_expr_with_ptr(
            Expr::Try {
                body,
                catches: catches.into_boxed_slice(),
                finally,
                resource: None,
            },
            node,
        );
        self.exprs.push(id);
    }

    // ── Jumps & labels ────────────────────────────────────────────────────

    pub(super) fn start_jump_expr(&mut self, node: SyntaxNode) {
        let kw = node.children_with_tokens().find_map(|it| match it {
            rowan::NodeOrToken::Token(t)
                if matches!(
                    t.kind(),
                    SyntaxKind::KT_RETURN_KW
                        | SyntaxKind::KT_BREAK_KW
                        | SyntaxKind::KT_CONTINUE_KW
                        | SyntaxKind::KT_THROW_KW
                ) =>
            {
                Some(t.kind())
            }
            _ => None,
        });
        let label_name = child_node(&node, SyntaxKind::KT_LABEL).and_then(|l| node_ident_text(&l));
        let label = label_name
            .as_deref()
            .and_then(|n| self.ctx.resolve_label(n));
        let unresolved = label_name.filter(|name| {
            label.is_none()
                && !(kw == Some(SyntaxKind::KT_RETURN_KW)
                    && matches!(
                        return_target(&node, name),
                        ReturnTarget::Function(function)
                            if function.kind() != SyntaxKind::KT_LAMBDA_EXPR
                    ))
        });

        match kw {
            Some(SyntaxKind::KT_RETURN_KW) => {
                if let Some(val) = node.children().find(|c| c.kind() != SyntaxKind::KT_LABEL) {
                    self.tasks.push(KtLowerTask::FinishJumpReturn {
                        node,
                        label,
                        unresolved,
                    });
                    self.tasks.push(KtLowerTask::Expr(val));
                } else {
                    let id = self.ctx.alloc_expr_with_ptr(
                        Expr::Return {
                            value: None,
                            target: label,
                        },
                        &node,
                    );
                    if let Some(name) = unresolved {
                        self.ctx.source_map.unresolved_jump_labels.insert(id, name);
                    }
                    self.exprs.push(id);
                }
            }
            Some(SyntaxKind::KT_BREAK_KW) => {
                let id = self
                    .ctx
                    .alloc_expr_with_ptr(Expr::Break { label, value: None }, &node);
                if let Some(name) = unresolved {
                    self.ctx.source_map.unresolved_jump_labels.insert(id, name);
                }
                self.exprs.push(id);
            }
            Some(SyntaxKind::KT_CONTINUE_KW) => {
                let id = self
                    .ctx
                    .alloc_expr_with_ptr(Expr::Continue { label }, &node);
                if let Some(name) = unresolved {
                    self.ctx.source_map.unresolved_jump_labels.insert(id, name);
                }
                self.exprs.push(id);
            }
            Some(SyntaxKind::KT_THROW_KW) => {
                let child = node.children().next();
                self.tasks
                    .push(KtLowerTask::FinishJumpThrow { node: node.clone() });
                self.push_expr_or_absent(child, &node);
            }
            _ => {
                let id = self.ctx.alloc_expr_with_ptr(Expr::Missing, &node);
                self.exprs.push(id);
            }
        }
    }

    pub(super) fn start_labeled_expr(&mut self, node: SyntaxNode) {
        let label_name = child_node(&node, SyntaxKind::KT_NAME)
            .or_else(|| child_node(&node, SyntaxKind::KT_LABEL))
            .and_then(|l| node_ident_text(&l))
            .or_else(|| node_ident_text(&node))
            .unwrap_or_else(|| SmolStr::new_inline("__label__"));
        let label_id = self.ctx.alloc_label(label_name.clone());
        self.ctx.named_labels.push((label_name, label_id));

        let inner_node = node
            .children()
            .find(|c| !matches!(c.kind(), SyntaxKind::KT_LABEL | SyntaxKind::KT_NAME));
        let takes_label = inner_node.as_ref().is_some_and(|labeled| {
            let annotated = std::iter::successors(Some(labeled.clone()), |n| {
                (n.kind() == SyntaxKind::KT_ANNOTATED_EXPR)
                    .then(|| n.children().last())
                    .flatten()
            });
            annotated.last().is_some_and(|n| {
                matches!(
                    n.kind(),
                    SyntaxKind::KT_FOR_STMT
                        | SyntaxKind::KT_WHILE_STMT
                        | SyntaxKind::KT_DO_WHILE_STMT
                        | SyntaxKind::KT_LAMBDA_EXPR
                        | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
                        | SyntaxKind::KT_FUN_DECL
                )
            })
        });
        let prev_pending =
            std::mem::replace(&mut self.ctx.pending_label, takes_label.then_some(label_id));

        self.tasks.push(KtLowerTask::FinishLabeled { prev_pending });
        match inner_node {
            Some(c) if c.kind() == SyntaxKind::KT_PROPERTY_DECL => {
                let init = c.children().find(|ch| {
                    !matches!(
                        ch.kind(),
                        SyntaxKind::KT_MODIFIER_LIST
                            | SyntaxKind::KT_NAME
                            | SyntaxKind::KT_GETTER
                            | SyntaxKind::KT_SETTER
                            | SyntaxKind::KT_PROPERTY_DELEGATE
                            | SyntaxKind::KT_ANNOTATION
                            | SyntaxKind::KT_DESTRUCTURING_DECL
                            | SyntaxKind::KT_TYPE_PARAM_LIST
                    ) && !is_kt_type(ch.kind())
                });
                self.push_expr_or_absent(init, &node);
            }
            Some(c) => self.tasks.push(KtLowerTask::StmtOrExpr(c)),
            None => self.tasks.push(KtLowerTask::AbsentExpr(node)),
        }
    }

    // ── `when` expression ─────────────────────────────────────────────────

    pub(super) fn start_when_expr(&mut self, node: SyntaxNode) {
        self.ctx.push_scope(crate::scopes::ScopeKind::When);
        self.stmts.push(Vec::new()); // let_stmts
        self.arms.push(Vec::new());

        let kt_when = KtWhenExpr::cast(node.clone());
        let subject = kt_when
            .as_ref()
            .and_then(|w| w.when_subject())
            .and_then(|s| {
                s.syntax()
                    .children()
                    .find(|n| n.kind() != SyntaxKind::KT_MODIFIER_LIST)
            });
        let is_destructuring = subject
            .as_ref()
            .is_some_and(|s| child_node(s, SyntaxKind::KT_DESTRUCTURING_DECL).is_some());
        let declares_subject = subject
            .as_ref()
            .is_some_and(|s| s.kind() == SyntaxKind::KT_PROPERTY_DECL);
        let entries: Vec<SyntaxNode> = kt_when
            .as_ref()
            .map(|w| w.when_entries().map(|e| e.syntax().clone()).collect())
            .unwrap_or_default();

        let state = Box::new(KtWhenState {
            node,
            declares_subject,
            is_destructuring,
            subject_node: subject.clone(),
            scrutinee: None,
            entries,
            entry_index: 0,
        });
        match subject {
            Some(s) if declares_subject => {
                self.tasks.push(KtLowerTask::WhenAfterSubject(state));
                if is_destructuring {
                    self.start_property_destructuring(s);
                } else {
                    self.start_property_decl(s);
                }
            }
            Some(s) => {
                self.tasks.push(KtLowerTask::WhenAfterSubject(state));
                self.tasks.push(KtLowerTask::Expr(s));
            }
            None => {
                let t = subject_true(self.ctx);
                self.enter_when_entries(state, t);
            }
        }
    }

    pub(super) fn step_when_after_subject(&mut self, state: Box<KtWhenState<'db>>) {
        let scrutinee = if state.declares_subject {
            if state.is_destructuring {
                subject_true(self.ctx)
            } else {
                let binding = self
                    .last_binding
                    .take()
                    .expect("invariant: PropertyDecl sets last_binding");
                let site = state
                    .subject_node
                    .as_ref()
                    .expect("invariant: declares_subject has subject_node");
                self.ctx
                    .alloc_expr_reported_at(Expr::LocalRef(binding), site)
            }
        } else {
            self.pop_expr()
        };
        self.enter_when_entries(state, scrutinee);
    }

    fn enter_when_entries(&mut self, mut state: Box<KtWhenState<'db>>, scrutinee: ExprId<'db>) {
        state.scrutinee = Some(scrutinee);
        self.step_when_entries(state);
    }

    pub(super) fn step_when_entries(&mut self, mut state: Box<KtWhenState<'db>>) {
        if state.entry_index < state.entries.len() {
            let entry_node = state.entries[state.entry_index].clone();
            let subject = state
                .scrutinee
                .expect("invariant: scrutinee set in enter_when_entries");
            state.entry_index += 1;
            self.tasks.push(KtLowerTask::WhenEntriesStep(state));
            self.start_when_entry(entry_node, subject);
            return;
        }
        let scrutinee = state
            .scrutinee
            .expect("invariant: scrutinee set in enter_when_entries");
        let arms = self
            .arms
            .pop()
            .expect("invariant: When has active arms buffer");
        let let_stmts = self
            .stmts
            .pop()
            .expect("invariant: When has active let_stmts buffer");
        let match_expr = self.ctx.alloc_expr_with_ptr(
            Expr::Match {
                scrutinee,
                arms: arms.into_boxed_slice(),
                is_expression: is_used_as_expression(&state.node),
            },
            &state.node,
        );
        if let Some(keyword) = state
            .node
            .children_with_tokens()
            .find(|c| c.kind() == SyntaxKind::KT_WHEN_KW)
        {
            self.ctx
                .source_map
                .statement_keywords
                .insert(match_expr, keyword.text_range());
        }
        if state.declares_subject {
            self.ctx.pop_scope(); // Subject declaration's own scope
        }
        let result = if let_stmts.is_empty() {
            match_expr
        } else {
            self.ctx.alloc_expr_reported_at(
                Expr::Block {
                    stmts: let_stmts.into_boxed_slice(),
                    tail: Some(match_expr),
                    label: None,
                },
                &state.node,
            )
        };
        self.ctx.pop_scope(); // When scope
        self.exprs.push(result);
    }

    fn start_when_entry(&mut self, node: SyntaxNode, subject: ExprId<'db>) {
        let entry = KtWhenEntry::cast(node.clone());
        let cond_nodes: Vec<SyntaxNode> = entry
            .iter()
            .flat_map(KtWhenEntry::when_conditions)
            .map(|c| c.syntax().clone())
            .collect();
        let guard_node = entry
            .as_ref()
            .and_then(|e| e.when_guard())
            .and_then(|g| g.syntax().children().next());
        let body_node = node.children().find(|c| {
            !matches!(
                c.kind(),
                SyntaxKind::KT_WHEN_CONDITION | SyntaxKind::KT_WHEN_GUARD
            )
        });
        let state = Box::new(KtWhenEntryState {
            node,
            subject,
            cond_nodes,
            cond_index: 0,
            cond_pats: Vec::new(),
            guard_node,
            body_node,
            pat: None,
            guard: None,
        });
        self.step_when_entry_conds(state);
    }

    fn step_when_entry_conds(&mut self, mut state: Box<KtWhenEntryState<'db>>) {
        while state.cond_index < state.cond_nodes.len() {
            let cond = state.cond_nodes[state.cond_index].clone();
            state.cond_index += 1;
            let mut tokens = cond.children_with_tokens().filter_map(|it| match it {
                rowan::NodeOrToken::Token(t) if !t.kind().is_trivia() => Some(t.kind()),
                _ => None,
            });
            let first = tokens.next();
            let negated = first == Some(SyntaxKind::BANG);
            let keyword = if negated { tokens.next() } else { first };
            if keyword == Some(SyntaxKind::KT_IS_KW) {
                let type_ref = cond
                    .children()
                    .find(|c| is_kt_type(c.kind()))
                    .map(|t| kt_type_ref(&t))
                    .unwrap_or(TypeRef::Error);
                let pat = self.ctx.alloc_pat_with_ptr(
                    Pat::TypeTest {
                        type_ref,
                        binding: None,
                        negated,
                    },
                    &cond,
                );
                state.cond_pats.push(pat);
                continue;
            }
            let operand = cond.children().next();
            let is_in = keyword == Some(SyntaxKind::KT_IN_KW);
            self.tasks.push(KtLowerTask::WhenEntryCondAfterExpr {
                state,
                cond_node: cond.clone(),
                is_in,
                negated,
            });
            self.push_expr_or_absent(operand, &cond);
            return;
        }

        let pat = match state.cond_pats.as_slice() {
            [] => {
                let is_else = state
                    .node
                    .children_with_tokens()
                    .any(|e| e.kind() == SyntaxKind::KT_ELSE_KW);
                if is_else {
                    self.ctx.alloc_pat(Pat::Wild, None)
                } else {
                    self.ctx.absent_pat(&state.node)
                }
            }
            [only] => *only,
            _ => {
                let pats = std::mem::take(&mut state.cond_pats);
                self.ctx.alloc_pat(Pat::Or(pats.into_boxed_slice()), None)
            }
        };
        state.pat = Some(pat);
        if let Some(guard_node) = state.guard_node.take() {
            self.tasks.push(KtLowerTask::WhenEntryAfterGuard(state));
            self.tasks.push(KtLowerTask::Expr(guard_node));
        } else {
            self.enter_when_entry_body(state, None);
        }
    }

    pub(super) fn step_when_entry_cond_after_expr(
        &mut self,
        mut state: Box<KtWhenEntryState<'db>>,
        cond_node: &SyntaxNode,
        is_in: bool,
        negated: bool,
    ) {
        let mut operand = self.pop_expr();
        if is_in {
            operand = self.ctx.alloc_expr_with_ptr(
                Expr::WhenIn {
                    subject: state.subject,
                    container: operand,
                    negated,
                },
                cond_node,
            );
        }
        let pat = self
            .ctx
            .alloc_pat_with_ptr(Pat::Literal(operand), cond_node);
        state.cond_pats.push(pat);
        self.step_when_entry_conds(state);
    }

    pub(super) fn step_when_entry_after_guard(&mut self, state: Box<KtWhenEntryState<'db>>) {
        let guard = self.pop_expr();
        self.enter_when_entry_body(state, Some(guard));
    }

    fn enter_when_entry_body(
        &mut self,
        mut state: Box<KtWhenEntryState<'db>>,
        guard: Option<ExprId<'db>>,
    ) {
        state.guard = guard;
        if let Some(body) = state.body_node.take() {
            self.tasks.push(KtLowerTask::WhenEntryAfterBody(state));
            self.tasks.push(KtLowerTask::StmtOrBlock(body));
        } else {
            let absent = self.ctx.absent_expr(&state.node);
            self.exprs.push(absent);
            self.step_when_entry_after_body(&state);
        }
    }

    pub(super) fn step_when_entry_after_body(&mut self, state: &KtWhenEntryState<'db>) {
        let body = self.pop_expr();
        let pat = state
            .pat
            .expect("invariant: pat set in step_when_entry_conds");
        self.arms
            .last_mut()
            .expect("invariant: When has active arms buffer")
            .push(MatchArm {
                pat,
                guard: state.guard,
                body,
                falls_through: false,
            });
    }
}
