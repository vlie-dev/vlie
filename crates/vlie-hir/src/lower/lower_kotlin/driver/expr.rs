// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Expression lowering steps for [`KtLowerDriver`].

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_def::TypeRef;
use vlie_parser::SyntaxNode;

use super::{
    KtAnnotatedState, KtAnnotationEntryArgs, KtBinaryChainState, KtLowerDriver, KtLowerTask,
    KtPostfixKind, KtStringTemplateState, KtUnaryKind,
};
use crate::lower::left_spine;
use crate::lower::lower_kotlin::expr::{
    generic_type_operand, lower_kt_literal_expr, lower_kt_name_expr, named_type_operand,
    record_member_name,
};
use crate::lower::lower_kotlin::kind::{
    detect_kt_in_op, is_kt_type, kt_binary_op, kt_compound_assign_op, kt_type_ref,
};
use crate::lower::{child_node, child_nodes, kt_value_arg_expr, node_ident_range, node_ident_text};
use crate::source_map::{ConventionSiteKind, CstPtr};
use crate::{AnnotationRef, ClassRefTarget, Expr, ExprId, Literal, LiteralKind, UnaryOp};

impl<'db> KtLowerDriver<'_, 'db> {
    pub(super) fn step_expr(&mut self, mut node: SyntaxNode) {
        while node.kind() == SyntaxKind::KT_PAREN_EXPR {
            match node.children().next() {
                Some(child) => node = child,
                None => {
                    let id = self.ctx.absent_expr(&node);
                    self.exprs.push(id);
                    return;
                }
            }
        }

        match node.kind() {
            SyntaxKind::KT_LITERAL_EXPR => {
                let id = lower_kt_literal_expr(self.ctx, &node);
                self.exprs.push(id);
            }
            SyntaxKind::KT_NAME_EXPR => {
                let id = lower_kt_name_expr(self.ctx, &node);
                self.exprs.push(id);
            }
            SyntaxKind::KT_THIS_EXPR => {
                let qualifier = node_ident_text(&node);
                let id = self
                    .ctx
                    .alloc_expr_with_ptr(Expr::This { qualifier }, &node);
                self.exprs.push(id);
            }
            SyntaxKind::KT_SUPER_EXPR => {
                let qualifier = child_node(&node, SyntaxKind::KT_NAME_REF)
                    .and_then(|label| node_ident_text(&label));
                let supertype = node
                    .children()
                    .find(|c| is_kt_type(c.kind()))
                    .map(|t| kt_type_ref(&t));
                let id = self.ctx.alloc_expr_with_ptr(
                    Expr::Super {
                        qualifier,
                        supertype,
                    },
                    &node,
                );
                self.exprs.push(id);
            }
            SyntaxKind::KT_BINARY_EXPR => self.start_binary_expr(&node),
            SyntaxKind::KT_ASSIGNMENT_STMT => self.start_assign_stmt(&node),
            SyntaxKind::KT_IN_EXPR => self.start_in_expr(&node),
            SyntaxKind::KT_UNARY_EXPR => self.start_unary_expr(&node),
            SyntaxKind::KT_POSTFIX_EXPR => self.start_postfix_expr(&node),
            SyntaxKind::KT_AS_EXPR => self.start_as_expr(&node),
            SyntaxKind::KT_IS_EXPR => self.start_is_expr(&node),
            SyntaxKind::KT_ELVIS_EXPR => self.start_elvis_expr(&node),
            SyntaxKind::KT_INFIX_EXPR => self.start_infix_expr(&node),
            SyntaxKind::KT_CALL_EXPR => self.start_call_expr(&node),
            SyntaxKind::KT_DOT_EXPR => self.start_dot_expr(node),
            SyntaxKind::KT_SAFE_ACCESS_EXPR => self.start_safe_access_expr(&node),
            SyntaxKind::KT_INDEX_EXPR => self.start_index_expr(&node),
            SyntaxKind::KT_LAMBDA_EXPR => self.start_lambda_expr(node),
            SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_ANONYMOUS_FUN_EXPR => {
                self.start_fun_as_lambda(node, true);
            }
            SyntaxKind::KT_IF_EXPR => self.start_if_expr(&node),
            SyntaxKind::KT_WHEN_EXPR => self.start_when_expr(node),
            SyntaxKind::KT_TRY_EXPR => self.start_try_expr(node),
            SyntaxKind::KT_JUMP_EXPR => self.start_jump_expr(node),
            SyntaxKind::KT_OBJECT_LITERAL => self.start_object_literal(node),
            SyntaxKind::KT_CALLABLE_REF => self.start_callable_ref(node),
            SyntaxKind::KT_STRING_TEMPLATE_EXPR => self.start_string_template(node),
            SyntaxKind::KT_LABELED_EXPR => self.start_labeled_expr(node),
            SyntaxKind::KT_ANNOTATED_EXPR => self.start_annotated_expr(&node),
            SyntaxKind::KT_SPREAD_EXPR => self.start_spread_expr(&node),
            SyntaxKind::KT_RANGE_EXPR => self.start_range_expr(&node),
            SyntaxKind::KT_COLLECTION_LITERAL_EXPR => self.start_collection_literal(node),
            SyntaxKind::KT_BLOCK => self.start_block(node, true, None),
            SyntaxKind::KT_FOR_STMT => self.start_for_stmt(&node),
            SyntaxKind::KT_WHILE_STMT => self.start_while_stmt(&node),
            SyntaxKind::ERROR => {
                let id = self.ctx.alloc_expr_with_ptr(Expr::Missing, &node);
                self.exprs.push(id);
            }
            SyntaxKind::KT_CLASS_DECL
            | SyntaxKind::KT_OBJECT_DECL
            | SyntaxKind::KT_TYPEALIAS_DECL
            | SyntaxKind::KT_PROPERTY_DECL => {
                self.ctx.record_unlowered_capture_names(&node);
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
            _ => {
                let id = self.ctx.alloc_expr_with_ptr(Expr::Missing, &node);
                self.exprs.push(id);
            }
        }
    }

    fn start_binary_expr(&mut self, node: &SyntaxNode) {
        let spine = left_spine(node, |n| {
            n.children_with_tokens()
                .filter_map(|it| it.into_token())
                .find_map(|t| kt_binary_op(t.kind()))
        });
        let Some((innermost, _)) = spine.last() else {
            let id = self.ctx.alloc_expr_with_ptr(Expr::Missing, node);
            self.exprs.push(id);
            return;
        };
        let lhs_child = innermost.children().next();
        let last_index = spine.len() - 1;
        let state = Box::new(KtBinaryChainState {
            spine,
            index: last_index,
        });
        if let Some(child) = lhs_child {
            self.tasks.push(KtLowerTask::BinaryChainStep(state));
            self.tasks.push(KtLowerTask::Expr(child));
        } else {
            let absent = self.ctx.absent_expr(&state.spine[last_index].0);
            self.exprs.push(absent);
            self.step_binary_chain(state);
        }
    }

    pub(super) fn step_binary_chain(&mut self, state: Box<KtBinaryChainState>) {
        let lhs = self.pop_expr();
        let link = &state.spine[state.index].0;
        let rhs_child = link.children().nth(1);
        if let Some(rhs_node) = rhs_child {
            self.tasks.push(KtLowerTask::BinaryAfterRhs { state, lhs });
            self.tasks.push(KtLowerTask::Expr(rhs_node));
        } else {
            let absent = self.ctx.absent_expr(link);
            self.exprs.push(absent);
            self.step_binary_after_rhs(state, lhs);
        }
    }

    pub(super) fn step_binary_after_rhs(
        &mut self,
        mut state: Box<KtBinaryChainState>,
        lhs: ExprId<'db>,
    ) {
        let rhs = self.pop_expr();
        let (ref link, op) = state.spine[state.index];
        let id = self
            .ctx
            .alloc_expr_with_ptr(Expr::BinaryOp { lhs, rhs, op }, link);
        self.exprs.push(id);
        if state.index > 0 {
            state.index -= 1;
            self.tasks.push(KtLowerTask::BinaryChainStep(state));
        }
    }

    pub(super) fn start_assign_stmt(&mut self, node: &SyntaxNode) {
        let mut children = node.children();
        let target = children.next();
        let value = children.next();
        self.tasks
            .push(KtLowerTask::FinishAssign { node: node.clone() });
        self.push_expr_or_absent(value, node);
        self.push_expr_or_absent(target, node);
    }

    pub(super) fn step_finish_assign(&mut self, node: &SyntaxNode) {
        let value = self.pop_expr();
        let target = self.pop_expr();
        let compound = node
            .children_with_tokens()
            .filter_map(|it| it.into_token())
            .find_map(|t| kt_compound_assign_op(t.kind()));
        let expr = match compound {
            Some(op) => Expr::CompoundAssign { target, value, op },
            None => Expr::Assign { target, value },
        };
        let id = self.ctx.alloc_expr_with_ptr(expr, node);
        self.exprs.push(id);
    }

    fn start_in_expr(&mut self, node: &SyntaxNode) {
        let Some(op) = detect_kt_in_op(node) else {
            let id = self.ctx.alloc_expr_with_ptr(Expr::Missing, node);
            self.exprs.push(id);
            return;
        };
        let mut children = node.children();
        let lhs = children.next();
        let rhs = children.next();
        self.tasks.push(KtLowerTask::FinishBinary {
            node: node.clone(),
            op,
        });
        self.push_expr_or_absent(rhs, node);
        self.push_expr_or_absent(lhs, node);
    }

    fn start_unary_expr(&mut self, node: &SyntaxNode) {
        let is_pre_inc = node.children_with_tokens().any(
            |it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::PLUS_PLUS),
        );
        let is_pre_dec = node.children_with_tokens().any(
            |it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::MINUS_MINUS),
        );
        let kind = if is_pre_inc {
            KtUnaryKind::PreInc
        } else if is_pre_dec {
            KtUnaryKind::PreDec
        } else {
            let op = node.children_with_tokens().find_map(|it| match it {
                rowan::NodeOrToken::Token(t) => match t.kind() {
                    SyntaxKind::PLUS => Some(UnaryOp::Plus),
                    SyntaxKind::MINUS => Some(UnaryOp::Neg),
                    SyntaxKind::BANG => Some(UnaryOp::Not),
                    SyntaxKind::TILDE => Some(UnaryOp::BitNot),
                    _ => None,
                },
                _ => None,
            });
            let Some(op) = op else {
                let id = self.ctx.alloc_expr_with_ptr(Expr::Missing, node);
                self.exprs.push(id);
                return;
            };
            KtUnaryKind::Op(op)
        };
        let child = node.children().next();
        self.tasks.push(KtLowerTask::FinishUnary {
            node: node.clone(),
            kind,
        });
        self.push_expr_or_absent(child, node);
    }

    pub(super) fn step_finish_unary(&mut self, node: &SyntaxNode, kind: KtUnaryKind) {
        let operand = self.pop_expr();
        let expr = match kind {
            KtUnaryKind::PreInc => Expr::PreIncrement { target: operand },
            KtUnaryKind::PreDec => Expr::PreDecrement { target: operand },
            KtUnaryKind::Op(op) => Expr::UnaryOp { expr: operand, op },
        };
        let id = self.ctx.alloc_expr_with_ptr(expr, node);
        self.exprs.push(id);
    }

    fn start_postfix_expr(&mut self, node: &SyntaxNode) {
        let has_token = |kind: SyntaxKind| {
            node.children_with_tokens()
                .any(|it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == kind))
        };
        let kind = if has_token(SyntaxKind::BANG_BANG) {
            KtPostfixKind::NotNull
        } else if has_token(SyntaxKind::PLUS_PLUS) {
            KtPostfixKind::PostInc
        } else if has_token(SyntaxKind::MINUS_MINUS) {
            KtPostfixKind::PostDec
        } else {
            let id = self.ctx.alloc_expr_with_ptr(Expr::Missing, node);
            self.exprs.push(id);
            return;
        };
        let child = node.children().next();
        self.tasks.push(KtLowerTask::FinishPostfix {
            node: node.clone(),
            kind,
        });
        self.push_expr_or_absent(child, node);
    }

    pub(super) fn step_finish_postfix(&mut self, node: &SyntaxNode, kind: KtPostfixKind) {
        let operand = self.pop_expr();
        let expr = match kind {
            KtPostfixKind::NotNull => Expr::NotNullAssert(operand),
            KtPostfixKind::PostInc => Expr::PostIncrement { target: operand },
            KtPostfixKind::PostDec => Expr::PostDecrement { target: operand },
        };
        let id = self.ctx.alloc_expr_with_ptr(expr, node);
        self.exprs.push(id);
    }

    fn start_as_expr(&mut self, node: &SyntaxNode) {
        let mut children = node.children();
        let expr = children.next();
        let safe = node.children_with_tokens().any(
            |it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::KT_AS_SAFE_KW),
        );
        let target_type = children
            .find(|c| is_kt_type(c.kind()))
            .map(|t| kt_type_ref(&t))
            .unwrap_or(TypeRef::Error);
        self.tasks.push(KtLowerTask::FinishAs {
            node: node.clone(),
            target_type: Box::new(target_type),
            safe,
        });
        self.push_expr_or_absent(expr, node);
    }

    fn start_is_expr(&mut self, node: &SyntaxNode) {
        let mut children = node.children();
        let expr = children.next();
        let negated = node
            .children_with_tokens()
            .any(|it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::BANG));
        let target_type = children
            .find(|c| is_kt_type(c.kind()))
            .map(|t| kt_type_ref(&t))
            .unwrap_or(TypeRef::Error);
        self.tasks.push(KtLowerTask::FinishIs {
            node: node.clone(),
            target_type: Box::new(target_type),
            negated,
        });
        self.push_expr_or_absent(expr, node);
    }

    fn start_elvis_expr(&mut self, node: &SyntaxNode) {
        let mut children = node.children();
        let expr = children.next();
        let fallback = children.next();
        self.tasks
            .push(KtLowerTask::FinishElvis { node: node.clone() });
        self.push_expr_or_absent(fallback, node);
        self.push_expr_or_absent(expr, node);
    }

    fn start_infix_expr(&mut self, node: &SyntaxNode) {
        let mut children = node.children();
        let receiver = children.next();
        let arg = children.next();
        self.tasks
            .push(KtLowerTask::FinishInfix { node: node.clone() });
        self.push_expr_or_absent(arg, node);
        self.push_expr_or_absent(receiver, node);
    }

    pub(super) fn step_finish_infix(&mut self, node: &SyntaxNode) {
        let arg = self.pop_expr();
        let receiver = self.pop_expr();
        let method_name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("invoke"));
        let id = self.ctx.alloc_expr_with_ptr(
            Expr::Call {
                receiver: Some(receiver),
                method_name,
                args: Box::new([arg]),
                arg_names: Box::new([None]),
                type_args: Box::new([]),
                outer: None,
            },
            node,
        );
        if let Some(range) = node_ident_range(node) {
            self.ctx
                .record_convention_site(id, range, ConventionSiteKind::ValueCall);
        }
        self.exprs.push(id);
    }

    fn start_range_expr(&mut self, node: &SyntaxNode) {
        let mut children = node.children();
        let lhs = children.next();
        let rhs = children.next();
        self.tasks
            .push(KtLowerTask::FinishRange { node: node.clone() });
        self.push_expr_or_absent(rhs, node);
        self.push_expr_or_absent(lhs, node);
    }

    pub(super) fn step_finish_range(&mut self, node: &SyntaxNode) {
        let rhs = self.pop_expr();
        let lhs = self.pop_expr();
        let excludes_end = node
            .children_with_tokens()
            .any(|c| c.kind() == SyntaxKind::RANGE_UNTIL);
        let operator = if excludes_end {
            "rangeUntil"
        } else {
            "rangeTo"
        };
        let id = self.ctx.alloc_expr_with_ptr(
            Expr::Call {
                receiver: Some(lhs),
                method_name: SmolStr::new_static(operator),
                args: Box::new([rhs]),
                arg_names: Box::new([None]),
                type_args: Box::new([]),
                outer: None,
            },
            node,
        );
        self.exprs.push(id);
    }

    fn start_spread_expr(&mut self, node: &SyntaxNode) {
        let child = node.children().next();
        self.tasks
            .push(KtLowerTask::FinishSpread { node: node.clone() });
        self.push_expr_or_absent(child, node);
    }

    fn start_dot_expr(&mut self, node: SyntaxNode) {
        let Some(receiver_node) = node.children().next() else {
            let name =
                node_ident_text(&node).unwrap_or_else(|| SmolStr::new_static(crate::MISSING_NAME));
            let receiver = self.ctx.absent_expr(&node);
            let id = self
                .ctx
                .alloc_expr_with_ptr(Expr::FieldAccess { receiver, name }, &node);
            self.exprs.push(id);
            return;
        };
        self.tasks.push(KtLowerTask::FinishDot { node });
        self.tasks.push(KtLowerTask::Expr(receiver_node));
    }

    pub(super) fn step_finish_dot(&mut self, node: &SyntaxNode) {
        let receiver = self.pop_expr();
        let name =
            node_ident_text(node).unwrap_or_else(|| SmolStr::new_static(crate::MISSING_NAME));
        let access = self
            .ctx
            .alloc_expr_with_ptr(Expr::FieldAccess { receiver, name }, node);
        record_member_name(self.ctx, access, Some(node));
        self.exprs.push(access);
    }

    fn start_safe_access_expr(&mut self, node: &SyntaxNode) {
        let receiver = node.children().next();
        self.tasks
            .push(KtLowerTask::FinishSafeAccess { node: node.clone() });
        self.push_expr_or_absent(receiver, node);
    }

    pub(super) fn step_finish_safe_access(&mut self, node: &SyntaxNode) {
        let receiver = self.pop_expr();
        let name =
            node_ident_text(node).unwrap_or_else(|| SmolStr::new_static(crate::MISSING_NAME));
        let access = self
            .ctx
            .alloc_expr_reported_at(Expr::FieldAccess { receiver, name }, node);
        record_member_name(self.ctx, access, Some(node));
        let id = self.ctx.alloc_expr_with_ptr(
            Expr::SafeCall {
                receiver,
                call: access,
            },
            node,
        );
        self.exprs.push(id);
    }

    fn start_index_expr(&mut self, node: &SyntaxNode) {
        let mut children = node.children();
        let base = children.next();
        let indices: Vec<SyntaxNode> = children.collect();
        let index_count = indices.len();
        self.tasks.push(KtLowerTask::FinishIndex {
            node: node.clone(),
            index_count,
        });
        for idx in indices.into_iter().rev() {
            self.tasks.push(KtLowerTask::Expr(idx));
        }
        self.push_expr_or_absent(base, node);
    }

    pub(super) fn step_finish_index(&mut self, node: &SyntaxNode, index_count: usize) {
        let start = self.exprs.len() - index_count;
        let indices: Vec<ExprId<'db>> = self.exprs.drain(start..).collect();
        let base = self.pop_expr();
        let id = if indices.len() <= 1 {
            let index = indices
                .first()
                .copied()
                .unwrap_or_else(|| self.ctx.absent_expr(node));
            self.ctx
                .alloc_expr_with_ptr(Expr::Index { base, index }, node)
        } else {
            let arg_names = vec![None; indices.len()].into_boxed_slice();
            self.ctx.alloc_expr_with_ptr(
                Expr::Call {
                    receiver: Some(base),
                    method_name: SmolStr::new_inline("get"),
                    args: indices.into_boxed_slice(),
                    arg_names,
                    type_args: Box::new([]),
                    outer: None,
                },
                node,
            )
        };
        self.exprs.push(id);
    }

    fn start_collection_literal(&mut self, node: SyntaxNode) {
        let children: Vec<SyntaxNode> = node.children().collect();
        let count = children.len();
        self.tasks
            .push(KtLowerTask::FinishCollection { node, count });
        for c in children.into_iter().rev() {
            self.tasks.push(KtLowerTask::Expr(c));
        }
    }

    fn start_callable_ref(&mut self, node: SyntaxNode) {
        let is_class_ref = node
            .children_with_tokens()
            .any(|c| c.kind() == SyntaxKind::KT_CLASS_KW);
        if is_class_ref {
            match node.children().next() {
                Some(of) if is_kt_type(of.kind()) => {
                    let id = self.ctx.alloc_expr_with_ptr(
                        Expr::ClassRef(ClassRefTarget::Type(kt_type_ref(&of))),
                        &node,
                    );
                    self.exprs.push(id);
                }
                Some(of) => match generic_type_operand(&of) {
                    Some(type_ref) => {
                        let id = self.ctx.alloc_expr_with_ptr(
                            Expr::ClassRef(ClassRefTarget::Type(type_ref)),
                            &node,
                        );
                        self.exprs.push(id);
                    }
                    None => {
                        self.tasks.push(KtLowerTask::FinishClassRef { node });
                        self.tasks.push(KtLowerTask::Expr(of));
                    }
                },
                None => {
                    let absent = self.ctx.absent_expr(&node);
                    let id = self
                        .ctx
                        .alloc_expr_with_ptr(Expr::ClassRef(ClassRefTarget::Expr(absent)), &node);
                    self.exprs.push(id);
                }
            }
            return;
        }
        let first = node
            .children()
            .next()
            .filter(|c| !matches!(c.kind(), SyntaxKind::KT_NAME | SyntaxKind::KT_NAME_REF));
        let type_ref = if let Some(first) = first {
            // A question mark before `::` makes the qualifier a type even
            // when its name also denotes a singleton object or other value.
            let nullable = node
                .children_with_tokens()
                .any(|child| child.kind() == SyntaxKind::QUESTION);
            if nullable {
                let ty = if is_kt_type(first.kind()) {
                    kt_type_ref(&first)
                } else {
                    generic_type_operand(&first)
                        .or_else(|| named_type_operand(&first))
                        .unwrap_or(TypeRef::Error)
                };
                Some(ty.or_nullable(vlie_types::Nullability::Nullable))
            } else if is_kt_type(first.kind()) {
                Some(kt_type_ref(&first))
            } else if let Some(type_ref) = generic_type_operand(&first) {
                Some(type_ref)
            } else {
                self.tasks.push(KtLowerTask::FinishMethodRef { node });
                self.tasks.push(KtLowerTask::Expr(first));
                return;
            }
        } else {
            None
        };
        let method_name = node_ident_text(&node).unwrap_or_else(|| SmolStr::new_inline("ref"));
        let id = self.ctx.alloc_expr_with_ptr(
            Expr::MethodRef {
                receiver: None,
                type_ref,
                method_name,
                type_args: Box::default(),
            },
            &node,
        );
        if let Some(name) = node_ident_range(&node) {
            self.ctx.source_map.member_names.insert(id, name);
        }
        self.exprs.push(id);
    }

    pub(super) fn step_finish_method_ref(&mut self, node: &SyntaxNode) {
        let receiver = self.pop_expr();
        let method_name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("ref"));
        let id = self.ctx.alloc_expr_with_ptr(
            Expr::MethodRef {
                receiver: Some(receiver),
                type_ref: None,
                method_name,
                type_args: Box::default(),
            },
            node,
        );
        if let Some(name) = node_ident_range(node) {
            self.ctx.source_map.member_names.insert(id, name);
        }
        self.exprs.push(id);
    }

    fn start_string_template(&mut self, node: SyntaxNode) {
        use vlie_parser::lexer::kotlin_literal::kotlin_template_is_raw;
        let raw = node
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SyntaxKind::STRING_TEMPLATE_START)
            .is_some_and(|t| kotlin_template_is_raw(t.text()));
        let items: Vec<_> = node.children_with_tokens().collect();
        let state = Box::new(KtStringTemplateState {
            node,
            raw,
            items,
            index: 0,
            parts: Vec::new(),
        });
        self.step_string_template_loop(state);
    }

    fn step_string_template_loop(&mut self, mut state: Box<KtStringTemplateState<'db>>) {
        use vlie_parser::lexer::kotlin_literal::{
            kotlin_string_ref_name, kotlin_template_part_value,
        };
        while state.index < state.items.len() {
            let item = state.items[state.index].clone();
            state.index += 1;
            match item {
                rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::STRING_TEMPLATE_PART => {
                    let value = kotlin_template_part_value(t.text(), state.raw);
                    let lit = self.ctx.alloc_expr(
                        Expr::Literal(Literal {
                            kind: LiteralKind::String(value),
                        }),
                        None,
                    );
                    state.parts.push(lit);
                }
                rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::STRING_REF => {
                    let name = SmolStr::new(kotlin_string_ref_name(t.text()));
                    let dollars = t.text().len() - t.text().trim_start_matches('$').len();
                    let range = rowan::TextRange::new(
                        t.text_range().start() + rowan::TextSize::from(dollars as u32),
                        t.text_range().end(),
                    );
                    let read = if name == "this" {
                        Expr::This { qualifier: None }
                    } else {
                        Expr::Path(crate::Path {
                            segments: Box::new([name]),
                        })
                    };
                    let reference = self
                        .ctx
                        .alloc_expr(read, Some(CstPtr::new(range, SyntaxKind::STRING_REF)));
                    state.parts.push(reference);
                }
                rowan::NodeOrToken::Node(n) => {
                    self.tasks.push(KtLowerTask::StringTemplateAfterPart(state));
                    self.tasks.push(KtLowerTask::Expr(n));
                    return;
                }
                _ => {}
            }
        }
        let id = if state.parts.is_empty() {
            let empty = self.ctx.alloc_expr(
                Expr::Literal(Literal {
                    kind: LiteralKind::String("".into()),
                }),
                None,
            );
            self.ctx
                .alloc_expr_with_ptr(Expr::StringConcat(Box::new([empty])), &state.node)
        } else {
            self.ctx.alloc_expr_with_ptr(
                Expr::StringConcat(state.parts.into_boxed_slice()),
                &state.node,
            )
        };
        self.exprs.push(id);
    }

    pub(super) fn step_string_template_after_part(
        &mut self,
        mut state: Box<KtStringTemplateState<'db>>,
    ) {
        let expr = self.pop_expr();
        state.parts.push(expr);
        self.step_string_template_loop(state);
    }

    fn start_annotated_expr(&mut self, node: &SyntaxNode) {
        let inner_node = node
            .children()
            .find(|c| c.kind() != SyntaxKind::KT_ANNOTATION);
        let entries: Vec<KtAnnotationEntryArgs> = node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_ANNOTATION)
            .flat_map(|a| child_nodes(&a, SyntaxKind::KT_ANNOTATION_ENTRY))
            .map(|entry| {
                let name =
                    node_ident_text(&entry).unwrap_or_else(|| SmolStr::new_inline("Annotation"));
                let args: Vec<(Option<SyntaxNode>, SyntaxNode)> =
                    child_node(&entry, SyntaxKind::KT_VALUE_ARG_LIST)
                        .into_iter()
                        .flat_map(|list| list.children())
                        .filter(|c| c.kind() == SyntaxKind::KT_VALUE_ARG)
                        .map(|arg| (kt_value_arg_expr(&arg), arg))
                        .collect();
                (name, args)
            })
            .collect();
        let state = Box::new(KtAnnotatedState {
            node: node.clone(),
            inner: None,
            entries,
            entry_index: 0,
            annotations: Vec::new(),
        });
        if let Some(inner) = inner_node {
            self.tasks.push(KtLowerTask::AnnotatedAfterInner(state));
            self.tasks.push(KtLowerTask::StmtOrExpr(inner));
        } else {
            let absent = self.ctx.absent_expr(node);
            self.exprs.push(absent);
            self.step_annotated_after_inner(state);
        }
    }

    pub(super) fn step_annotated_after_inner(&mut self, mut state: Box<KtAnnotatedState<'db>>) {
        state.inner = Some(self.pop_expr());
        self.step_annotated_entries(state);
    }

    fn step_annotated_entries(&mut self, mut state: Box<KtAnnotatedState<'db>>) {
        if state.entry_index < state.entries.len() {
            let (name, args) = state.entries[state.entry_index].clone();
            state.entry_index += 1;
            let arg_count = args.len();
            self.tasks.push(KtLowerTask::AnnotatedAfterEntry {
                state,
                name,
                arg_count,
            });
            for (expr_opt, arg_node) in args.into_iter().rev() {
                self.push_expr_or_absent(expr_opt, &arg_node);
            }
            return;
        }
        let inner = state
            .inner
            .expect("invariant: inner set in AnnotatedAfterInner");
        let id = if state.annotations.is_empty() {
            inner
        } else {
            self.ctx.alloc_expr_with_ptr(
                Expr::Annotated {
                    expr: inner,
                    annotations: state.annotations.into_boxed_slice(),
                },
                &state.node,
            )
        };
        self.exprs.push(id);
    }

    pub(super) fn step_annotated_after_entry(
        &mut self,
        mut state: Box<KtAnnotatedState<'db>>,
        name: SmolStr,
        arg_count: usize,
    ) {
        let start = self.exprs.len() - arg_count;
        let arguments: Box<[ExprId<'db>]> = self.exprs.drain(start..).collect();
        state.annotations.push(AnnotationRef {
            name,
            qualifier: None,
            arguments,
        });
        self.step_annotated_entries(state);
    }
}
