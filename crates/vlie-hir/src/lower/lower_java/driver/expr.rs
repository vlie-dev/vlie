// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Expression lowering steps for [`JavaLowerDriver`].

use rowan::TextRange;
use smallvec::SmallVec;
use vlie_common::SyntaxKind;
use vlie_def::TypeRef;
use vlie_parser::SyntaxNode;

use super::{
    BinaryChainState, JavaLowerDriver, JavaLowerTask, TernaryLowerState, UnaryLowerKind,
};
use crate::lower::left_spine;
use crate::lower::lower_java::expr::{
    binary_operator, keyword_qualifier, lower_literal_expr, lower_name_expr,
};
use crate::lower::lower_java::{
    compound_assign_op, introduced_when, is_compound_assign_op, is_java_type, java_type_ref,
    lower_pattern_node, node_ident_range, node_ident_text, ptr_of, record_conflicts,
};
use crate::lower::util::pattern_is_final;
use crate::scopes::ScopeKind;
use crate::{BinaryOp, Binding, Expr, ExprId, UnaryOp};

impl<'db> JavaLowerDriver<'_, 'db> {
    pub(super) fn step_expr(&mut self, mut node: SyntaxNode) {
        // Unwrap consecutive parenthesized expressions iteratively, keeping the
        // outermost `PAREN_EXPR` range that actually wraps an inner child.
        let mut outer_paren: Option<TextRange> = None;
        while node.kind() == SyntaxKind::PAREN_EXPR {
            match node.children().next() {
                Some(child) => {
                    if outer_paren.is_none() {
                        outer_paren = Some(node.text_range());
                    }
                    node = child;
                }
                None => {
                    let id = self.ctx.alloc_expr_with_ptr(Expr::Missing, &node);
                    if let Some(range) = outer_paren {
                        self.ctx.source_map.parenthesized.insert(id, range);
                    }
                    self.exprs.push(id);
                    return;
                }
            }
        }
        if let Some(range) = outer_paren {
            self.tasks.push(JavaLowerTask::FinishParen { range });
        }

        match node.kind() {
            SyntaxKind::ERROR => {
                let id = self.ctx.alloc_expr_with_ptr(Expr::Missing, &node);
                self.exprs.push(id);
            }
            SyntaxKind::LITERAL_EXPR => {
                let id = lower_literal_expr(self.ctx, &node);
                self.exprs.push(id);
            }
            SyntaxKind::NAME_EXPR => {
                let id = lower_name_expr(self.ctx, &node);
                self.exprs.push(id);
            }
            SyntaxKind::THIS_EXPR => {
                let qualifier = keyword_qualifier(&node);
                let id = self
                    .ctx
                    .alloc_expr_with_ptr(Expr::This { qualifier }, &node);
                self.exprs.push(id);
            }
            SyntaxKind::SUPER_EXPR => {
                let qualifier = keyword_qualifier(&node);
                let id = self.ctx.alloc_expr_with_ptr(
                    Expr::Super {
                        qualifier,
                        supertype: None,
                    },
                    &node,
                );
                self.exprs.push(id);
            }
            SyntaxKind::CLASS_LITERAL_EXPR => {
                let type_ref = node
                    .children()
                    .find(|c| is_java_type(c.kind()))
                    .map(|t| java_type_ref(&t))
                    .or_else(|| {
                        node.children()
                            .find(|c| {
                                matches!(
                                    c.kind(),
                                    SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR
                                )
                            })
                            .and_then(|n| vlie_def::java_named_type(&n))
                    })
                    .unwrap_or(TypeRef::Error);
                let id = self
                    .ctx
                    .alloc_expr_with_ptr(Expr::ClassLiteral(type_ref), &node);
                self.exprs.push(id);
            }
            SyntaxKind::BINARY_EXPR => self.start_binary_expr(node),
            SyntaxKind::UNARY_EXPR => self.start_unary_expr(node),
            SyntaxKind::POSTFIX_EXPR => self.start_postfix_expr(node),
            SyntaxKind::ASSIGN_EXPR => self.start_assign_expr(node),
            SyntaxKind::TERNARY_EXPR => self.start_ternary_expr(node),
            SyntaxKind::CAST_EXPR => self.start_cast_expr(node),
            SyntaxKind::INSTANCEOF_EXPR => self.start_instanceof_expr(node),
            SyntaxKind::CALL_EXPR => self.start_call_expr(node),
            SyntaxKind::FIELD_ACCESS_EXPR => self.start_field_access_expr(node),
            SyntaxKind::ARRAY_ACCESS_EXPR => self.start_array_access_expr(node),
            SyntaxKind::NEW_EXPR => self.start_new_expr(node),
            SyntaxKind::NEW_ARRAY_EXPR => self.start_new_array_expr(node),
            SyntaxKind::ARRAY_INIT_EXPR => self.start_array_init_expr(node),
            SyntaxKind::LAMBDA_EXPR => self.start_lambda_expr(node),
            SyntaxKind::METHOD_REF_EXPR => self.start_method_ref_expr(node),
            SyntaxKind::SWITCH_EXPR => self.start_switch(node, true),
            SyntaxKind::BLOCK => self.step_block(node, None),
            // If statements can appear as expressions in switch rules.
            SyntaxKind::IF_STMT => self.start_if_stmt(node),
            _ => {
                let id = self.ctx.alloc_expr_with_ptr(Expr::Missing, &node);
                self.exprs.push(id);
            }
        }
    }

    fn start_binary_expr(&mut self, node: SyntaxNode) {
        let spine = left_spine(&node, binary_operator);
        let Some((innermost, _)) = spine.last() else {
            let id = self.ctx.alloc_expr_with_ptr(Expr::Missing, &node);
            self.exprs.push(id);
            return;
        };
        let lhs_child = innermost.children().next();
        let last_index = spine.len() - 1;
        let state = Box::new(BinaryChainState {
            spine,
            index: last_index,
        });
        if let Some(child) = lhs_child {
            self.tasks.push(JavaLowerTask::BinaryChainStep(state));
            self.tasks.push(JavaLowerTask::Expr(child));
        } else {
            let absent = self.ctx.absent_expr(&state.spine[last_index].0);
            self.exprs.push(absent);
            self.step_binary_chain(state);
        }
    }

    pub(super) fn step_binary_chain(&mut self, state: Box<BinaryChainState>) {
        let lhs = self.pop_expr();
        let (ref link, (op, _)) = state.spine[state.index];
        let mut children = link.children();
        children.next();
        let rhs_child = children.next();

        let seen = match op {
            BinaryOp::And => introduced_when(self.ctx, lhs, true),
            BinaryOp::Or => introduced_when(self.ctx, lhs, false),
            _ => SmallVec::new(),
        };
        let pushed = self.ctx.push_pattern_scope(&seen);
        if let Some(rhs_node) = rhs_child {
            self.tasks
                .push(JavaLowerTask::BinaryAfterRhs { state, lhs, pushed });
            self.tasks.push(JavaLowerTask::Expr(rhs_node));
        } else {
            let absent = self.ctx.absent_expr(link);
            self.exprs.push(absent);
            self.step_binary_after_rhs(state, lhs, pushed);
        }
    }

    pub(super) fn step_binary_after_rhs(
        &mut self,
        mut state: Box<BinaryChainState>,
        lhs: ExprId<'db>,
        pushed: bool,
    ) {
        let rhs = self.pop_expr();
        self.ctx.pop_pattern_scope(pushed);
        let (ref link, (op, op_range)) = state.spine[state.index];
        let unseen = match op {
            BinaryOp::And => Some(false),
            BinaryOp::Or => Some(true),
            _ => None,
        };
        if let Some(when) = unseen {
            let left = introduced_when(self.ctx, lhs, when);
            let right = introduced_when(self.ctx, rhs, when);
            record_conflicts(self.ctx, op_range, &[(&left, &right)]);
        }
        let id = self
            .ctx
            .alloc_expr_with_ptr(Expr::BinaryOp { lhs, rhs, op }, link);
        self.exprs.push(id);
        if state.index > 0 {
            state.index -= 1;
            self.tasks.push(JavaLowerTask::BinaryChainStep(state));
        }
    }

    fn start_unary_expr(&mut self, node: SyntaxNode) {
        let is_inc = node.children_with_tokens().any(
            |it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::PLUS_PLUS),
        );
        let is_dec = node.children_with_tokens().any(
            |it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::MINUS_MINUS),
        );
        let kind = if is_inc {
            UnaryLowerKind::PreInc
        } else if is_dec {
            UnaryLowerKind::PreDec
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
                let id = self.ctx.alloc_expr_with_ptr(Expr::Missing, &node);
                self.exprs.push(id);
                return;
            };
            UnaryLowerKind::Op(op)
        };
        if let Some(child) = node.children().next() {
            self.tasks.push(JavaLowerTask::FinishUnary { node, kind });
            self.tasks.push(JavaLowerTask::Expr(child));
        } else {
            let absent = self.ctx.absent_expr(&node);
            self.exprs.push(absent);
            self.step_finish_unary(node, kind);
        }
    }

    pub(super) fn step_finish_unary(&mut self, node: SyntaxNode, kind: UnaryLowerKind) {
        let operand = self.pop_expr();
        let expr = match kind {
            UnaryLowerKind::PreInc => Expr::PreIncrement { target: operand },
            UnaryLowerKind::PreDec => Expr::PreDecrement { target: operand },
            UnaryLowerKind::Op(op) => Expr::UnaryOp { expr: operand, op },
        };
        let id = self.ctx.alloc_expr_with_ptr(expr, &node);
        self.exprs.push(id);
    }

    fn start_postfix_expr(&mut self, node: SyntaxNode) {
        let is_inc = node.children_with_tokens().any(
            |it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::PLUS_PLUS),
        );
        let is_dec = node.children_with_tokens().any(
            |it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::MINUS_MINUS),
        );
        if !is_inc && !is_dec {
            let id = self.ctx.alloc_expr_with_ptr(Expr::Missing, &node);
            self.exprs.push(id);
            return;
        }
        if let Some(child) = node.children().next() {
            self.tasks
                .push(JavaLowerTask::FinishPostfix { node, is_inc });
            self.tasks.push(JavaLowerTask::Expr(child));
        } else {
            let absent = self.ctx.absent_expr(&node);
            self.exprs.push(absent);
            self.step_finish_postfix(node, is_inc);
        }
    }

    pub(super) fn step_finish_postfix(&mut self, node: SyntaxNode, is_inc: bool) {
        let target = self.pop_expr();
        let expr = if is_inc {
            Expr::PostIncrement { target }
        } else {
            Expr::PostDecrement { target }
        };
        let id = self.ctx.alloc_expr_with_ptr(expr, &node);
        self.exprs.push(id);
    }

    fn start_assign_expr(&mut self, node: SyntaxNode) {
        let mut children = node.children();
        let target_node = children.next();
        let value_node = children.next();
        let op_kind = node.children_with_tokens().find_map(|it| match it {
            rowan::NodeOrToken::Token(t) if is_compound_assign_op(t.kind()) => Some(t.kind()),
            _ => None,
        });
        self.tasks.push(JavaLowerTask::FinishAssign {
            node: node.clone(),
            op_kind,
        });
        self.push_expr_or_absent(value_node, &node);
        self.push_expr_or_absent(target_node, &node);
    }

    pub(super) fn step_finish_assign(&mut self, node: SyntaxNode, op_kind: Option<SyntaxKind>) {
        let value = self.pop_expr();
        let target = self.pop_expr();
        let expr = if let Some(op_kind) = op_kind {
            let op = compound_assign_op(op_kind)
                .expect("invariant: op_kind passes is_compound_assign_op");
            Expr::CompoundAssign { target, value, op }
        } else {
            Expr::Assign { target, value }
        };
        let id = self.ctx.alloc_expr_with_ptr(expr, &node);
        self.exprs.push(id);
    }

    fn start_ternary_expr(&mut self, node: SyntaxNode) {
        let mut children = node.children();
        let cond_node = children.next();
        let then_node = children.next();
        let else_node = children.next();
        let state = Box::new(TernaryLowerState {
            node,
            then_node,
            else_node,
            condition: None,
            then_branch: None,
            when_false: SmallVec::new(),
            pushed: false,
        });
        if let Some(cond) = cond_node {
            self.tasks.push(JavaLowerTask::TernaryAfterCond(state));
            self.tasks.push(JavaLowerTask::Expr(cond));
        } else {
            let absent = self.ctx.absent_expr(&state.node);
            self.exprs.push(absent);
            self.step_ternary_after_cond(state);
        }
    }

    pub(super) fn step_ternary_after_cond(&mut self, mut state: Box<TernaryLowerState<'db>>) {
        let condition = self.pop_expr();
        state.condition = Some(condition);
        let when_true = introduced_when(self.ctx, condition, true);
        state.pushed = self.ctx.push_pattern_scope(&when_true);
        if let Some(then_node) = state.then_node.take() {
            self.tasks.push(JavaLowerTask::TernaryAfterThen(state));
            self.tasks.push(JavaLowerTask::Expr(then_node));
        } else {
            let absent = self.ctx.absent_expr(&state.node);
            self.exprs.push(absent);
            self.step_ternary_after_then(state);
        }
    }

    pub(super) fn step_ternary_after_then(&mut self, mut state: Box<TernaryLowerState<'db>>) {
        let then_branch = self.pop_expr();
        self.ctx.pop_pattern_scope(state.pushed);
        state.then_branch = Some(then_branch);
        let condition = state
            .condition
            .expect("invariant: condition set in TernaryAfterCond");
        let when_false = introduced_when(self.ctx, condition, false);
        state.pushed = self.ctx.push_pattern_scope(&when_false);
        state.when_false = when_false;
        if let Some(else_node) = state.else_node.take() {
            self.tasks.push(JavaLowerTask::TernaryAfterElse(state));
            self.tasks.push(JavaLowerTask::Expr(else_node));
        } else {
            let absent = self.ctx.absent_expr(&state.node);
            self.exprs.push(absent);
            self.step_ternary_after_else(state);
        }
    }

    pub(super) fn step_ternary_after_else(&mut self, state: Box<TernaryLowerState<'db>>) {
        let else_branch = self.pop_expr();
        self.ctx.pop_pattern_scope(state.pushed);
        let condition = state
            .condition
            .expect("invariant: condition set in TernaryAfterCond");
        let then_branch = state
            .then_branch
            .expect("invariant: then_branch set in TernaryAfterThen");
        if let Some(question) = state.node.children_with_tokens().find_map(|it| match it {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::QUESTION => {
                Some(t.text_range())
            }
            _ => None,
        }) {
            let [a_true, b_true, c_true] =
                [condition, then_branch, else_branch].map(|e| introduced_when(self.ctx, e, true));
            let [b_false, c_false] =
                [then_branch, else_branch].map(|e| introduced_when(self.ctx, e, false));
            record_conflicts(
                self.ctx,
                question,
                &[
                    (&a_true, &c_true),
                    (&a_true, &c_false),
                    (&state.when_false, &b_true),
                    (&state.when_false, &b_false),
                    (&b_true, &c_true),
                    (&b_false, &c_false),
                ],
            );
        }
        let id = self.ctx.alloc_expr_with_ptr(
            Expr::If {
                condition,
                then_branch,
                else_branch: Some(else_branch),
            },
            &state.node,
        );
        self.exprs.push(id);
    }

    fn start_cast_expr(&mut self, node: SyntaxNode) {
        let mut types: Vec<TypeRef> = node
            .children()
            .filter(|c| is_java_type(c.kind()))
            .map(|t| java_type_ref(&t))
            .collect();
        let target_type = match types.len() {
            0 => TypeRef::Error,
            1 => types.remove(0),
            _ => TypeRef::Intersection(types.into_boxed_slice()),
        };
        if let Some(child) = node
            .children()
            .find(|c| c.kind() != SyntaxKind::ANNOTATION && !is_java_type(c.kind()))
        {
            self.tasks.push(JavaLowerTask::FinishCast {
                node,
                target_type: Box::new(target_type),
            });
            self.tasks.push(JavaLowerTask::Expr(child));
        } else {
            let absent = self.ctx.absent_expr(&node);
            self.exprs.push(absent);
            self.step_finish_cast(node, target_type);
        }
    }

    pub(super) fn step_finish_cast(&mut self, node: SyntaxNode, target_type: TypeRef) {
        let expr = self.pop_expr();
        let id = self.ctx.alloc_expr_with_ptr(
            Expr::Cast {
                expr,
                target_type,
                safe: false,
            },
            &node,
        );
        self.exprs.push(id);
    }

    fn start_instanceof_expr(&mut self, node: SyntaxNode) {
        let mut children = node.children();
        let lhs = children.next();
        let right = children.find(|c| {
            matches!(
                c.kind(),
                SyntaxKind::TYPE_PATTERN | SyntaxKind::RECORD_PATTERN
            )
        });
        if let Some(lhs_node) = lhs {
            self.tasks
                .push(JavaLowerTask::FinishInstanceof { node, right });
            self.tasks.push(JavaLowerTask::Expr(lhs_node));
        } else {
            let absent = self.ctx.absent_expr(&node);
            self.exprs.push(absent);
            self.step_finish_instanceof(node, right);
        }
    }

    pub(super) fn step_finish_instanceof(
        &mut self,
        node: SyntaxNode,
        right: Option<SyntaxNode>,
    ) {
        let expr = self.pop_expr();
        if let Some(record) = right
            .as_ref()
            .filter(|r| r.kind() == SyntaxKind::RECORD_PATTERN)
        {
            let target_type = record
                .children()
                .next()
                .filter(|c| is_java_type(c.kind()))
                .map(|t| java_type_ref(&t))
                .unwrap_or(TypeRef::Error);
            self.ctx.push_scope(ScopeKind::Pattern);
            let pattern = lower_pattern_node(self.ctx, record);
            self.ctx.pop_scope();
            let id = self.ctx.alloc_expr_with_ptr(
                Expr::TypeCheck {
                    expr,
                    target_type,
                    negated: false,
                    binding: None,
                    pattern: Some(pattern),
                },
                &node,
            );
            self.exprs.push(id);
            return;
        }
        let type_pattern = right;
        let target_type = type_pattern
            .as_ref()
            .and_then(|tp| tp.children().find(|c| is_java_type(c.kind())))
            .map(|t| java_type_ref(&t))
            .unwrap_or(TypeRef::Error);
        self.ctx.push_scope(ScopeKind::Pattern);
        let binding = type_pattern.as_ref().and_then(|tp| {
            node_ident_text(tp).map(|name| {
                self.ctx.alloc_binding(
                    Binding {
                        name,
                        is_mutable: !pattern_is_final(tp),
                        annotations: Box::new([]),
                    },
                    Some(ptr_of(tp)),
                    node_ident_range(tp),
                )
            })
        });
        self.ctx.pop_scope();
        let id = self.ctx.alloc_expr_with_ptr(
            Expr::TypeCheck {
                expr,
                target_type,
                negated: false,
                binding,
                pattern: None,
            },
            &node,
        );
        self.exprs.push(id);
    }
}
