// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Postfix, infix, call-argument, index, and string-template steps for
//! [`KtDriver`].

use vlie_common::SyntaxKind;
use vlie_common::depth::DepthGuard;

use super::{IndexState, KtDriver, KtTask, ValueArgListState};
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::kotlin::{declarations, expressions, statements, types};
use crate::parser::marker::{CompletedMarker, Marker};

impl KtDriver<'_, '_> {
    pub(super) fn step_postfix_loop(&mut self, mut lhs: CompletedMarker) {
        loop {
            if self.p.at_end() {
                break;
            }
            if self.p.at_newline_boundary() {
                match self.p.current() {
                    SyntaxKind::DOT | SyntaxKind::SAFE_DOT => {}
                    _ => break,
                }
            }
            match self.p.current() {
                SyntaxKind::DOT => {
                    let m = lhs.precede(self.p);
                    self.p.bump();
                    if self.p.at(SyntaxKind::IDENT) {
                        declarations::kt_parse_name_ref(self.p);
                    } else if self.p.current().is_keyword() {
                        let nm = self.p.start();
                        self.p.bump_remap(SyntaxKind::IDENT);
                        nm.complete(self.p, SyntaxKind::KT_NAME_REF);
                    } else if self.p.at(SyntaxKind::L_BRACE) {
                        self.tasks
                            .push(KtTask::PostfixDotFinish { m, is_safe: false });
                        self.tasks.push(KtTask::Lambda);
                        return;
                    } else if self.p.at(SyntaxKind::L_PAREN)
                        || self.p.at(SyntaxKind::STRING_TEMPLATE_START)
                    {
                        self.tasks
                            .push(KtTask::PostfixDotFinish { m, is_safe: false });
                        self.tasks.push(KtTask::Primary);
                        return;
                    } else {
                        self.p
                            .error_diagnostic(DiagnosticKind::KExpectedIdentAfterDot);
                    }
                    if let Some(next_lhs) = self.finish_dot_access(m, false) {
                        lhs = next_lhs;
                    } else {
                        return;
                    }
                }
                SyntaxKind::SAFE_DOT => {
                    let m = lhs.precede(self.p);
                    self.p.bump();
                    if self.p.at(SyntaxKind::IDENT) {
                        declarations::kt_parse_name_ref(self.p);
                    } else if self.p.current().is_keyword() {
                        let nm = self.p.start();
                        self.p.bump_remap(SyntaxKind::IDENT);
                        nm.complete(self.p, SyntaxKind::KT_NAME_REF);
                    } else if self.p.at(SyntaxKind::L_PAREN) {
                        self.tasks
                            .push(KtTask::PostfixDotFinish { m, is_safe: true });
                        self.tasks.push(KtTask::Primary);
                        return;
                    } else {
                        self.p
                            .error_diagnostic(DiagnosticKind::KExpectedIdentAfterSafeDot);
                    }
                    if let Some(next_lhs) = self.finish_dot_access(m, true) {
                        lhs = next_lhs;
                    } else {
                        return;
                    }
                }
                SyntaxKind::COLON_COLON => {
                    let m = lhs.precede(self.p);
                    self.p.bump();
                    if self.p.at(SyntaxKind::IDENT) {
                        declarations::kt_parse_name_ref(self.p);
                    } else if self.p.at(SyntaxKind::KT_CLASS_KW) {
                        self.p.bump();
                    } else {
                        self.p
                            .error_diagnostic(DiagnosticKind::KUnexpectedAfterCallableRef);
                    }
                    lhs = m.complete(self.p, SyntaxKind::KT_CALLABLE_REF);
                }
                SyntaxKind::QUESTION => {
                    let mut lookahead = 1;
                    while self.p.nth(lookahead) == SyntaxKind::QUESTION {
                        lookahead += 1;
                    }
                    if self.p.nth(lookahead) == SyntaxKind::COLON_COLON {
                        let m = lhs.precede(self.p);
                        while self.p.at(SyntaxKind::QUESTION) {
                            self.p.bump();
                        }
                        self.p.bump(); // ::
                        if self.p.at(SyntaxKind::IDENT) || self.p.at(SyntaxKind::KT_CLASS_KW) {
                            self.p.bump();
                        } else {
                            self.p
                                .error_diagnostic(DiagnosticKind::KUnexpectedAfterCallableRef);
                        }
                        lhs = m.complete(self.p, SyntaxKind::KT_CALLABLE_REF);
                    } else {
                        break;
                    }
                }
                SyntaxKind::L_PAREN => {
                    let m = lhs.precede(self.p);
                    self.tasks.push(KtTask::PostfixAfterCallArgs { m });
                    self.tasks.push(KtTask::ValueArgList);
                    return;
                }
                SyntaxKind::L_BRACKET => {
                    let m = lhs.precede(self.p);
                    let saved_ctx = self.p.context_error_code;
                    let saved_no_trailing = self.p.enter_disabled_newlines();
                    self.p.bump(); // [
                    if self.p.context_error_code.is_none() {
                        self.p.context_error_code =
                            Some(DiagnosticKind::KUnexpectedInIndexArguments);
                    }
                    if self.p.at(SyntaxKind::R_BRACKET) {
                        let em = self.p.start();
                        self.p
                            .error_context_diagnostic(DiagnosticKind::KUnexpectedInIndexArguments);
                        em.complete(self.p, SyntaxKind::ERROR);
                        if self.p.context_error_code.is_none() {
                            self.p.context_error_code =
                                Some(DiagnosticKind::KUnexpectedInIndexArguments);
                        }
                        self.p.kt_expect(SyntaxKind::R_BRACKET);
                        self.p.leave_disabled_newlines(saved_no_trailing);
                        self.p.context_error_code = saved_ctx;
                        lhs = m.complete(self.p, SyntaxKind::KT_INDEX_EXPR);
                    } else {
                        self.tasks.push(KtTask::IndexItem(Box::new(IndexState {
                            m,
                            saved_ctx,
                            saved_no_trailing,
                            first: true,
                        })));
                        return;
                    }
                }
                SyntaxKind::L_BRACE if !self.p.no_trailing_lambda => {
                    let m = lhs.precede(self.p);
                    self.tasks.push(KtTask::PostfixTrailingLambdas {
                        m,
                        first_done: true,
                    });
                    self.tasks.push(KtTask::Lambda);
                    return;
                }
                SyntaxKind::IDENT
                    if expressions::is_trailing_labeled_lambda_start(self.p)
                        && !self.p.at_newline_boundary() =>
                {
                    let m = lhs.precede(self.p);
                    self.tasks.push(KtTask::PostfixTrailingLambdas {
                        m,
                        first_done: false,
                    });
                    self.push_trailing_labeled_lambda();
                    return;
                }
                SyntaxKind::PLUS_PLUS | SyntaxKind::MINUS_MINUS | SyntaxKind::BANG_BANG => {
                    let m = lhs.precede(self.p);
                    self.p.bump();
                    lhs = m.complete(self.p, SyntaxKind::KT_POSTFIX_EXPR);
                }
                SyntaxKind::AT
                    if !self.p.no_trailing_lambda
                        && !self.p.at_newline_boundary()
                        && expressions::is_annotated_trailing_lambda(self.p) =>
                {
                    let m = lhs.precede(self.p);
                    self.tasks.push(KtTask::PostfixTrailingLambdas {
                        m,
                        first_done: false,
                    });
                    self.push_annotated_trailing_lambda();
                    return;
                }
                SyntaxKind::LT => {
                    if types::try_parse_type_arguments(self.p) {
                        let m = lhs.precede(self.p);
                        types::parse_type_arg_list(self.p);
                        lhs = m.complete(self.p, SyntaxKind::KT_CALL_EXPR);
                    } else {
                        break;
                    }
                }
                _ => break,
            }
        }
        self.last_expr = Some(lhs);
    }

