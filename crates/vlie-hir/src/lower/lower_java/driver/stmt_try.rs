// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `try`, try-with-resources, `catch`, and `finally` lowering steps for
//! [`JavaLowerDriver`].

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_def::TypeRef;
use vlie_parser::ast::java::{HasBlock, TryStmt};
use vlie_parser::{AstNode, SyntaxNode};

use super::{
    CatchLowerState, JavaLowerDriver, JavaLowerTask, TryClausesState, TryResourceInfo,
    TryResourcesState,
};
use crate::lower::annotations;
use crate::lower::lower_java::stmt::{EXPRESSION_RESOURCE, close_unless_null};
use crate::lower::lower_java::{
    child_node, child_nodes, declarator_initializer, extract_java_type_ref, is_java_type,
    java_type_ref, node_ident_range, node_ident_text, ptr_of,
};
use crate::scopes::ScopeKind;
use crate::{Binding, CatchClause, Expr, ExprId, Pat, Stmt};

impl<'db> JavaLowerDriver<'_, 'db> {
    pub(super) fn start_try_stmt(&mut self, node: SyntaxNode) {
        let try_stmt = TryStmt::cast(node.clone());
        if let Some(resource_list) = try_stmt.as_ref().and_then(|t| t.resource_list()) {
            self.ctx.push_scope(ScopeKind::TryResource);
            let resources: Vec<SyntaxNode> = resource_list.syntax().children().collect();
            let state = Box::new(TryResourcesState {
                node,
                resources,
                res_index: 0,
                cur_declarators: Vec::new(),
                cur_decl_index: 0,
                cur_type_ref: None,
                lowered: Vec::new(),
                resource_stmts: Vec::new(),
            });
            self.step_try_resources(state);
            return;
        }
        let catch_nodes: Vec<SyntaxNode> = try_stmt
            .as_ref()
            .map(|t| t.catch_clauses().map(|cc| cc.syntax().clone()).collect())
            .unwrap_or_default();
        let finally_block = try_stmt
            .as_ref()
            .and_then(|t| t.finally_clause())
            .and_then(|f| f.block())
            .map(|b| b.syntax().clone());
        let body_block = try_stmt
            .as_ref()
            .and_then(|t| t.body())
            .map(|b| b.syntax().clone());

        self.catches.push(Vec::new());
        self.tasks
            .push(JavaLowerTask::TryClausesStep(Box::new(TryClausesState {
                node: node.clone(),
                catch_nodes,
                catch_index: 0,
                finally_block,
            })));
        if let Some(block) = body_block {
            self.tasks.push(JavaLowerTask::Block {
                node: block,
                insert: None,
            });
        } else {
            self.tasks.push(JavaLowerTask::AbsentExpr(node));
        }
    }

    pub(super) fn step_try_resources(&mut self, mut state: Box<TryResourcesState<'db>>) {
        loop {
            if state.cur_decl_index < state.cur_declarators.len() {
                let decl = state.cur_declarators[state.cur_decl_index].clone();
                state.cur_decl_index += 1;
                if let Some(init) = declarator_initializer(&decl) {
                    self.tasks.push(JavaLowerTask::TryResourcesAfterDeclInit {
                        state,
                        decl,
                        flat: false,
                    });
                    self.tasks.push(JavaLowerTask::Expr(init));
                    return;
                }
                self.finish_try_resource_decl(&mut state, &decl, None);
                continue;
            }
            if state.res_index >= state.resources.len() {
                break;
            }
            let resource = state.resources[state.res_index].clone();
            state.res_index += 1;
            let ann_exprs = annotations::java_exprs_on(&resource);
            if !ann_exprs.is_empty() {
                self.tasks
                    .push(JavaLowerTask::TryResourcesContinue { state, resource });
                self.push_java_ann_exprs(ann_exprs);
                return;
            }
            if !matches!(resource.kind(), SyntaxKind::LOCAL_VAR_DECL) {
                self.tasks.push(JavaLowerTask::TryResourcesAfterExpr {
                    state,
                    resource: resource.clone(),
                });
                self.tasks.push(JavaLowerTask::Expr(resource));
                return;
            }
            let type_ref = extract_java_type_ref(&resource);
            let declarators: Vec<SyntaxNode> = resource
                .children()
                .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
                .collect();
            state.cur_type_ref = type_ref;
            if declarators.is_empty() {
                let init_node = resource
                    .children()
                    .find(|c| c.kind() != SyntaxKind::MODIFIER_LIST && !is_java_type(c.kind()));
                if let Some(init) = init_node {
                    self.tasks.push(JavaLowerTask::TryResourcesAfterDeclInit {
                        state,
                        decl: resource,
                        flat: true,
                    });
                    self.tasks.push(JavaLowerTask::Expr(init));
                    return;
                }
                self.finish_try_resource_decl(&mut state, &resource, None);
            } else {
                state.cur_declarators = declarators;
                state.cur_decl_index = 0;
            }
        }

        let body_block = child_node(&state.node, SyntaxKind::BLOCK);
        let node = state.node.clone();
        self.tasks.push(JavaLowerTask::TryResourcesAfterBody(state));
        if let Some(block) = body_block {
            self.tasks.push(JavaLowerTask::Block {
                node: block,
                insert: None,
            });
        } else {
            self.tasks.push(JavaLowerTask::AbsentExpr(node));
        }
    }

    pub(super) fn continue_try_resource(
        &mut self,
        mut state: Box<TryResourcesState<'db>>,
        resource: SyntaxNode,
    ) {
        if !matches!(resource.kind(), SyntaxKind::LOCAL_VAR_DECL) {
            self.tasks.push(JavaLowerTask::TryResourcesAfterExpr {
                state,
                resource: resource.clone(),
            });
            self.tasks.push(JavaLowerTask::Expr(resource));
            return;
        }
        let type_ref = extract_java_type_ref(&resource);
        let declarators: Vec<SyntaxNode> = resource
            .children()
            .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
            .collect();
        state.cur_type_ref = type_ref;
        if declarators.is_empty() {
            let init_node = resource
                .children()
                .find(|c| c.kind() != SyntaxKind::MODIFIER_LIST && !is_java_type(c.kind()));
            if let Some(init) = init_node {
                self.tasks.push(JavaLowerTask::TryResourcesAfterDeclInit {
                    state,
                    decl: resource,
                    flat: true,
                });
                self.tasks.push(JavaLowerTask::Expr(init));
                return;
            }
            self.finish_try_resource_decl(&mut state, &resource, None);
        } else {
            state.cur_declarators = declarators;
            state.cur_decl_index = 0;
        }
        self.step_try_resources(state);
    }

    pub(super) fn step_try_resources_after_expr(
        &mut self,
        mut state: Box<TryResourcesState<'db>>,
        resource: SyntaxNode,
    ) {
        let value = self.pop_expr();
        let binding = self.ctx.alloc_binding(
            Binding {
                name: SmolStr::new_static(EXPRESSION_RESOURCE),
                is_mutable: false,
                annotations: Box::new([]),
            },
            None,
            None,
        );
        let pat = self.ctx.alloc_pat(
            Pat::Bind {
                binding,
                subpat: None,
            },
            None,
        );
        state.resource_stmts.push(self.ctx.alloc_stmt_with_ptr(
            Stmt::Let {
                pat,
                type_ref: None,
                initializer: Some(value),
                delegate: None,
                is_mutable: false,
            },
            &resource,
        ));
        state.lowered.push(TryResourceInfo {
            binding,
            site: resource,
            value: Some(value),
        });
        self.step_try_resources(state);
    }

    pub(super) fn step_try_resources_after_decl_init(
        &mut self,
        mut state: Box<TryResourcesState<'db>>,
        decl: &SyntaxNode,
        _flat: bool,
    ) {
        let init = self.pop_expr();
        self.finish_try_resource_decl(&mut state, decl, Some(init));
        self.step_try_resources(state);
    }

    fn finish_try_resource_decl(
        &mut self,
        state: &mut TryResourcesState<'db>,
        decl: &SyntaxNode,
        initializer: Option<ExprId<'db>>,
    ) {
        let name = node_ident_text(decl).unwrap_or_else(|| SmolStr::new_inline("_"));
        let binding = self.ctx.alloc_binding(
            Binding {
                name,
                is_mutable: false,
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
                type_ref: state.cur_type_ref.clone(),
                initializer,
                delegate: None,
                is_mutable: false,
            },
            decl,
        );
        state.resource_stmts.push(stmt);
        state.lowered.push(TryResourceInfo {
            binding,
            site: decl.clone(),
            value: None,
        });
    }

    pub(super) fn step_try_resources_after_body(&mut self, state: TryResourcesState<'db>) {
        let mut inner = self.pop_expr();
        for (res, declaration) in state.lowered.iter().zip(state.resource_stmts).rev() {
            let close = close_unless_null(self.ctx, res.binding, res.value, &res.site);
            let guarded = self.ctx.alloc_expr(
                Expr::Try {
                    body: inner,
                    catches: Box::new([]),
                    finally: Some(close),
                    resource: Some(res.binding),
                },
                None,
            );
            let guarded = self.ctx.alloc_stmt(Stmt::Expr(guarded), None);
            inner = self.ctx.alloc_expr(
                Expr::Block {
                    stmts: Box::new([declaration, guarded]),
                    tail: None,
                    label: None,
                },
                None,
            );
        }
        self.ctx.pop_scope(); // TryResource scope
        self.exprs.push(inner);

        let catch_nodes = child_nodes(&state.node, SyntaxKind::CATCH_CLAUSE);
        let finally_block = state
            .node
            .children()
            .find(|c| c.kind() == SyntaxKind::FINALLY_CLAUSE)
            .and_then(|f| child_node(&f, SyntaxKind::BLOCK));
        self.catches.push(Vec::new());
        self.step_try_clauses(Box::new(TryClausesState {
            node: state.node,
            catch_nodes,
            catch_index: 0,
            finally_block,
        }));
    }

    pub(super) fn step_try_clauses(&mut self, mut state: Box<TryClausesState>) {
        if state.catch_index < state.catch_nodes.len() {
            let cc = state.catch_nodes[state.catch_index].clone();
            state.catch_index += 1;
            self.tasks.push(JavaLowerTask::TryClausesStep(state));
            self.start_catch_clause(cc);
            return;
        }
        if let Some(finally_block) = state.finally_block {
            self.tasks.push(JavaLowerTask::TryFinish {
                node: state.node,
                has_finally: true,
            });
            self.tasks.push(JavaLowerTask::Block {
                node: finally_block,
                insert: None,
            });
        } else {
            self.step_try_finish(&state.node, false);
        }
    }

    fn start_catch_clause(&mut self, node: SyntaxNode) {
        let ann_exprs = annotations::java_exprs_on(&node);
        if !ann_exprs.is_empty() {
            self.tasks.push(JavaLowerTask::CatchContinue(node));
            self.push_java_ann_exprs(ann_exprs);
            return;
        }
        self.continue_catch_clause(&node);
    }

    pub(super) fn continue_catch_clause(&mut self, node: &SyntaxNode) {
        self.ctx.push_scope(ScopeKind::Catch);
        let name_node = child_node(node, SyntaxKind::NAME);
        let name = name_node
            .as_ref()
            .and_then(|n| {
                n.children_with_tokens().find_map(|it| match it {
                    rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
                        Some(SmolStr::new(t.text()))
                    }
                    _ => None,
                })
            })
            .or_else(|| node_ident_text(node))
            .unwrap_or_else(|| SmolStr::new_inline("_"));

        let exception_types: Box<[TypeRef]> = node
            .children()
            .filter(|c| is_java_type(c.kind()))
            .map(|t| java_type_ref(&t))
            .collect::<Vec<_>>()
            .into_boxed_slice();

        let is_final = child_node(node, SyntaxKind::MODIFIER_LIST)
            .into_iter()
            .flat_map(|modifiers| modifiers.children_with_tokens())
            .any(|e| e.kind() == SyntaxKind::FINAL_KW);
        let binding = self.ctx.alloc_binding(
            Binding {
                name,
                is_mutable: !is_final && exception_types.len() <= 1,
                annotations: Box::new([]),
            },
            name_node.as_ref().map(ptr_of),
            name_node.as_ref().and_then(node_ident_range),
        );
        if let Some(keyword) = node
            .children_with_tokens()
            .filter_map(|it| it.into_token())
            .find(|t| t.kind() == SyntaxKind::CATCH_KW)
        {
            self.ctx
                .source_map
                .catch_keywords
                .insert(binding, keyword.text_range());
        }
        let catch_state = Box::new(CatchLowerState {
            binding,
            exception_types,
        });
        if let Some(block) = child_node(node, SyntaxKind::BLOCK) {
            self.tasks
                .push(JavaLowerTask::TryCatchAfterBody(catch_state));
            self.tasks.push(JavaLowerTask::Block {
                node: block,
                insert: None,
            });
        } else {
            let absent = self.ctx.absent_expr(node);
            self.exprs.push(absent);
            self.step_try_catch_after_body(*catch_state);
        }
    }

    pub(super) fn step_try_catch_after_body(&mut self, state: CatchLowerState<'db>) {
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
}
