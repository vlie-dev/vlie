// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Call, member-access, object/array-creation, lambda, and method-reference
//! lowering steps for [`JavaLowerDriver`].

use smol_str::SmolStr;
use vlie_item_tree::TypeRef;
use vlie_parse_queries::ast::java::{
    CallExpr, HasArgList, HasClassBody, HasParamList, LambdaExpr, NewExpr,
};
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

use super::{
    CallLowerState, JavaLowerDriver, JavaLowerTask, LambdaLowerState, NewArrayLowerState,
    NewLowerState,
};
use crate::lower::annotations;
use crate::lower::lower_java::expr::{
    alloc_anonymous_creation_with_anns, call_type_args, has_diamond, is_pure_name_chain,
    lambda_param_has_type, lambda_params_are_mixed, primitive_name_expr_type_ref,
    record_selection_site, selection_qualifier,
};
use crate::lower::lower_java::{
    is_java_type, java_type_ref, lower_param, node_ident_range, node_ident_text,
};
use crate::scopes::ScopeKind;
use crate::{Expr, ExprId, PatId};

impl<'db> JavaLowerDriver<'_, 'db> {
    pub(super) fn start_call_expr(&mut self, node: &SyntaxNode) {
        let has_dot = node
            .children_with_tokens()
            .any(|it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::DOT));
        let first = if has_dot {
            selection_qualifier(node, SyntaxKind::DOT)
        } else {
            node.children()
                .next()
                .filter(|child| child.kind() != SyntaxKind::ARG_LIST)
        };
        let has_super = node.children_with_tokens().any(
            |it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::SUPER_KW),
        ) || !has_dot
            && first
                .as_ref()
                .is_some_and(|f| f.kind() == SyntaxKind::SUPER_EXPR);
        let has_this = node.children_with_tokens().any(
            |it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::THIS_KW),
        ) || !has_dot
            && first
                .as_ref()
                .is_some_and(|f| f.kind() == SyntaxKind::THIS_EXPR);

        let super_or_this_name = || {
            if has_super {
                SmolStr::new_inline("super")
            } else if has_this {
                SmolStr::new_inline("this")
            } else {
                SmolStr::new_static(crate::MISSING_NAME)
            }
        };

        let name_range = if has_dot {
            node_ident_range(node)
        } else {
            first.as_ref().and_then(|f| match f.kind() {
                SyntaxKind::FIELD_ACCESS_EXPR | SyntaxKind::NAME_EXPR => node_ident_range(f),
                SyntaxKind::TYPE_ARG_LIST => node_ident_range(node),
                _ => None,
            })
        };
        let selection = if has_dot {
            Some(node)
        } else {
            first
                .as_ref()
                .filter(|f| f.kind() == SyntaxKind::FIELD_ACCESS_EXPR)
        };
        let selection_dot = selection.and_then(|n| {
            n.children_with_tokens()
                .filter_map(|e| e.into_token())
                .filter(|t| t.kind() == SyntaxKind::DOT)
                .last()
                .map(|dot| dot.text_range())
        });
        let qualified_constructor_call =
            has_dot && (has_super || has_this) && node_ident_text(node).is_none();

        let outer_node = if qualified_constructor_call && has_super {
            first.clone()
        } else if has_super && !has_dot {
            first
                .as_ref()
                .filter(|f| f.kind() == SyntaxKind::SUPER_EXPR)
                .and_then(|f| f.children().next())
        } else {
            None
        };

        enum RecvPlan {
            None,
            Absent,
            Node(SyntaxNode),
        }

        let (recv_plan, method_name) = if has_dot && !qualified_constructor_call {
            let plan = first.map_or(RecvPlan::Absent, RecvPlan::Node);
            let name = node_ident_text(node).unwrap_or_else(super_or_this_name);
            (plan, name)
        } else if has_super || has_this {
            (RecvPlan::None, super_or_this_name())
        } else if let Some(first) = first {
            if first.kind() == SyntaxKind::FIELD_ACCESS_EXPR {
                let recv = selection_qualifier(&first, SyntaxKind::DOT);
                let plan = recv.map_or(RecvPlan::Absent, RecvPlan::Node);
                let name = node_ident_text(&first)
                    .unwrap_or_else(|| SmolStr::new_static(crate::MISSING_NAME));
                (plan, name)
            } else if first.kind() == SyntaxKind::TYPE_ARG_LIST {
                let name = node_ident_text(node)
                    .unwrap_or_else(|| SmolStr::new_static(crate::MISSING_NAME));
                (RecvPlan::None, name)
            } else if first.kind() == SyntaxKind::NAME_EXPR {
                let name = node_ident_text(&first)
                    .unwrap_or_else(|| SmolStr::new_static(crate::MISSING_NAME));
                (RecvPlan::None, name)
            } else {
                (
                    RecvPlan::Node(first),
                    SmolStr::new_static(crate::MISSING_NAME),
                )
            }
        } else {
            (RecvPlan::None, super_or_this_name())
        };

        let arg_nodes: Vec<SyntaxNode> = CallExpr::cast(node.clone())
            .and_then(|c| c.arg_list())
            .map(|al| al.syntax().children().collect())
            .unwrap_or_default();

        let has_outer = outer_node.is_some();
        let has_receiver = !matches!(recv_plan, RecvPlan::None);
        let arg_count = arg_nodes.len();

        self.tasks
            .push(JavaLowerTask::FinishCall(Box::new(CallLowerState {
                node: node.clone(),
                has_outer,
                has_receiver,
                arg_count,
                method_name,
                name_range,
                selection_dot,
            })));
        for arg in arg_nodes.into_iter().rev() {
            self.tasks.push(JavaLowerTask::Expr(arg));
        }
        match recv_plan {
            RecvPlan::None => {}
            RecvPlan::Node(recv) => self.tasks.push(JavaLowerTask::Expr(recv)),
            RecvPlan::Absent => {
                let absent = self.ctx.absent_expr(node);
                self.exprs.push(absent);
            }
        }
        if let Some(outer) = outer_node {
            self.tasks.push(JavaLowerTask::Expr(outer));
        }
    }

    pub(super) fn step_finish_call(&mut self, state: CallLowerState) {
        let args_start = self.exprs.len() - state.arg_count;
        let args: Box<[ExprId<'db>]> = self.exprs.drain(args_start..).collect();
        let receiver = state.has_receiver.then(|| self.pop_expr());
        let outer = state.has_outer.then(|| self.pop_expr());
        let arg_names = vec![None; args.len()].into_boxed_slice();
        let id = self.ctx.alloc_expr_with_ptr(
            Expr::Call {
                receiver,
                method_name: state.method_name,
                args,
                arg_names,
                type_args: call_type_args(&state.node),
                outer,
            },
            &state.node,
        );
        if let Some(range) = state.name_range {
            self.ctx.source_map.member_names.insert(id, range);
        }
        if let Some(open) = state
            .node
            .children()
            .find(|c| c.kind() == SyntaxKind::ARG_LIST)
            .and_then(|list| {
                list.children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| t.kind() == SyntaxKind::L_PAREN)
            })
        {
            self.ctx
                .source_map
                .invocation_sites
                .insert(id, open.text_range());
        }
        if let Some(dot) = state.selection_dot {
            self.ctx.source_map.method_selection_sites.insert(id, dot);
        }
        self.exprs.push(id);
    }

    pub(super) fn start_field_access_expr(&mut self, node: SyntaxNode) {
        let receiver = selection_qualifier(&node, SyntaxKind::DOT);
        if !self.ctx.this_fields.is_empty()
            && let Some(first) = receiver.as_ref()
            && first.kind() == SyntaxKind::THIS_EXPR
            && first.children().next().is_none()
            && let Some(name) = node_ident_text(&node)
            && let Some(&binding) = self.ctx.this_fields.get(&name)
        {
            let id = self.ctx.alloc_expr_with_ptr(Expr::LocalRef(binding), &node);
            record_selection_site(self.ctx, id, &node, SyntaxKind::DOT);
            self.exprs.push(id);
            return;
        }
        if let Some(recv) = receiver {
            self.tasks.push(JavaLowerTask::FinishFieldAccess { node });
            self.tasks.push(JavaLowerTask::Expr(recv));
        } else {
            let absent = self.ctx.absent_expr(&node);
            self.exprs.push(absent);
            self.step_finish_field_access(&node);
        }
    }

    pub(super) fn step_finish_field_access(&mut self, node: &SyntaxNode) {
        let receiver = self.pop_expr();
        let name =
            node_ident_text(node).unwrap_or_else(|| SmolStr::new_static(crate::MISSING_NAME));
        let id = self
            .ctx
            .alloc_expr_with_ptr(Expr::FieldAccess { receiver, name }, node);
        if let Some(range) = node_ident_range(node) {
            self.ctx.source_map.member_names.insert(id, range);
        }
        record_selection_site(self.ctx, id, node, SyntaxKind::DOT);
        self.exprs.push(id);
    }

    pub(super) fn start_array_access_expr(&mut self, node: &SyntaxNode) {
        let mut children = node.children();
        let base = children.next();
        let index = children.next();
        self.tasks
            .push(JavaLowerTask::FinishArrayAccess { node: node.clone() });
        self.push_expr_or_absent(index, node);
        self.push_expr_or_absent(base, node);
    }

    pub(super) fn step_finish_array_access(&mut self, node: &SyntaxNode) {
        let index = self.pop_expr();
        let base = self.pop_expr();
        let id = self
            .ctx
            .alloc_expr_with_ptr(Expr::Index { base, index }, node);
        record_selection_site(self.ctx, id, node, SyntaxKind::L_BRACKET);
        self.exprs.push(id);
    }

    pub(super) fn start_new_expr(&mut self, node: SyntaxNode) {
        let new_expr = NewExpr::cast(node.clone());
        let outer_node = node
            .children_with_tokens()
            .take_while(|e| e.kind() != SyntaxKind::NEW_KW)
            .filter_map(|e| e.into_node())
            .last();
        let type_ref = node
            .children()
            .find(|c| is_java_type(c.kind()))
            .map(|t| java_type_ref(&t))
            .unwrap_or(TypeRef::Error);
        let arg_nodes: Vec<SyntaxNode> = new_expr
            .as_ref()
            .and_then(|n| n.arg_list())
            .map(|al| al.syntax().children().collect())
            .unwrap_or_default();
        let class_body = new_expr
            .as_ref()
            .and_then(|n| n.class_body())
            .map(|cb| cb.syntax().clone());
        let has_outer = outer_node.is_some();
        let arg_count = arg_nodes.len();
        self.tasks
            .push(JavaLowerTask::FinishNew(Box::new(NewLowerState {
                node,
                has_outer,
                arg_count,
                type_ref,
                class_body,
            })));
        for arg in arg_nodes.into_iter().rev() {
            self.tasks.push(JavaLowerTask::Expr(arg));
        }
        if let Some(outer) = outer_node {
            self.tasks.push(JavaLowerTask::Expr(outer));
        }
    }

    pub(super) fn step_finish_new(&mut self, state: NewLowerState) {
        let args_start = self.exprs.len() - state.arg_count;
        let args: Box<[ExprId<'db>]> = self.exprs.drain(args_start..).collect();
        let outer = state.has_outer.then(|| self.pop_expr());
        let type_args = call_type_args(&state.node);

        let mut ann_exprs = Vec::new();
        let id = if let Some(class_body) = state.class_body.as_ref() {
            let (anon_type_id, collected) = alloc_anonymous_creation_with_anns(
                self.ctx,
                &state.node,
                class_body,
                state.type_ref.clone(),
                has_diamond(&state.node),
                outer.is_some(),
            );
            ann_exprs = collected;
            self.ctx.alloc_expr_with_ptr(
                Expr::NewAnonymous {
                    base_type: state.type_ref,
                    args,
                    type_args,
                    anonymous_type_id: anon_type_id,
                    outer,
                },
                &state.node,
            )
        } else {
            self.ctx.alloc_expr_with_ptr(
                Expr::New {
                    type_ref: state.type_ref,
                    args,
                    type_args,
                    outer,
                    diamond: has_diamond(&state.node),
                },
                &state.node,
            )
        };
        if !ann_exprs.is_empty() {
            self.push_java_ann_exprs(ann_exprs);
        }
        if let Some(new_kw) = state
            .node
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SyntaxKind::NEW_KW)
        {
            self.ctx
                .source_map
                .invocation_sites
                .insert(id, new_kw.text_range());
        }
        self.exprs.push(id);
    }

    pub(super) fn start_new_array_expr(&mut self, node: SyntaxNode) {
        let element_type = node
            .children()
            .find(|c| is_java_type(c.kind()))
            .map(|t| java_type_ref(&t))
            .unwrap_or(TypeRef::Error);
        let mut child_nodes = Vec::new();
        let mut init_index = None;
        let first_empty = first_empty_brackets(&node);
        for c in node.children() {
            if matches!(
                c.kind(),
                SyntaxKind::ANNOTATION | SyntaxKind::DIMENSIONS | SyntaxKind::TYPE_ARG_LIST
            ) || is_java_type(c.kind())
            {
                continue;
            }
            // javac ends the sizes at the first empty pair of brackets.
            if c.kind() != SyntaxKind::ARRAY_INIT_EXPR
                && first_empty.is_some_and(|empty| c.text_range().start() > empty)
            {
                continue;
            }
            if c.kind() == SyntaxKind::ARRAY_INIT_EXPR && init_index.is_none() {
                init_index = Some(child_nodes.len());
            }
            child_nodes.push(c);
        }
        let child_count = child_nodes.len();
        self.tasks.push(JavaLowerTask::FinishNewArray(Box::new(
            NewArrayLowerState {
                node,
                element_type,
                child_count,
                init_index,
            },
        )));
        for c in child_nodes.into_iter().rev() {
            self.tasks.push(JavaLowerTask::Expr(c));
        }
    }

    pub(super) fn step_finish_new_array(&mut self, state: NewArrayLowerState) {
        let start = self.exprs.len() - state.child_count;
        let mut dimensions = Vec::with_capacity(state.child_count);
        let mut initializer = None;
        for (i, id) in self.exprs.drain(start..).enumerate() {
            if state.init_index == Some(i) {
                initializer = Some(id);
            } else {
                dimensions.push(id);
            }
        }
        let mut written = vlie_item_tree::java_dimensions(state.node.children_with_tokens());
        if dimensions.is_empty() && initializer.is_none() {
            written.pop();
        }
        let sized = dimensions.len().min(written.len());
        let element_type = vlie_item_tree::java_array_of(state.element_type, &written[sized..]);
        written.truncate(sized);
        let creation = self.ctx.alloc_expr_with_ptr(
            Expr::ArrayNew {
                element_type,
                dimensions: dimensions.into_boxed_slice(),
                initializer,
            },
            &state.node,
        );
        if written.iter().any(|annotations| !annotations.is_empty()) {
            self.ctx
                .source_map
                .dimension_annotations
                .insert(creation, written.into_boxed_slice());
        }
        self.exprs.push(creation);
    }

    pub(super) fn start_array_init_expr(&mut self, node: SyntaxNode) {
        let children: Vec<SyntaxNode> = node.children().collect();
        let count = children.len();
        self.tasks
            .push(JavaLowerTask::FinishArrayInit { node, count });
        for c in children.into_iter().rev() {
            self.tasks.push(JavaLowerTask::Expr(c));
        }
    }

    pub(super) fn step_finish_array_init(&mut self, node: &SyntaxNode, count: usize) {
        let start = self.exprs.len() - count;
        let elements: Box<[ExprId<'db>]> = self.exprs.drain(start..).collect();
        let id = self.ctx.alloc_expr_with_ptr(
            Expr::ArrayInit {
                element_type: None,
                elements,
            },
            node,
        );
        self.exprs.push(id);
    }

    pub(super) fn start_lambda_expr(&mut self, node: &SyntaxNode) {
        self.ctx.push_scope(ScopeKind::Lambda);
        let param_nodes: Vec<SyntaxNode> = LambdaExpr::cast(node.clone())
            .and_then(|l| l.param_list())
            .map(|pl| pl.params().map(|p| p.syntax().clone()).collect())
            .unwrap_or_default();
        let mut ann_exprs = Vec::new();
        for param in &param_nodes {
            ann_exprs.extend(annotations::java_exprs_on(param));
        }
        if !ann_exprs.is_empty() {
            self.tasks.push(JavaLowerTask::LambdaAfterAnn(node.clone()));
            self.push_java_ann_exprs(ann_exprs);
            return;
        }
        self.continue_lambda_expr(node);
    }

    pub(super) fn continue_lambda_expr(&mut self, node: &SyntaxNode) {
        let param_nodes: Vec<SyntaxNode> = LambdaExpr::cast(node.clone())
            .and_then(|l| l.param_list())
            .map(|pl| pl.params().map(|p| p.syntax().clone()).collect())
            .unwrap_or_default();
        let mixed = lambda_params_are_mixed(&param_nodes);
        let params: Box<[PatId<'db>]> = param_nodes
            .iter()
            .map(|p| match node_ident_text(p) {
                Some(_) if !(mixed && !lambda_param_has_type(p)) => lower_param(self.ctx, p),
                _ => self.ctx.alloc_pat_with_ptr(crate::Pat::Missing, p),
            })
            .collect();
        let param_types: Box<[Option<TypeRef>]> = param_nodes
            .iter()
            .map(|p| {
                let declared = java_type_ref(&p.children().find(|c| is_java_type(c.kind()))?);
                let declared =
                    vlie_item_tree::java_variable_arity(&declared, p).unwrap_or(declared);
                Some(vlie_item_tree::java_trailing_dimensions(declared, p))
            })
            .collect();

        let body_node = node
            .children()
            .find(|c| !matches!(c.kind(), SyntaxKind::PARAM_LIST | SyntaxKind::PARAM));

        let state = Box::new(LambdaLowerState {
            node: node.clone(),
            params,
            param_types,
        });
        if let Some(body) = body_node {
            self.tasks.push(JavaLowerTask::FinishLambda(state));
            self.tasks.push(JavaLowerTask::ExprOrBlock(body));
        } else {
            let absent = self.ctx.absent_expr(node);
            self.exprs.push(absent);
            self.step_finish_lambda(*state);
        }
    }

    pub(super) fn step_finish_lambda(&mut self, state: LambdaLowerState<'db>) {
        let body = self.pop_expr();
        let result = self.ctx.alloc_expr_with_ptr(
            Expr::Lambda {
                params: state.params,
                param_types: state.param_types,
                return_type: None,
                body,
                label: None,
                signature: None,
            },
            &state.node,
        );
        self.ctx.pop_scope();
        self.exprs.push(result);
    }

    pub(super) fn start_method_ref_expr(&mut self, node: SyntaxNode) {
        let first = selection_qualifier(&node, SyntaxKind::COLON_COLON);
        let is_ctor = node
            .children_with_tokens()
            .skip_while(|c| c.kind() != SyntaxKind::COLON_COLON)
            .any(|c| c.kind() == SyntaxKind::NEW_KW);
        let wrapped_type = first.as_ref().and_then(|first| {
            (first.kind() == SyntaxKind::NAME_EXPR)
                .then(|| first.children().find(|c| is_java_type(c.kind())))
                .flatten()
        });
        let type_ref = if let Some(qualifier) = wrapped_type {
            Some(java_type_ref(&qualifier))
        } else if let Some(first) = first {
            if is_java_type(first.kind()) {
                Some(java_type_ref(&first))
            } else if let Some(prim) = primitive_name_expr_type_ref(&first) {
                Some(prim)
            } else if is_ctor
                && is_pure_name_chain(&first)
                && let Some(mut class) = vlie_item_tree::java_named_type(&first)
            {
                if let TypeRef::Named { nullable, .. } = class.unannotated_mut() {
                    *nullable = vlie_type_model::Nullability::NotNull;
                }
                Some(class)
            } else {
                self.tasks.push(JavaLowerTask::FinishMethodRef { node });
                self.tasks.push(JavaLowerTask::Expr(first));
                return;
            }
        } else {
            None
        };
        let id = self.finish_method_ref_with(&node, None, type_ref);
        self.exprs.push(id);
    }

    pub(super) fn step_finish_method_ref(&mut self, node: &SyntaxNode) {
        let receiver = self.pop_expr();
        let id = self.finish_method_ref_with(node, Some(receiver), None);
        self.exprs.push(id);
    }

    fn finish_method_ref_with(
        &mut self,
        node: &SyntaxNode,
        receiver: Option<ExprId<'db>>,
        type_ref: Option<TypeRef>,
    ) -> ExprId<'db> {
        let method_name = node_ident_text(node).unwrap_or_else(|| {
            let is_ctor = node
                .children_with_tokens()
                .skip_while(|c| c.kind() != SyntaxKind::COLON_COLON)
                .any(|c| c.kind() == SyntaxKind::NEW_KW);
            if is_ctor {
                SmolStr::new_inline("new")
            } else {
                SmolStr::new_static(crate::MISSING_NAME)
            }
        });
        let type_args = node
            .children_with_tokens()
            .skip_while(|c| c.kind() != SyntaxKind::COLON_COLON)
            .filter_map(|c| c.into_node())
            .find(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
            .map(|l| vlie_item_tree::java_type_arg_list(&l).into_boxed_slice())
            .unwrap_or_default();
        self.ctx.alloc_expr_with_ptr(
            Expr::MethodRef {
                receiver,
                type_ref,
                method_name,
                type_args,
            },
            node,
        )
    }
}

/// Where the first empty pair of brackets of an array creation starts.
fn first_empty_brackets(creation: &SyntaxNode) -> Option<rowan::TextSize> {
    let mut opened = None;
    for element in creation.children_with_tokens() {
        match element.kind() {
            SyntaxKind::L_BRACKET => opened = Some(element.text_range().start()),
            SyntaxKind::R_BRACKET if opened.is_some() => return opened,
            kind if kind.is_trivia() => {}
            _ => opened = None,
        }
    }
    None
}