    pub(super) fn step_postfix_dot_finish(&mut self, m: Marker, is_safe: bool) {
        if let Some(lhs) = self.finish_dot_access(m, is_safe) {
            self.tasks.push(KtTask::PostfixLoop { lhs });
        }
    }

    fn finish_dot_access(&mut self, m: Marker, is_safe: bool) -> Option<CompletedMarker> {
        let kind = if is_safe {
            SyntaxKind::KT_SAFE_ACCESS_EXPR
        } else {
            SyntaxKind::KT_DOT_EXPR
        };
        let mut lhs = m.complete(self.p, kind);
        if self.p.at(SyntaxKind::LT) && types::try_parse_type_arguments(self.p) {
            let m_inner = lhs.precede(self.p);
            types::parse_type_arg_list(self.p);
            lhs = m_inner.complete(self.p, SyntaxKind::KT_CALL_EXPR);
            let trailing_follows = !self.p.no_trailing_lambda
                && !self.p.at_newline_boundary()
                && (self.p.at(SyntaxKind::L_BRACE)
                    || (self.p.at(SyntaxKind::AT)
                        && expressions::is_annotated_trailing_lambda(self.p)));
            if self.p.at(SyntaxKind::L_PAREN) {
                let m_outer = lhs.precede(self.p);
                self.tasks.push(KtTask::PostfixDotCallFinish { m_outer });
                self.tasks.push(KtTask::ValueArgList);
                return None;
            } else if !trailing_follows {
                let m_outer = lhs.precede(self.p);
                lhs = m_outer.complete(self.p, SyntaxKind::KT_CALL_EXPR);
            }
        }
        Some(lhs)
    }

