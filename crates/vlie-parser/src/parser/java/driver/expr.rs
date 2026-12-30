// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Expression parsing steps for [`JavaDriver`].

use vlie_common::SyntaxKind;

use super::annotation::AnnTask;
use super::decl::JavaDeclTask;
use super::types::JavaTypeTask;
use super::{ArgListState, ArrayInitState, JavaDriver, JavaTask, NewArrayState};
use crate::parser::java::declarations::BodyOwner;
use crate::parser::java::{declarations, expressions, lookahead, types};
use crate::parser::marker::Marker;
use vlie_common::DiagnosticKind;

impl JavaDriver<'_, '_> {
    pub(super) fn step_expr(&mut self, min_bp: u8) {
        let Some(_depth) = vlie_common::depth::enter() else {
            self.p.depth_exceeded(DiagnosticKind::JInternalLimit);
            self.last_expr = None;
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

    /// Schedule a required expression of at least `min_bp`, or report it
    /// missing where it stands, consuming nothing.
    pub(super) fn push_operand(&mut self, min_bp: u8) {
        self.tasks.push(JavaTask::Operand {
            min_bp,
            missing: super::Missing::EXPRESSION,
        });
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
            SyntaxKind::SWITCH_KW => self.tasks.push(JavaTask::SwitchExpr),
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
                if self.p.nth(suffix) == SyntaxKind::LT
                    && lookahead::parameterized_type_operand_at(self.p, suffix)
                {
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
                if lookahead::is_primitive_or_void(self.p.current())
                    || self.p.at(SyntaxKind::VOID_KW)
                {
                    if lookahead::primitive_type_operand_ahead(self.p)
                        || self.p.nth(1) == SyntaxKind::COLON_COLON
                    {
                        self.last_expr = types::parse_type(self.p);
                    } else {
                        let m = self.p.start();
                        if self.p.at(SyntaxKind::VOID_KW) {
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
                    let m = self.p.start();
                    let first = lookahead::annotations_end(self.p, 0).map(|end| self.p.nth(end));
                    if !first.is_some_and(|kind| {
                        kind == SyntaxKind::IDENT || lookahead::is_primitive_or_void(kind)
                    }) {
                        let start = self.p.current_token_start();
                        let annotations = self.p.start();
                        self.step_annotated_operand_annotations(m, annotations, start);
                        return;
                    }
                    types::parse_type(self.p);
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::NAME_EXPR));
                } else {
                    self.last_expr = None;
                }
            }
        }
    }

    pub(super) fn step_annotated_operand_annotations(
        &mut self,
        m: Marker,
        annotations: Marker,
        start: u32,
    ) {
        if self.p.at(SyntaxKind::AT) {
            self.tasks.push(JavaTask::AnnotatedOperandAnnotations {
                m,
                annotations,
                start,
            });
            self.push_ann(AnnTask::ParseAnnotation);
            return;
        }
        let end = self.p.previous_token_text_end();
        annotations.complete(self.p, SyntaxKind::ERROR);
        self.tasks
            .push(JavaTask::FinishAnnotatedOperand { m, start, end });
        self.push_prefix();
    }

    fn push_paren_or_cast_or_lambda(&mut self) {
        match lookahead::classify_parens(self.p) {
            lookahead::ParensKind::Lambda => {
                let m = self.p.start();
                if self.p.at(SyntaxKind::L_PAREN) {
                    if !expressions::parse_lambda_params(self.p) {
                        self.push_lambda_body(m);
                        return;
                    }
                } else {
                    let params = self.p.start();
                    let param = self.p.start();
                    declarations::parse_name(self.p, DiagnosticKind::JExpectedIdent);
                    param.complete(self.p, SyntaxKind::PARAM);
                    params.complete(self.p, SyntaxKind::PARAM_LIST);
                }
                self.p
                    .expect_diagnostic(SyntaxKind::ARROW, DiagnosticKind::JExpectedArrow);
                self.push_lambda_body(m);
            }
            lookahead::ParensKind::Cast => {
                let m = self.p.start();
                expressions::parse_cast_header(self.p);
                self.tasks.push(JavaTask::FinishCast { m });
                self.push_operand(expressions::PREFIX_BP);
            }
            lookahead::ParensKind::Expression => {
                let m = self.p.start();
                self.p
                    .expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
                if self.p.at(SyntaxKind::AT)
                    && self.p.nth(1) == SyntaxKind::IDENT
                    && !lookahead::annotated_method_ref_ahead(self.p)
                {
                    let start = self.p.current_token_start();
                    let em = self.p.start();
                    self.tasks.push(JavaTask::FinishParen {
                        m,
                        recovered_inner: true,
                    });
                    self.tasks.push(JavaTask::Expr { min_bp: 0 });
                    self.tasks.push(JavaTask::ParenAfterBadAnn { em, start });
                    self.push_ann(AnnTask::ParseAnnotation);
                    return;
                }
                self.tasks.push(JavaTask::FinishParen {
                    m,
                    recovered_inner: false,
                });
                self.tasks.push(JavaTask::Expr { min_bp: 0 });
            }
        }
    }

    fn push_lambda_body(&mut self, m: Marker) {
        let saved_guard = self.p.swap_no_inferred_lambda(false);
        self.tasks.push(JavaTask::FinishLambda { m, saved_guard });
        if self.p.at(SyntaxKind::L_BRACE) {
            self.tasks.push(JavaTask::Block { recovering: false });
        } else {
            self.push_operand(0);
        }
    }

    fn push_new_expr(&mut self) {
        let m = self.p.start();
        self.p.bump(); // new
        let has_targs = self.p.at(SyntaxKind::LT) && lookahead::type_args_ahead(self.p);
        let is_primitive = !has_targs && lookahead::is_primitive_or_void(self.p.current());
        self.tasks
            .push(JavaTask::AfterNewBaseType { m, is_primitive });
        self.push_type(JavaTypeTask::ParseType { with_dims: false });
        if has_targs {
            self.push_type(JavaTypeTask::TypeArgList {
                allows_diamond: false,
            });
        }
    }

    pub(super) fn step_after_new_base_type(&mut self, m: Marker, is_primitive: bool) {
        if self.last_type.is_none() && !self.p.at_end() {
            self.p
                .missing_token_diagnostic(DiagnosticKind::JExpectedIdent);
        }
        let was_primitive = is_primitive
            || self
                .last_type
                .is_some_and(|t| t.kind() == SyntaxKind::PRIMITIVE_TYPE);
        if was_primitive
            || self.p.at(SyntaxKind::L_BRACKET)
            || (self.p.at(SyntaxKind::AT) && lookahead::annotated_bracket_ahead(self.p))
        {
            self.tasks
                .push(JavaTask::NewArrayDims(Box::new(NewArrayState { m })));
            return;
        }
        if self.p.at(SyntaxKind::L_PAREN) {
            self.tasks.push(JavaTask::FinishNewExpr { m });
            self.tasks.push(JavaTask::ArgList);
        } else if self.p.at(SyntaxKind::L_BRACE) {
            self.tasks.push(JavaTask::CompleteExpr {
                m,
                kind: SyntaxKind::NEW_EXPR,
            });
            self.push_decl(JavaDeclTask::ClassBody {
                owner: BodyOwner::Other,
                reset_guard: true,
                bodies: crate::parser::java::declarations::MethodBodies::All,
            });
        } else {
            self.last_expr = Some(m.complete(self.p, SyntaxKind::NEW_EXPR));
        }
    }

    pub(super) fn step_new_array_dims(&mut self, state: Box<NewArrayState>) {
        if self.p.at(SyntaxKind::AT) {
            self.tasks.push(JavaTask::NewArrayDims(state));
            self.push_ann(AnnTask::ParseAnnotation);
            return;
        }
        loop {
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
            if self.p.at(SyntaxKind::AT) {
                self.tasks.push(JavaTask::NewArrayDims(state));
                self.push_ann(AnnTask::ParseAnnotation);
                return;
            }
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
        let state = Box::new(ArrayInitState {
            m,
            saved_guard,
            missing_comma: false,
            first: true,
            _depth,
        });
        if self.p.at(SyntaxKind::R_BRACE) {
            self.finish_array_init(*state);
        } else {
            self.tasks.push(JavaTask::ArrayInitLoop(state));
            // `{,}` is an empty initializer (JLS 10.6).
            if !(self.p.at(SyntaxKind::COMMA) && self.p.nth(1) == SyntaxKind::R_BRACE) {
                self.push_array_init_element();
            }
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
        state.first = false;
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
        let state = Box::new(ArgListState {
            m,
            saved_guard,
            first: true,
        });
        if self.p.at(SyntaxKind::R_PAREN) {
            self.finish_arg_list(*state);
            return;
        }
        if self.p.at(SyntaxKind::AT)
            && self.p.nth(1) == SyntaxKind::IDENT
            && !lookahead::annotated_method_ref_ahead(self.p)
        {
            let start = self.p.current_token_start();
            let em = self.p.start();
            self.tasks
                .push(JavaTask::ArgListAfterBadAnn { em, start, state });
            self.push_ann(AnnTask::ParseAnnotation);
            return;
        }
        self.tasks.push(JavaTask::ArgListLoop(state));
        self.push_operand(0);
    }

    pub(super) fn step_arg_list_loop(&mut self, mut state: Box<ArgListState>) {
        state.first = false;
        if self.p.at(SyntaxKind::COMMA) {
            self.p.bump();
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

    pub(super) fn finish_arg_list(&mut self, state: ArgListState) {
        self.p
            .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
        state.m.complete(self.p, SyntaxKind::ARG_LIST);
        self.p.swap_no_inferred_lambda(state.saved_guard);
    }
}
