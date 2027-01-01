// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Call, lambda, function-literal, object-literal, and parameter lowering
//! steps for [`KtLowerDriver`].

use smol_str::SmolStr;
use vlie_item_tree::TypeRef;
use vlie_parse_queries::ast::kotlin::{HasParams, KtParamList};
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

use super::{
    CallReceiverMode, KtCallState, KtFunState, KtLambdaState, KtLowerDriver, KtLowerTask,
    KtObjectLiteralState,
};
use crate::lower::lower_kotlin::expr::{
    call_type_args, lower_kt_lambda_param, record_member_name, record_supertype_name, selector_name,
};
use crate::lower::lower_kotlin::kind::{is_kt_type, kt_type_after_colon, kt_type_ref};
use crate::lower::lower_kotlin::{
    alloc_param_binding_pat, function_signature, lower_context_params, lower_param_types, members,
    param_default_node, param_list_end, record_brace, significant_range, states_return_type,
};
use crate::lower::{
    child_node, kt_value_arg_expr, kt_value_arg_name, node_ident_range, node_ident_text,
};
use crate::{ConventionSiteKind, Expr, ExprId, PatId, StmtId};

impl<'db> KtLowerDriver<'_, 'db> {
    pub(super) fn start_call_expr(&mut self, node: &SyntaxNode) {
        let callee_node = node.children().next();
        let find_trailing_lambda = |n: &SyntaxNode| {
            n.children().skip(1).find(|c| {
                let mut lambda = c.clone();
                while matches!(
                    lambda.kind(),
                    SyntaxKind::KT_ANNOTATED_EXPR | SyntaxKind::KT_LABELED_EXPR
                ) {
                    let Some(inner) = lambda.last_child() else {
                        return false;
                    };
                    lambda = inner;
                }
                lambda.kind() == SyntaxKind::KT_LAMBDA_EXPR
            })
        };
        let own_arg_list = child_node(node, SyntaxKind::KT_VALUE_ARG_LIST);
        let own_lambda = find_trailing_lambda(node);
        let flattened_inner = callee_node.as_ref().filter(|callee| {
            own_arg_list.is_none()
                && own_lambda.is_some()
                && callee.kind() == SyntaxKind::KT_CALL_EXPR
                && child_node(callee, SyntaxKind::KT_VALUE_ARG_LIST).is_some()
                && find_trailing_lambda(callee).is_none()
        });
        let (target_node, arg_list_node) = match flattened_inner {
            Some(inner) => (
                inner.children().next(),
                child_node(inner, SyntaxKind::KT_VALUE_ARG_LIST),
            ),
            None => (callee_node.clone(), own_arg_list),
        };
        let type_args = call_type_args(node, flattened_inner, target_node.as_ref());

        // Iteratively unwrap bare type-arg `KT_CALL_EXPR`s (`f<T> { }`).
        let mut unwrapped = target_node.clone();
        while let Some(callee) = unwrapped.as_ref() {
            if callee.kind() == SyntaxKind::KT_CALL_EXPR
                && child_node(callee, SyntaxKind::KT_VALUE_ARG_LIST).is_none()
            {
                unwrapped = callee.children().next();
            } else {
                break;
            }
        }

        let value_args: Vec<(Option<SyntaxNode>, SyntaxNode, Option<SmolStr>)> = arg_list_node
            .into_iter()
            .flat_map(|list| list.children())
            .filter(|c| c.kind() == SyntaxKind::KT_VALUE_ARG)
            .map(|arg| {
                (
                    kt_value_arg_expr(&arg),
                    arg.clone(),
                    kt_value_arg_name(&arg),
                )
            })
            .collect();

        let unnamed = |callee: &SyntaxNode| {
            significant_range(callee).map(|range| (range, ConventionSiteKind::Unnamed))
        };

        let mut state = Box::new(KtCallState {
            node: node.clone(),
            target_node,
            method_name: SmolStr::new_inline("invoke"),
            site: None,
            type_args,
            dot_function: None,
            is_safe: false,
            receiver: None,
            leading_argument: None,
            safe_on: None,
            value_args,
            has_trailing_lambda: own_lambda.is_some(),
            trailing_lambda: own_lambda,
        });

        match unwrapped {
            None => {
                let absent = self.ctx.absent_expr(node);
                state.receiver = Some(absent);
                self.push_call_args_and_finish(state);
            }
            Some(callee) if callee.kind() == SyntaxKind::KT_NAME_EXPR => {
                match node_ident_text(&callee) {
                    Some(name) => {
                        state.method_name = name;
                        state.site = node_ident_range(&callee)
                            .map(|range| (range, ConventionSiteKind::ValueCall));
                    }
                    None => {
                        state.method_name = SmolStr::new_inline("invoke");
                        state.site = unnamed(&callee);
                    }
                }
                self.push_call_args_and_finish(state);
            }
            Some(callee)
                if matches!(
                    callee.kind(),
                    SyntaxKind::KT_DOT_EXPR | SyntaxKind::KT_SAFE_ACCESS_EXPR
                ) =>
            {
                let is_safe = callee.kind() == SyntaxKind::KT_SAFE_ACCESS_EXPR;
                let mut children = callee.children();
                let base = children.next();
                let function = children.find(|c| {
                    matches!(
                        c.kind(),
                        SyntaxKind::KT_PAREN_EXPR | SyntaxKind::KT_LAMBDA_EXPR
                    )
                });
                state.is_safe = is_safe;
                if function.is_some() {
                    state.method_name = SmolStr::new_inline("invoke");
                    state.site = unnamed(&callee);
                    state.dot_function = function;
                } else {
                    match selector_name(&callee) {
                        Some((name, range)) => {
                            state.method_name = name;
                            state.site = Some((range, ConventionSiteKind::ValueCall));
                        }
                        None => {
                            state.method_name = SmolStr::new_inline("invoke");
                            state.site = unnamed(&callee);
                        }
                    }
                }
                self.tasks.push(KtLowerTask::CallAfterReceiver {
                    state,
                    mode: CallReceiverMode::DotOrSafe,
                });
                self.push_expr_or_absent(base, node);
            }
            Some(callee) => {
                state.method_name = SmolStr::new_inline("invoke");
                state.site = unnamed(&callee);
                self.tasks.push(KtLowerTask::CallAfterReceiver {
                    state,
                    mode: CallReceiverMode::SimpleExpr,
                });
                self.tasks.push(KtLowerTask::Expr(callee));
            }
        }
    }

    pub(super) fn step_call_after_receiver(
        &mut self,
        mut state: Box<KtCallState<'db>>,
        mode: CallReceiverMode,
    ) {
        let base = self.pop_expr();
        match mode {
            CallReceiverMode::SimpleExpr => {
                state.receiver = Some(base);
                self.push_call_args_and_finish(state);
            }
            CallReceiverMode::DotOrSafe => {
                state.safe_on = state.is_safe.then_some(base);
                if let Some(func_node) = state.dot_function.take() {
                    state.receiver = Some(base); // temporarily hold `base` until `CallAfterDotFn`
                    self.tasks.push(KtLowerTask::CallAfterDotFn(state));
                    self.tasks.push(KtLowerTask::Expr(func_node));
                } else {
                    state.receiver = Some(base);
                    self.push_call_args_and_finish(state);
                }
            }
        }
    }

    pub(super) fn step_call_after_dot_fn(&mut self, mut state: Box<KtCallState<'db>>) {
        let function = self.pop_expr();
        let base = state
            .receiver
            .expect("invariant: base stored in CallAfterReceiver");
        let argument = if state.is_safe {
            self.ctx.alloc_expr(Expr::NotNullAssert(base), None)
        } else {
            base
        };
        state.receiver = Some(function);
        state.leading_argument = Some(argument);
        self.push_call_args_and_finish(state);
    }

    fn push_call_args_and_finish(&mut self, mut state: Box<KtCallState<'db>>) {
        let trailing = state.trailing_lambda.take();
        let args: Vec<(Option<SyntaxNode>, SyntaxNode)> = state
            .value_args
            .iter()
            .map(|(expr_opt, arg_node, _)| (expr_opt.clone(), arg_node.clone()))
            .collect();
        self.tasks.push(KtLowerTask::FinishCall(state));
        if let Some(lambda) = trailing {
            self.tasks.push(KtLowerTask::Expr(lambda));
        }
        for (expr_opt, arg_node) in args.into_iter().rev() {
            self.push_expr_or_absent(expr_opt, &arg_node);
        }
    }

    pub(super) fn step_finish_call(&mut self, state: KtCallState<'db>) {
        let trailing_expr = state.has_trailing_lambda.then(|| self.pop_expr());
        let val_count = state.value_args.len();
        let start = self.exprs.len() - val_count;
        let mut args: Vec<ExprId<'db>> = self.exprs.drain(start..).collect();
        let mut arg_names: Vec<Option<SmolStr>> = state
            .value_args
            .into_iter()
            .map(|(_, _, name)| name)
            .collect();

        if let Some(argument) = state.leading_argument {
            args.insert(0, argument);
            arg_names.insert(0, None);
        }
        if let Some(trailing) = trailing_expr {
            args.push(trailing);
            arg_names.push(None);
        }

        if let Some(receiver_id) = state.safe_on {
            let call = self.ctx.alloc_expr_reported_at(
                Expr::Call {
                    receiver: state.receiver,
                    method_name: state.method_name,
                    args: args.into_boxed_slice(),
                    arg_names: arg_names.into_boxed_slice(),
                    type_args: state.type_args,
                    outer: None,
                },
                &state.node,
            );
            if state.has_trailing_lambda {
                self.ctx.source_map.trailing_lambda_calls.insert(call);
            }
            record_member_name(self.ctx, call, state.target_node.as_ref());
            if let Some((range, kind)) = state.site {
                self.ctx.record_convention_site(call, range, kind);
            }
            let safe = self.ctx.alloc_expr_with_ptr(
                Expr::SafeCall {
                    receiver: receiver_id,
                    call,
                },
                &state.node,
            );
            self.exprs.push(safe);
            return;
        }

        let call = self.ctx.alloc_expr_with_ptr(
            Expr::Call {
                receiver: state.receiver,
                method_name: state.method_name,
                args: args.into_boxed_slice(),
                arg_names: arg_names.into_boxed_slice(),
                type_args: state.type_args,
                outer: None,
            },
            &state.node,
        );
        if state.has_trailing_lambda {
            self.ctx.source_map.trailing_lambda_calls.insert(call);
        }
        record_member_name(self.ctx, call, state.target_node.as_ref());
        if let Some((range, kind)) = state.site {
            self.ctx.record_convention_site(call, range, kind);
        }
        self.exprs.push(call);
    }

    pub(super) fn start_lambda_expr(&mut self, node: SyntaxNode) {
        let label = self.ctx.pending_label.take();
        self.ctx.push_scope(crate::scopes::ScopeKind::Lambda);
        let mut destructure_stmts: Vec<StmtId<'db>> = Vec::new();
        let lowered_params: Vec<(PatId<'db>, Option<TypeRef>)> =
            child_node(&node, SyntaxKind::KT_LAMBDA_PARAM_LIST)
                .map(|pl| {
                    pl.children()
                        .filter(|c| c.kind() == SyntaxKind::KT_LAMBDA_PARAM)
                        .enumerate()
                        .map(|(i, p)| {
                            lower_kt_lambda_param(self.ctx, &p, i, &mut destructure_stmts)
                        })
                        .collect()
                })
                .unwrap_or_default();
        let params: Box<[PatId<'db>]> = lowered_params.iter().map(|(pat, _)| *pat).collect();
        let param_types: Box<[Option<TypeRef>]> =
            lowered_params.into_iter().map(|(_, ty)| ty).collect();
        let body_block = child_node(&node, SyntaxKind::KT_BLOCK);

        if destructure_stmts.is_empty() {
            let state = Box::new(KtLambdaState {
                node: node.clone(),
                label,
                params,
                param_types,
                destructure_stmts,
                body_block: None,
            });
            self.tasks.push(KtLowerTask::FinishLambda(state));
            if let Some(b) = body_block {
                self.tasks.push(KtLowerTask::Block(b));
            } else if let Some(error) = child_node(&node, SyntaxKind::ERROR) {
                self.tasks.push(KtLowerTask::Expr(error));
            } else {
                self.tasks.push(KtLowerTask::AbsentExpr(node));
            }
        } else if let Some(b) = body_block {
            let state = Box::new(KtLambdaState {
                node,
                label,
                params,
                param_types,
                destructure_stmts,
                body_block: Some(b.clone()),
            });
            self.tasks
                .push(KtLowerTask::FinishLambdaDestructured(state));
            self.tasks.push(KtLowerTask::BlockContents(b));
        } else {
            let tail = match child_node(&node, SyntaxKind::ERROR) {
                Some(error) => self.ctx.alloc_expr_with_ptr(Expr::Missing, &error),
                None => self.ctx.absent_expr(&node),
            };
            let body = self.ctx.alloc_expr(
                Expr::Block {
                    stmts: destructure_stmts.into_boxed_slice(),
                    tail: Some(tail),
                    label: None,
                },
                None,
            );
            let id = self.ctx.alloc_expr_with_ptr(
                Expr::Lambda {
                    params,
                    param_types,
                    return_type: None,
                    body,
                    label,
                    signature: None,
                },
                &node,
            );
            self.ctx.pop_scope();
            self.exprs.push(id);
        }
    }

    pub(super) fn step_finish_lambda(&mut self, state: KtLambdaState<'db>) {
        let body = self.pop_expr();
        let id = self.ctx.alloc_expr_with_ptr(
            Expr::Lambda {
                params: state.params,
                param_types: state.param_types,
                return_type: None,
                body,
                label: state.label,
                signature: None,
            },
            &state.node,
        );
        self.ctx.pop_scope();
        self.exprs.push(id);
    }

    pub(super) fn step_finish_lambda_destructured(&mut self, mut state: KtLambdaState<'db>) {
        let mut stmts = self
            .stmts
            .pop()
            .expect("invariant: BlockContents produces stmts buffer");
        let tail = self
            .last_tail
            .take()
            .expect("invariant: BlockContents records tail");
        state.destructure_stmts.append(&mut stmts);
        let b = state
            .body_block
            .as_ref()
            .expect("invariant: FinishLambdaDestructured has body_block");
        let body = self.ctx.alloc_expr_with_ptr(
            Expr::Block {
                stmts: state.destructure_stmts.into_boxed_slice(),
                tail,
                label: None,
            },
            b,
        );
        record_brace(self.ctx, body, b);
        let id = self.ctx.alloc_expr_with_ptr(
            Expr::Lambda {
                params: state.params,
                param_types: state.param_types,
                return_type: None,
                body,
                label: state.label,
                signature: None,
            },
            &state.node,
        );
        self.ctx.pop_scope();
        self.exprs.push(id);
    }

    pub(super) fn start_fun_as_lambda(&mut self, node: SyntaxNode, is_expr_position: bool) {
        let label = self.ctx.pending_label.take();
        let return_type = kt_type_after_colon(&node);
        self.ctx.push_scope(crate::scopes::ScopeKind::Lambda);
        let outer_defaults = self.ctx.param_defaults.len();
        let context_params = lower_context_params(self.ctx, &node);
        let param_nodes: Vec<SyntaxNode> = child_node(&node, SyntaxKind::KT_PARAM_LIST)
            .and_then(KtParamList::cast)
            .map(|pl| pl.params().map(|p| p.syntax().clone()).collect())
            .unwrap_or_default();
        let param_types = lower_param_types(&node);
        let has_expression_body = node
            .children_with_tokens()
            .any(|c| c.kind() == SyntaxKind::EQ);
        let state = Box::new(KtFunState {
            node,
            label,
            return_type,
            outer_defaults,
            param_nodes,
            param_index: 0,
            params: Vec::new(),
            context_params,
            param_types,
            has_expression_body,
            is_expr_position,
            signature: None,
        });
        self.step_fun_params(state);
    }

    fn step_fun_params(&mut self, mut state: Box<KtFunState<'db>>) {
        while state.param_index < state.param_nodes.len() {
            let param_node = state.param_nodes[state.param_index].clone();
            state.param_index += 1;
            let (pat, default_node) = self.alloc_param_binding(&param_node);
            state.params.push(pat);
            if let Some(default) = default_node {
                self.tasks
                    .push(KtLowerTask::FunAfterParamDefault { state, pat });
                self.tasks.push(KtLowerTask::Expr(default));
                return;
            }
        }
        let param_defaults = self.ctx.param_defaults.split_off(state.outer_defaults);
        state.signature = function_signature(
            &state.node,
            &state.params,
            std::mem::take(&mut state.context_params),
            param_defaults,
        );
        self.enter_fun_body(state);
    }

    pub(super) fn step_fun_after_param_default(
        &mut self,
        state: Box<KtFunState<'db>>,
        pat: PatId<'db>,
    ) {
        let default = self.pop_expr();
        self.ctx.param_defaults.push((pat, default));
        self.step_fun_params(state);
    }

    fn enter_fun_body(&mut self, state: Box<KtFunState<'db>>) {
        let node = state.node.clone();
        if let Some(stub) = child_node(&node, SyntaxKind::EXPRESSION_BODY_STUB) {
            self.tasks.push(KtLowerTask::FinishFun(state));
            let child = stub.children().next();
            self.push_expr_or_absent(child, &stub);
            return;
        }
        if state.has_expression_body {
            let mut after_eq = false;
            for child in node.children_with_tokens() {
                match child {
                    rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::EQ => after_eq = true,
                    rowan::NodeOrToken::Node(n) if after_eq => {
                        self.tasks.push(KtLowerTask::FinishFun(state));
                        self.tasks.push(KtLowerTask::Expr(n));
                        return;
                    }
                    _ => {}
                }
            }
            let absent = self.ctx.absent_expr(&node);
            self.exprs.push(absent);
            self.step_finish_fun(*state);
            return;
        }
        if let Some(block) = child_node(&node, SyntaxKind::KT_BLOCK) {
            self.tasks.push(KtLowerTask::FinishFun(state));
            self.tasks.push(KtLowerTask::Block(block));
            return;
        }
        if let Some(error) = node
            .children()
            .find(|child| child.kind() == SyntaxKind::ERROR)
        {
            let missing = self.ctx.alloc_expr_with_ptr(Expr::Missing, &error);
            self.exprs.push(missing);
            self.step_finish_fun(*state);
            return;
        }
        let empty = self.ctx.alloc_expr_with_ptr(
            Expr::Block {
                stmts: Box::new([]),
                tail: None,
                label: None,
            },
            &node,
        );
        self.exprs.push(empty);
        self.step_finish_fun(*state);
    }

    pub(super) fn step_finish_fun(&mut self, state: KtFunState<'db>) {
        let body = self.pop_expr();
        let result = self.ctx.alloc_expr_with_ptr(
            Expr::Lambda {
                params: state.params.into_boxed_slice(),
                param_types: state.param_types,
                return_type: state.return_type,
                body,
                label: state.label,
                signature: state.signature,
            },
            &state.node,
        );
        self.ctx.source_map.local_funs.insert(result);
        if state.has_expression_body && !states_return_type(&state.node) {
            self.ctx
                .source_map
                .implicit_return_funs
                .insert(result, param_list_end(&state.node));
        }
        self.ctx.pop_scope();
        if state.is_expr_position {
            self.ctx.source_map.block_braces.remove(&body);
        }
        self.exprs.push(result);
    }

    pub(super) fn alloc_param_binding(
        &mut self,
        node: &SyntaxNode,
    ) -> (PatId<'db>, Option<SyntaxNode>) {
        (
            alloc_param_binding_pat(self.ctx, node),
            param_default_node(node),
        )
    }

    pub(super) fn start_object_literal(&mut self, node: SyntaxNode) {
        let specifiers: Vec<SyntaxNode> = child_node(&node, SyntaxKind::KT_SUPER_TYPE_LIST)
            .map(|list| {
                list.children()
                    .filter(|c| c.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
                    .collect()
            })
            .unwrap_or_default();
        let class_at = specifiers
            .iter()
            .position(|s| child_node(s, SyntaxKind::KT_VALUE_ARG_LIST).is_some())
            .unwrap_or(0);
        let type_of = |spec: &SyntaxNode| {
            spec.children()
                .find(|c| is_kt_type(c.kind()))
                .map(|t| kt_type_ref(&t))
                .unwrap_or(TypeRef::Error)
        };
        let base_type = specifiers
            .get(class_at)
            .map(type_of)
            .unwrap_or(TypeRef::Error);
        let other_supertypes: Box<[TypeRef]> = specifiers
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != class_at)
            .map(|(_, spec)| type_of(spec))
            .collect();
        let args_list = specifiers
            .get(class_at)
            .and_then(|spec| child_node(spec, SyntaxKind::KT_VALUE_ARG_LIST));
        let arg_items: Vec<(Option<SyntaxNode>, SyntaxNode)> = args_list
            .into_iter()
            .flat_map(|list| list.children())
            .filter(|c| c.kind() == SyntaxKind::KT_VALUE_ARG)
            .map(|arg| (kt_value_arg_expr(&arg), arg))
            .collect();
        let arg_count = arg_items.len();
        let state = Box::new(KtObjectLiteralState {
            superclass: specifiers.get(class_at).cloned(),
            class_body: child_node(&node, SyntaxKind::KT_CLASS_BODY),
            node,
            base_type,
            other_supertypes,
            arg_count,
        });
        self.tasks.push(KtLowerTask::FinishObjectLiteral(state));
        for (expr_opt, arg_node) in arg_items.into_iter().rev() {
            self.push_expr_or_absent(expr_opt, &arg_node);
        }
    }

    pub(super) fn step_finish_object_literal(&mut self, state: KtObjectLiteralState) {
        let start = self.exprs.len() - state.arg_count;
        let args: Box<[ExprId<'db>]> = self.exprs.drain(start..).collect();
        if let Some(class_body) = state.class_body.as_ref() {
            self.ctx.record_unlowered_capture_names(class_body);
        }
        let (methods, bodies) = members::inner_bodies(&state.node, state.class_body.as_ref());
        let anon_index = self.ctx.anonymous_classes.len() as u32;
        let anonymous_type_id = self.ctx.alloc_anonymous_class(
            state.base_type.clone(),
            state.other_supertypes,
            false,
            &state.node,
            methods,
            bodies,
        );
        let ann_args = state
            .class_body
            .as_ref()
            .map(|class_body| {
                members::register_member_types(self.ctx, class_body, None, Some(anon_index))
            })
            .unwrap_or_default();
        let creation = self.ctx.alloc_expr_with_ptr(
            Expr::NewAnonymous {
                base_type: state.base_type,
                args,
                type_args: Box::new([]),
                anonymous_type_id,
                outer: None,
            },
            &state.node,
        );
        if let Some(superclass) = state.superclass.as_ref() {
            record_supertype_name(self.ctx, creation, superclass);
        }
        self.exprs.push(creation);
        if !ann_args.is_empty() {
            self.push_kotlin_ann_args(ann_args);
        }
    }
}