    pub(super) fn step_postfix_after_call_args(&mut self, m: Marker) {
        let lhs = m.complete(self.p, SyntaxKind::KT_CALL_EXPR);
        if !self.p.no_trailing_lambda
            && (self.p.at(SyntaxKind::L_BRACE)
                || expressions::is_trailing_labeled_lambda_start(self.p)
                || (self.p.at(SyntaxKind::AT) && expressions::is_annotated_trailing_lambda(self.p)))
        {
            let m2 = lhs.precede(self.p);
            self.tasks.push(KtTask::PostfixTrailingLambdas {
                m: m2,
                first_done: true,
            });
            if self.p.at(SyntaxKind::AT) {
                self.push_annotated_trailing_lambda();
            } else if expressions::is_trailing_labeled_lambda_start(self.p) {
                self.push_trailing_labeled_lambda();
            } else {
                self.tasks.push(KtTask::Lambda);
            }
        } else {
            self.tasks.push(KtTask::PostfixLoop { lhs });
        }
    }

    pub(super) fn step_postfix_trailing_lambdas(&mut self, m: Marker, allow_more: bool) {
        if allow_more
            && self.p.at(SyntaxKind::L_BRACE)
            && !self.p.at_newline_boundary()
            && !self.p.no_trailing_lambda
        {
            self.tasks.push(KtTask::PostfixTrailingLambdas {
                m,
                first_done: true,
            });
            self.tasks.push(KtTask::Lambda);
        } else {
            let lhs = m.complete(self.p, SyntaxKind::KT_CALL_EXPR);
            self.tasks.push(KtTask::PostfixLoop { lhs });
        }
    }

    fn push_trailing_labeled_lambda(&mut self) {
        let lbl = self.p.start();
        declarations::kt_parse_name(self.p);
        self.p.bump(); // @
        self.tasks
            .push(KtTask::FinishTrailingLabeledLambda { m: lbl });
        self.tasks.push(KtTask::Lambda);
    }

