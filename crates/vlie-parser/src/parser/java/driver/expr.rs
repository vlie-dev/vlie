// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Expression parsing steps for [`JavaDriver`].

use vlie_common::SyntaxKind;

use super::{
    ArgListState, ArrayInitState, BlockKind, JavaDriver, JavaTask, Missing, NewArrayState,
};
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::java::lookahead::ParensKind;
use crate::parser::java::{declarations, expressions, lookahead, types};
use crate::parser::marker::Marker;

impl JavaDriver<'_, '_> {
    pub(super) fn step_expr(&mut self, min_bp: u8) {
        let Some(_depth) = vlie_common::depth::enter() else {
            // The expression is there, so nothing reports it missing.
            self.last_expr = Some(self.p.depth_exceeded(DiagnosticKind::JInternalLimit));
            return;
        };
        let start = self.p.current_pos();
        self.tasks.push(JavaTask::ExprAfterPrefix {
            start,
            min_bp,
            _depth,
        });
        self.push_prefix();
    }

    fn push_prefix(&mut self) {
        match self.p.current() {
            SyntaxKind::PLUS
            | SyntaxKind::MINUS
            | SyntaxKind::TILDE
            | SyntaxKind::BANG
            | SyntaxKind::PLUS_PLUS
            | SyntaxKind::MINUS_MINUS => {
                let m = self.p.start();
                self.p.bump();
                self.tasks.push(JavaTask::FinishUnary { m });
                self.push_operand(expressions::PREFIX_BP);
            }
            SyntaxKind::L_PAREN => self.push_paren_or_cast_or_lambda(),
            SyntaxKind::NEW_KW => self.push_new_expr(),
            SyntaxKind::LT if lookahead::type_args_ahead(self.p) => {
                let m = self.p.start();
                types::parse_type_arg_list(self.p);
                if self.p.at(SyntaxKind::SUPER_KW) || self.p.at(SyntaxKind::THIS_KW) {
                    self.p.bump();
                } else {
                    self.p
                        .expect_diagnostic(SyntaxKind::IDENT, DiagnosticKind::JExpectedIdent);
                }
                self.tasks.push(JavaTask::CompleteExpr {
                    m,
                    kind: SyntaxKind::CALL_EXPR,
                });
                self.tasks.push(JavaTask::ArgList);
            }
            SyntaxKind::SWITCH_KW => self.tasks.push(JavaTask::Switch { is_expr: true }),
            SyntaxKind::INT_LITERAL
            | SyntaxKind::LONG_LITERAL
            | SyntaxKind::FLOAT_LITERAL
            | SyntaxKind::DOUBLE_LITERAL
            | SyntaxKind::CHAR_LITERAL
            | SyntaxKind::STRING_LITERAL
            | SyntaxKind::TEXT_BLOCK
            | SyntaxKind::BOOL_LITERAL
            | SyntaxKind::NULL_LITERAL => {
                let m = self.p.start();
                self.p.bump();
                self.last_expr = Some(m.complete(self.p, SyntaxKind::LITERAL_EXPR));
            }
            SyntaxKind::THIS_KW => {
                let m = self.p.start();
                self.p.bump();
                self.last_expr = Some(m.complete(self.p, SyntaxKind::THIS_EXPR));
            }
            SyntaxKind::SUPER_KW => {
                let m = self.p.start();
                self.p.bump();
                let kind = expressions::finish_super(self.p);
                self.last_expr = Some(m.complete(self.p, kind));
            }
            SyntaxKind::IDENT => {
                let suffix = lookahead::name_end(self.p, 0).unwrap_or(0);
                if lookahead::parameterized_type_operand_at(self.p, suffix) {
                    let class = types::parse_class_type(self.p);
                    let qualifier = types::parse_dims_after(self.p, class);
                    if !self.p.at(SyntaxKind::COLON_COLON) {
                        let error_m = qualifier.precede(self.p);
                        if self.p.eat(SyntaxKind::L_BRACKET) {
                            self.p
                                .missing_token_diagnostic(DiagnosticKind::JExpectedRBracket);
                            self.tasks
                                .push(JavaTask::FinishParamTypeRecovery { error_m });
                            self.tasks.push(JavaTask::Expr { min_bp: 0 });
                            return;
                        }
                        self.p
                            .error_diagnostic(DiagnosticKind::JUnexpectedInExpression);
                        let q = error_m.complete(self.p, SyntaxKind::ERROR);
                        let receiver = q.precede(self.p);
                        self.last_expr = Some(receiver.complete(self.p, SyntaxKind::NAME_EXPR));
                    } else {
                        let receiver = qualifier.precede(self.p);
                        self.last_expr = Some(receiver.complete(self.p, SyntaxKind::NAME_EXPR));
                    }
                } else if lookahead::array_type_operand_at(self.p, suffix) {
                    self.last_expr = types::parse_type(self.p);
                } else if self.p.nth(1) == SyntaxKind::ARROW && !self.p.no_inferred_lambda() {
                    let m = self.p.start();
                    let params = self.p.start();
                    let param = self.p.start();
                    declarations::parse_name(self.p, DiagnosticKind::JExpectedIdent);
                    param.complete(self.p, SyntaxKind::PARAM);
                    params.complete(self.p, SyntaxKind::PARAM_LIST);
                    self.p.bump(); // ->
                    self.push_lambda_body(m);
                } else {
                    let m = self.p.start();
                    declarations::parse_name_ref(self.p, DiagnosticKind::JExpectedIdent);
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::NAME_EXPR));
                }
            }
            _ => {
                if lookahead::is_primitive_or_void(self.p.current()) {
                    if lookahead::primitive_type_operand_ahead(self.p)
                        || self.p.nth(1) == SyntaxKind::COLON_COLON
                    {
                        self.last_expr = types::parse_type(self.p);
                    } else {
                        let m = self.p.start();
                        if self.p.at(SyntaxKind::VOID_KW) {
                            // A bare primitive type lacks its `.class`, which
                            // the syntax analysis reports. `void` starts
                            // nothing else, so javac stops at it.
                            self.p
                                .error_diagnostic(DiagnosticKind::JUnexpectedInExpression);
                        }
                        let err = self.p.start();
                        self.p.bump();
                        while self.p.at(SyntaxKind::L_BRACKET)
                            && self.p.nth(1) == SyntaxKind::R_BRACKET
                        {
                            self.p.bump();
                            self.p.bump();
                        }
                        err.complete(self.p, SyntaxKind::ERROR);
                        self.last_expr = Some(m.complete(self.p, SyntaxKind::NAME_EXPR));
                    }
                } else if self.p.at(SyntaxKind::AT) {
                    // Only the type of a method reference is annotated here.
                    let start = self.p.current_token_start();
                    let m = self.p.start();
                    let ty = types::parse_type(self.p);
                    if ty.is_some() && !self.p.at(SyntaxKind::COLON_COLON) {
                        self.p
                            .error_before_current(DiagnosticKind::JUnexpectedInExpression, start);
                    }
                    let m = m.complete(self.p, SyntaxKind::NAME_EXPR);
                    self.last_expr = ty.map(|_| m);
                } else {
                    self.last_expr = None;
                }
            }
        }
    }

    /// Push the expression a position requires, reported missing where the
    /// tokens start none.
    pub(super) fn push_operand(&mut self, min_bp: u8) {
        self.tasks.push(JavaTask::Operand {
            min_bp,
            missing: Missing::EXPRESSION,
        });
    }

    /// An annotation where an expression starts and no annotated method
    /// reference does: report it as `kind` and wrap it in an `ERROR` node.
    pub(super) fn recover_annotation(&mut self, kind: DiagnosticKind) -> bool {
        if !self.p.at(SyntaxKind::AT)
            || self.p.nth(1) != SyntaxKind::IDENT
            || lookahead::annotated_method_ref_ahead(self.p)
        {
            return false;
        }
        let start = self.p.current_token_start();
        let em = self.p.start();
        declarations::parse_annotation(self.p);
        self.p.error_before_current(kind, start);
        em.complete(self.p, SyntaxKind::ERROR);
        true
    }

    fn push_paren_or_cast_or_lambda(&mut self) {
        let m = self.p.start();
        match lookahead::classify_parens(self.p) {
            ParensKind::Lambda => {
                expressions::parse_lambda_params(self.p);
                self.p
                    .expect_diagnostic(SyntaxKind::ARROW, DiagnosticKind::JExpectedArrow);
                self.push_lambda_body(m);
            }
            ParensKind::Cast => {
                expressions::parse_cast_header(self.p);
                self.tasks.push(JavaTask::FinishCast { m });
                self.push_operand(expressions::PREFIX_BP);
            }
            ParensKind::Expression => {
                let unexpected = DiagnosticKind::JUnexpectedInPrimaryExpression;
                self.p.bump(); // (
                self.tasks.push(JavaTask::FinishParen { m });
                if self.recover_annotation(unexpected) {
                    self.tasks.push(JavaTask::Expr { min_bp: 0 });
                } else {
                    self.tasks.push(JavaTask::Operand {
                        min_bp: 0,
                        missing: Missing::reporting(unexpected),
                    });
                }
            }
        }
    }

    fn push_lambda_body(&mut self, m: Marker) {
        let saved_guard = self.p.swap_no_inferred_lambda(false);
        self.tasks.push(JavaTask::FinishLambda { m, saved_guard });
        if self.p.at(SyntaxKind::L_BRACE) {
            self.tasks.push(JavaTask::Block(BlockKind::Plain));
        } else {
            self.push_operand(0);
        }
    }

    fn push_new_expr(&mut self) {
        let m = self.p.start();
        self.p.bump(); // new
        if self.p.at(SyntaxKind::LT) && lookahead::type_args_ahead(self.p) {
            types::parse_type_arg_list(self.p);
        }
        let primitive = lookahead::is_primitive_or_void(self.p.current());
        self.parse_created_type();
        if primitive
            || self.p.at(SyntaxKind::L_BRACKET)
            || lookahead::annotated_bracket_ahead(self.p)
        {
            self.tasks
                .push(JavaTask::NewArrayDims(Box::new(NewArrayState { m })));
            return;
        }
        if self.p.at(SyntaxKind::L_PAREN) {
            self.tasks.push(JavaTask::FinishNewExpr { m });
            self.tasks.push(JavaTask::ArgList);
        } else {
            if self.p.at(SyntaxKind::L_BRACE) {
                declarations::parse_class_body(self.p);
            }
            self.last_expr = Some(m.complete(self.p, SyntaxKind::NEW_EXPR));
        }
    }

    /// Parse the type after `new`. javac finds a missing one at the end of
    /// the token before.
    pub(super) fn parse_created_type(&mut self) {
        if types::parse_created_type(self.p).is_none() && !self.p.at_end() {
            self.p
                .missing_token_diagnostic(DiagnosticKind::JExpectedIdent);
        }
    }

    pub(super) fn step_new_array_dims(&mut self, state: Box<NewArrayState>) {
        loop {
            while self.p.at(SyntaxKind::AT) {
                declarations::parse_annotation(self.p);
            }
            if !self.p.at(SyntaxKind::L_BRACKET) {
                break;
            }
            self.p.bump(); // [
            if !self.p.at(SyntaxKind::R_BRACKET) {
                self.tasks.push(JavaTask::NewArrayAfterDim(state));
                self.push_operand(0);
                return;
            }
            self.p
                .expect_diagnostic(SyntaxKind::R_BRACKET, DiagnosticKind::JExpectedRBracket);
        }
        if self.p.at(SyntaxKind::L_BRACE) {
            self.tasks.push(JavaTask::NewArrayFinish(state));
            self.tasks.push(JavaTask::ArrayInit);
        } else {
            self.last_expr = Some(state.m.complete(self.p, SyntaxKind::NEW_ARRAY_EXPR));
        }
    }

    pub(super) fn step_array_init(&mut self) {
        let Some(_depth) = vlie_common::depth::enter() else {
            self.p.depth_exceeded(DiagnosticKind::JInternalLimit);
            return;
        };
        let saved_guard = self.p.swap_no_inferred_lambda(false);
        let m = self.p.start();
        self.p
            .expect_diagnostic(SyntaxKind::L_BRACE, DiagnosticKind::JExpectedLBrace);
        let state = ArrayInitState {
            m,
            saved_guard,
            missing_comma: false,
            _depth,
        };
        // `{,}` is empty (JLS 10.6).
        if self.p.at(SyntaxKind::COMMA) && self.p.nth(1) == SyntaxKind::R_BRACE {
            self.p.bump();
        }
        if self.p.at(SyntaxKind::R_BRACE) {
            self.finish_array_init(state);
        } else {
            self.tasks.push(JavaTask::ArrayInitLoop(Box::new(state)));
            self.push_array_init_element();
        }
    }

    fn push_array_init_element(&mut self) {
        if self.p.at(SyntaxKind::L_BRACE) {
            self.tasks.push(JavaTask::ArrayInit);
        } else {
            self.push_operand(0);
        }
    }

    pub(super) fn step_array_init_loop(&mut self, mut state: Box<ArrayInitState>) {
        if self.p.eat(SyntaxKind::COMMA) {
            if self.p.at(SyntaxKind::R_BRACE) {
                self.finish_array_init(*state);
                return;
            }
            self.tasks.push(JavaTask::ArrayInitLoop(state));
            self.push_array_init_element();
        } else if !self.p.at(SyntaxKind::R_BRACE)
            && !self.p.at_end()
            && expressions::is_expr_start(self.p.current())
        {
            if !state.missing_comma {
                self.p.error_after_previous(DiagnosticKind::JExpectedComma);
                state.missing_comma = true;
            }
            self.tasks.push(JavaTask::ArrayInitLoop(state));
            self.push_array_init_element();
        } else {
            self.finish_array_init(*state);
        }
    }

    fn finish_array_init(&mut self, state: ArrayInitState) {
        if !self.p.eat(SyntaxKind::R_BRACE) {
            self.p
                .missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
        }
        state.m.complete(self.p, SyntaxKind::ARRAY_INIT_EXPR);
        self.p.swap_no_inferred_lambda(state.saved_guard);
    }

    pub(super) fn step_arg_list(&mut self) {
        let saved_guard = self.p.swap_no_inferred_lambda(false);
        let m = self.p.start();
        self.p
            .expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
        let state = ArgListState { m, saved_guard };
        if self.p.at(SyntaxKind::R_PAREN) {
            self.finish_arg_list(state);
            return;
        }
        if self.recover_annotation(DiagnosticKind::JUnexpectedInPrimaryExpression) {
            // The argument after it, if any, still reads as one.
            self.tasks.push(JavaTask::ArgListLoop(Box::new(state)));
            self.tasks.push(JavaTask::Expr { min_bp: 0 });
            return;
        }
        self.tasks.push(JavaTask::ArgListLoop(Box::new(state)));
        self.push_operand(0);
    }

    pub(super) fn step_arg_list_loop(&mut self, state: Box<ArgListState>) {
        if self.p.eat(SyntaxKind::COMMA) {
            self.tasks.push(JavaTask::ArgListLoop(state));
            self.push_operand(0);
            return;
        }
        if !self.p.at(SyntaxKind::R_PAREN)
            && !self.p.at_end()
            && expressions::is_expr_start(self.p.current())
        {
            self.p.error_after_previous(DiagnosticKind::JExpectedComma);
        }
        self.finish_arg_list(*state);
    }

    fn finish_arg_list(&mut self, state: ArgListState) {
        self.p
            .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
        state.m.complete(self.p, SyntaxKind::ARG_LIST);
        self.p.swap_no_inferred_lambda(state.saved_guard);
    }
}