    fn push_annotated_trailing_lambda(&mut self) {
        let saved_ctx = self.p.context_error_code;
        if self.p.context_error_code.is_none() {
            self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInAnnotationArgument);
        }
        let ann_m = self.p.start();
        while self.p.at(SyntaxKind::AT) {
            declarations::parse_annotation(self.p);
        }
        self.tasks.push(KtTask::FinishAnnotatedTrailingLambda {
            m: ann_m,
            saved_ctx,
        });
        if expressions::is_trailing_labeled_lambda_start(self.p) {
            self.push_trailing_labeled_lambda();
        } else {
            self.tasks.push(KtTask::Lambda);
        }
    }

    pub(super) fn step_index_item(&mut self, state: Box<IndexState>) {
        if state.first {
            self.tasks.push(KtTask::IndexAfterItem(state));
            self.tasks.push(KtTask::EnclosedExpr);
        } else if self.p.eat(SyntaxKind::COMMA) {
            if self.p.at(SyntaxKind::R_BRACKET) {
                self.finish_index(state);
                return;
            }
            self.tasks.push(KtTask::IndexAfterItem(state));
            self.tasks.push(KtTask::EnclosedExpr);
        } else {
            self.finish_index(state);
        }
    }

    pub(super) fn step_index_after_item(&mut self, mut state: Box<IndexState>) {
        if self.last_expr.is_none() {
            self.p
                .error_context_diagnostic(DiagnosticKind::KUnexpectedInIndexArguments);
            let em = self.p.start();
            em.complete(self.p, SyntaxKind::ERROR);
        }
        expressions::skip_to_index_recovery(self.p);
        state.first = false;
        self.tasks.push(KtTask::IndexItem(state));
    }

    fn finish_index(&mut self, state: Box<IndexState>) {
        if self.p.context_error_code.is_none() {
            self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInIndexArguments);
        }
        self.p.kt_expect(SyntaxKind::R_BRACKET);
        self.p.leave_disabled_newlines(state.saved_no_trailing);
        self.p.context_error_code = state.saved_ctx;
        let lhs = state.m.complete(self.p, SyntaxKind::KT_INDEX_EXPR);
        self.tasks.push(KtTask::PostfixLoop { lhs });
    }

    pub(super) fn step_infix_loop(&mut self, start: usize, min_bp: u8, _depth: DepthGuard) {
        let mut lhs = self
            .last_expr
            .expect("invariant: InfixLoop entered with an expression lhs");
        loop {
            if self.p.at_end() || self.p.interrupted_with_newline() {
                break;
            }
            let Some((left_bp, right_bp, kind)) = expressions::infix_binding_power(self.p) else {
                break;
            };
            if left_bp < min_bp {
                break;
            }
            let m = lhs.precede(self.p);
            match kind {
                expressions::InfixKind::TypeOp => {
                    let is_as =
                        self.p.at(SyntaxKind::KT_AS_KW) || self.p.at(SyntaxKind::KT_AS_SAFE_KW);
                    let type_error_code = if is_as {
                        DiagnosticKind::KUnexpectedInAsExpression
                    } else {
                        DiagnosticKind::KUnexpectedInCheckExpression
                    };
                    if self.p.at(SyntaxKind::BANG) {
                        self.p.bump();
                        self.p.bump();
                    } else {
                        self.p.bump();
                    }
                    types::require_type(self.p, type_error_code);
                    let node_kind = if is_as {
                        SyntaxKind::KT_AS_EXPR
                    } else {
                        SyntaxKind::KT_IS_EXPR
                    };
                    lhs = m.complete(self.p, node_kind);
                    self.tasks.push(KtTask::InfixLoop {
                        start,
                        min_bp,
                        _depth,
                    });
                    self.tasks.push(KtTask::PostfixLoop { lhs });
                    return;
                }
                expressions::InfixKind::InCheck => {
                    if self.p.at(SyntaxKind::BANG) {
                        self.p.bump();
                        self.p.bump();
                    } else {
                        self.p.bump();
                    }
                    self.tasks.push(KtTask::InfixAfterRhs {
                        m,
                        start,
                        min_bp,
                        node_kind: SyntaxKind::KT_IN_EXPR,
                        err_kind: DiagnosticKind::KUnexpectedInCheckExpression,
                        _depth,
                    });
                    self.tasks.push(KtTask::Expr { min_bp: right_bp });
                    return;
                }
                expressions::InfixKind::Elvis => {
                    self.p.bump();
                    self.tasks.push(KtTask::InfixAfterRhs {
                        m,
                        start,
                        min_bp,
                        node_kind: SyntaxKind::KT_ELVIS_EXPR,
                        err_kind: DiagnosticKind::KUnexpectedInElvisExpression,
                        _depth,
                    });
                    self.tasks.push(KtTask::Expr { min_bp: right_bp });
                    return;
                }
                expressions::InfixKind::InfixCall => {
                    self.p.bump();
                    self.tasks.push(KtTask::InfixAfterRhs {
                        m,
                        start,
                        min_bp,
                        node_kind: SyntaxKind::KT_INFIX_EXPR,
                        err_kind: DiagnosticKind::KUnexpectedInExpression,
                        _depth,
                    });
                    self.tasks.push(KtTask::Expr { min_bp: right_bp });
                    return;
                }
                expressions::InfixKind::Range => {
                    self.p.bump();
                    self.tasks.push(KtTask::InfixAfterRhs {
                        m,
                        start,
                        min_bp,
                        node_kind: SyntaxKind::KT_RANGE_EXPR,
                        err_kind: DiagnosticKind::KUnexpectedInRangeExpression,
                        _depth,
                    });
                    self.tasks.push(KtTask::Expr { min_bp: right_bp });
                    return;
                }
                expressions::InfixKind::Regular => {
                    self.p.bump();
                    self.tasks.push(KtTask::InfixAfterRhs {
                        m,
                        start,
                        min_bp,
                        node_kind: SyntaxKind::KT_BINARY_EXPR,
                        err_kind: DiagnosticKind::KUnexpectedInExpression,
                        _depth,
                    });
                    self.tasks.push(KtTask::Expr { min_bp: right_bp });
                    return;
                }
            }
        }
        if self.p.current_pos() > start {
            self.p.refuel();
        }
        self.last_expr = Some(lhs);
    }

    pub(super) fn step_infix_after_rhs(
        &mut self,
        m: Marker,
        start: usize,
        min_bp: u8,
        node_kind: SyntaxKind,
        err_kind: DiagnosticKind,
        _depth: DepthGuard,
    ) {
        if self.last_expr.is_none() {
            let em = self.p.start();
            self.p.error_diagnostic(err_kind);
            em.complete(self.p, SyntaxKind::ERROR);
        }
        let lhs = m.complete(self.p, node_kind);
        self.tasks.push(KtTask::InfixLoop {
            start,
            min_bp,
            _depth,
        });
        self.tasks.push(KtTask::PostfixLoop { lhs });
    }

    pub(super) fn step_value_arg_list(&mut self) {
        let saved_ctx = self.p.context_error_code;
        let m = self.p.start();
        let saved_no_trailing = self.p.enter_disabled_newlines();
        if self.p.context_error_code.is_none() {
            self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInCallArguments);
        }
        self.p.kt_expect(SyntaxKind::L_PAREN);
        let mut state = Box::new(ValueArgListState {
            m,
            saved_ctx,
            saved_no_trailing,
            in_argument_place: true,
            before: usize::MAX,
        });
        if self.can_continue_value_args() {
            state.before = self.p.current_pos();
            self.tasks.push(KtTask::ValueArgLoop(state));
            self.push_value_arg();
        } else {
            self.finish_value_arg_list(state);
        }
    }

    fn can_continue_value_args(&self) -> bool {
        !self.p.at(SyntaxKind::R_PAREN)
            && !self.p.at_end()
            && !statements::at_declaration_after_unclosed_list(self.p)
    }

    fn push_value_arg(&mut self) {
        let m = self.p.start();
        if self.p.at(SyntaxKind::IDENT) && self.p.nth(1) == SyntaxKind::EQ {
            declarations::kt_parse_name_ref(self.p);
            self.p.bump();
        }
        self.tasks.push(KtTask::ValueArgFinish { m });
        // `*array` passes an array's elements, in an argument's place alone.
        if self.p.at(SyntaxKind::STAR) {
            let m = self.p.start();
            self.p.bump();
            self.tasks.push(KtTask::FinishUnary {
                m,
                kind: SyntaxKind::KT_SPREAD_EXPR,
            });
        }
        self.tasks.push(KtTask::FullExpr);
    }

    pub(super) fn step_value_arg_finish(&mut self, m: Marker) {
        if self.last_expr.is_none() {
            self.p.error_diagnostic(DiagnosticKind::KEmptyCallArgument);
            let err = self.p.start();
            err.complete(self.p, SyntaxKind::ERROR);
        }
        m.complete(self.p, SyntaxKind::KT_VALUE_ARG);
    }

    pub(super) fn step_value_arg_loop(&mut self, mut state: Box<ValueArgListState>) {
        state.in_argument_place = self.p.eat(SyntaxKind::COMMA);
        if !state.in_argument_place && !self.p.at(SyntaxKind::R_PAREN) {
            if matches!(
                self.p.current(),
                SyntaxKind::SEMICOLON
                    | SyntaxKind::R_BRACE
                    | SyntaxKind::TEMPLATE_ENTRY_END
                    | SyntaxKind::STRING_TEMPLATE_END
            ) {
                self.finish_value_arg_list(state);
                return;
            }
            if self.p.current_pos() == state.before {
                self.p
                    .error_and_bump_diagnostic(DiagnosticKind::KUnexpectedInCallArguments);
            } else if self.can_continue_value_args() {
                // `f(1 2)`: what follows still reads as an argument.
                self.p
                    .error_diagnostic(DiagnosticKind::KUnexpectedInCallArguments);
            }
        }
        if self.can_continue_value_args() {
            state.before = self.p.current_pos();
            self.tasks.push(KtTask::ValueArgLoop(state));
            self.push_value_arg();
        } else {
            self.finish_value_arg_list(state);
        }
    }

    fn finish_value_arg_list(&mut self, state: Box<ValueArgListState>) {
        if state.in_argument_place && !self.p.at(SyntaxKind::R_PAREN) {
            let argument = self.p.start();
            let absent = self.p.start();
            absent.complete(self.p, SyntaxKind::ERROR);
            argument.complete(self.p, SyntaxKind::KT_VALUE_ARG);
        }
        if self.p.context_error_code.is_none() {
            self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInCallArguments);
        }
        self.p.kt_expect(SyntaxKind::R_PAREN);
        self.p.leave_disabled_newlines(state.saved_no_trailing);
        state.m.complete(self.p, SyntaxKind::KT_VALUE_ARG_LIST);
        self.p.context_error_code = state.saved_ctx;
    }

    pub(super) fn step_string_template(
        &mut self,
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        inner_saved_ctx: Option<DiagnosticKind>,
    ) {
        loop {
            match self.p.current() {
                SyntaxKind::STRING_TEMPLATE_PART | SyntaxKind::STRING_REF => {
                    self.p.bump();
                }
                SyntaxKind::TEMPLATE_ENTRY_START => {
                    self.p.bump(); // ${
                    self.tasks.push(KtTask::StringTemplateAfterInterp {
                        m,
                        saved_ctx,
                        inner_saved_ctx,
                    });
                    self.push_required_expr(DiagnosticKind::KUnexpectedInStringTemplate);
                    return;
                }
                SyntaxKind::TEMPLATE_ENTRY_END => {
                    self.p
                        .error_diagnostic(DiagnosticKind::KUnexpectedInStringTemplate);
                    self.p.bump();
                }
                SyntaxKind::STRING_TEMPLATE_END => {
                    self.p.bump();
                    break;
                }
                SyntaxKind::EOF => break,
                _ => {
                    self.p
                        .error_and_bump_diagnostic(DiagnosticKind::KUnexpectedInStringTemplate);
                }
            }
        }
        self.p.context_error_code = saved_ctx;
        let _ = inner_saved_ctx;
        self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_STRING_TEMPLATE_EXPR));
    }

    pub(super) fn step_string_template_after_interp(
        &mut self,
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        inner_saved_ctx: Option<DiagnosticKind>,
    ) {
        if self.p.context_error_code.is_none() {
            self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInStringTemplate);
        }
        expressions::skip_rest_of_interpolation(self.p);
        self.p.kt_expect(SyntaxKind::TEMPLATE_ENTRY_END);
        self.tasks.push(KtTask::StringTemplate {
            m,
            saved_ctx,
            inner_saved_ctx,
        });
    }
}
