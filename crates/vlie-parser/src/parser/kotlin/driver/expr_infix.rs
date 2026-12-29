// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Postfix, infix, call-argument, index, and string-template steps for
//! [`KtDriver`].

use vlie_common::SyntaxKind;
use vlie_common::depth::DepthGuard;

use super::{KtDriver, KtTask, ValueArgListState};
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::kotlin::declarations::AfterElement;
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
                SyntaxKind::DOT | SyntaxKind::SAFE_DOT => {
                    let is_safe = self.p.at(SyntaxKind::SAFE_DOT);
                    let m = lhs.precede(self.p);
                    self.p.bump(); // . or ?.
                    if self.at_selector_expr() {
                        self.tasks.push(KtTask::PostfixDotFinish { m, is_safe });
                        self.tasks.push(KtTask::Primary);
                        return;
                    }
                    self.parse_member_name(is_safe);
                    if let Some(next_lhs) = self.finish_dot_access(m, is_safe) {
                        lhs = next_lhs;
                    } else {
                        return;
                    }
                }
                SyntaxKind::COLON_COLON => {
                    let m = lhs.precede(self.p);
                    lhs = self.finish_callable_ref(m);
                }
                SyntaxKind::QUESTION => {
                    let mut after = 1;
                    while self.p.nth(after) == SyntaxKind::QUESTION {
                        after += 1;
                    }
                    if self.p.nth(after) != SyntaxKind::COLON_COLON {
                        break;
                    }
                    let m = lhs.precede(self.p);
                    lhs = self.finish_callable_ref(m);
                }
                SyntaxKind::L_PAREN => {
                    let m = lhs.precede(self.p);
                    self.tasks.push(KtTask::PostfixAfterCallArgs { m });
                    self.tasks.push(KtTask::ValueArgList);
                    return;
                }
                SyntaxKind::L_BRACKET => {
                    let m = lhs.precede(self.p);
                    self.open_brackets(m, true);
                    return;
                }
                SyntaxKind::L_BRACE | SyntaxKind::IDENT | SyntaxKind::AT
                    if self.at_trailing_lambda() =>
                {
                    let m = lhs.precede(self.p);
                    self.tasks.push(KtTask::PostfixTrailingLambdas { m });
                    self.push_trailing_lambda();
                    return;
                }
                SyntaxKind::PLUS_PLUS | SyntaxKind::MINUS_MINUS | SyntaxKind::BANG_BANG => {
                    let m = lhs.precede(self.p);
                    self.p.bump();
                    lhs = m.complete(self.p, SyntaxKind::KT_POSTFIX_EXPR);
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

    /// Whether the token after a dot starts an expression other than a member's
    /// name, which kotlinc's parser takes as the selector and rejects later. A
    /// keyword on the next line starts a statement: the member isn't typed yet.
    fn at_selector_expr(&self) -> bool {
        match self.p.current() {
            SyntaxKind::L_BRACE | SyntaxKind::L_PAREN | SyntaxKind::STRING_TEMPLATE_START => true,
            SyntaxKind::KT_FOR_KW | SyntaxKind::KT_WHILE_KW | SyntaxKind::KT_DO_KW => {
                !self.p.has_newline_before_nth(0)
            }
            keyword => {
                keyword.is_keyword()
                    && expressions::is_expr_start(keyword)
                    && !self.p.has_newline_before_nth(0)
            }
        }
    }

    /// Parse the member's name after a dot. A keyword there is reported and
    /// stands for the name, and what starts the next declaration does not.
    fn parse_member_name(&mut self, is_safe: bool) {
        let goes_on = statements::declaration_on_new_line(self.p).is_none();
        if goes_on && self.p.at(SyntaxKind::IDENT) {
            declarations::kt_parse_name_ref(self.p);
            return;
        }
        let kind = if is_safe {
            DiagnosticKind::KExpectedIdentAfterSafeDot
        } else {
            DiagnosticKind::KExpectedIdentAfterDot
        };
        if self.p.has_newline_before_nth(0) {
            self.p.missing_token_diagnostic(kind);
            return;
        }
        self.p.error_diagnostic(kind);
        if self.p.current().is_keyword() {
            let name = self.p.start();
            self.p.bump_remap(SyntaxKind::IDENT);
            name.complete(self.p, SyntaxKind::KT_NAME_REF);
        }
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
            let trailing_follows = !self.p.at_newline_boundary() && self.at_trailing_lambda();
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
        if self.at_trailing_lambda() {
            let m = lhs.precede(self.p);
            self.tasks.push(KtTask::PostfixTrailingLambdas { m });
            self.push_trailing_lambda();
        } else {
            self.tasks.push(KtTask::PostfixLoop { lhs });
        }
    }

    pub(super) fn step_postfix_trailing_lambdas(&mut self, m: Marker) {
        if !self.p.at_newline_boundary() && self.at_trailing_lambda() {
            self.tasks.push(KtTask::PostfixTrailingLambdas { m });
            self.push_trailing_lambda();
        } else {
            let lhs = m.complete(self.p, SyntaxKind::KT_CALL_EXPR);
            self.tasks.push(KtTask::PostfixLoop { lhs });
        }
    }

    /// Whether a lambda that a call takes after its parentheses starts at the
    /// current token: `{ }`, `label@{ }` or `@Ann { }`. The `{` after a
    /// delegation expression, `by d { }`, starts the class body.
    fn at_trailing_lambda(&self) -> bool {
        !self.p.no_trailing_lambda
            && (self.p.at(SyntaxKind::L_BRACE)
                || expressions::is_trailing_labeled_lambda_start(self.p)
                || expressions::is_annotated_trailing_lambda(self.p))
    }

    /// Parse the lambda that [`at_trailing_lambda`](Self::at_trailing_lambda)
    /// found.
    fn push_trailing_lambda(&mut self) {
        if self.p.at(SyntaxKind::AT) {
            let saved_ctx = self.p.context_error_code;
            self.p
                .context_error_code
                .get_or_insert(DiagnosticKind::KUnexpectedInAnnotationArgument);
            let m = self.p.start();
            while self.p.at(SyntaxKind::AT) {
                declarations::parse_annotation(self.p);
            }
            self.tasks
                .push(KtTask::FinishAnnotatedTrailingLambda { m, saved_ctx });
        }
        if self.p.at(SyntaxKind::IDENT) {
            let m = self.p.start();
            declarations::kt_parse_name(self.p);
            self.p.bump(); // @
            self.tasks.push(KtTask::FinishTrailingLabeledLambda { m });
        }
        self.tasks.push(KtTask::Lambda);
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
            let (node_kind, err_kind) = match kind {
                expressions::InfixKind::TypeOp => {
                    let is_as =
                        self.p.at(SyntaxKind::KT_AS_KW) || self.p.at(SyntaxKind::KT_AS_SAFE_KW);
                    let type_error_code = if is_as {
                        DiagnosticKind::KUnexpectedInAsExpression
                    } else {
                        DiagnosticKind::KUnexpectedInCheckExpression
                    };
                    self.p.eat(SyntaxKind::BANG);
                    self.p.bump(); // is, as or as?
                    if types::parse_type(self.p).is_none() {
                        let em = self.p.start();
                        self.p.error_diagnostic(type_error_code);
                        em.complete(self.p, SyntaxKind::ERROR);
                    }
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
                expressions::InfixKind::InCheck => (
                    SyntaxKind::KT_IN_EXPR,
                    DiagnosticKind::KUnexpectedInCheckExpression,
                ),
                expressions::InfixKind::Elvis => (
                    SyntaxKind::KT_ELVIS_EXPR,
                    DiagnosticKind::KUnexpectedInElvisExpression,
                ),
                expressions::InfixKind::InfixCall => (
                    SyntaxKind::KT_INFIX_EXPR,
                    DiagnosticKind::KUnexpectedInExpression,
                ),
                expressions::InfixKind::Range => (
                    SyntaxKind::KT_RANGE_EXPR,
                    DiagnosticKind::KUnexpectedInRangeExpression,
                ),
                expressions::InfixKind::Regular => (
                    SyntaxKind::KT_BINARY_EXPR,
                    DiagnosticKind::KUnexpectedInExpression,
                ),
            };
            self.p.eat(SyntaxKind::BANG); // of `!in`
            self.p.bump(); // operator
            self.tasks.push(KtTask::InfixAfterRhs {
                m,
                start,
                min_bp,
                node_kind,
                err_kind,
                _depth,
            });
            self.tasks.push(KtTask::Expr { min_bp: right_bp });
            return;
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
            self.missing_expr(err_kind);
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
        // An annotation reports its own arguments.
        if saved_ctx != Some(DiagnosticKind::KUnexpectedInAnnotationArgument) {
            self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInCallArguments);
        }
        self.p.kt_expect(SyntaxKind::L_PAREN);
        self.next_value_arg(Box::new(ValueArgListState {
            m,
            saved_ctx,
            saved_no_trailing,
            in_argument_place: true,
        }));
    }

    /// Parse the next argument, or the end of the list.
    fn next_value_arg(&mut self, state: Box<ValueArgListState>) {
        if self.can_continue_value_args() {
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
        if self.p.at(SyntaxKind::STAR) {
            self.push_spread();
        } else {
            self.tasks.push(KtTask::FullExpr);
        }
    }

    pub(super) fn step_value_arg_finish(&mut self, m: Marker) {
        if self.last_expr.is_none() {
            self.missing_expr(DiagnosticKind::KEmptyCallArgument);
        }
        m.complete(self.p, SyntaxKind::KT_VALUE_ARG);
    }

    pub(super) fn step_value_arg_loop(&mut self, mut state: Box<ValueArgListState>) {
        let after = declarations::after_element(
            self.p,
            SyntaxKind::R_PAREN,
            DiagnosticKind::KUnexpectedInCallArguments,
            |p| {
                matches!(
                    p.current(),
                    SyntaxKind::SEMICOLON
                        | SyntaxKind::R_BRACE
                        | SyntaxKind::TEMPLATE_ENTRY_END
                        | SyntaxKind::STRING_TEMPLATE_END
                ) || statements::at_declaration_after_unclosed_list(p)
            },
            |p| expressions::is_expr_start(p.current()),
        );
        state.in_argument_place = after == AfterElement::Comma;
        if after == AfterElement::End {
            self.finish_value_arg_list(state);
        } else {
            self.next_value_arg(state);
        }
    }

    fn finish_value_arg_list(&mut self, state: Box<ValueArgListState>) {
        if state.in_argument_place && !self.p.at(SyntaxKind::R_PAREN) {
            let argument = self.p.start();
            let absent = self.p.start();
            absent.complete(self.p, SyntaxKind::ERROR);
            argument.complete(self.p, SyntaxKind::KT_VALUE_ARG);
            self.p.kt_expect(SyntaxKind::R_PAREN);
        } else {
            self.p
                .kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
        }
        self.p.leave_disabled_newlines(state.saved_no_trailing);
        state.m.complete(self.p, SyntaxKind::KT_VALUE_ARG_LIST);
        self.p.context_error_code = state.saved_ctx;
    }

    pub(super) fn step_string_template(&mut self, m: Marker, saved_ctx: Option<DiagnosticKind>) {
        loop {
            match self.p.current() {
                SyntaxKind::STRING_TEMPLATE_PART | SyntaxKind::STRING_REF => {
                    self.p.bump();
                }
                SyntaxKind::TEMPLATE_ENTRY_START => {
                    self.p.bump(); // ${
                    self.tasks
                        .push(KtTask::StringTemplateAfterInterp { m, saved_ctx });
                    self.tasks.push(KtTask::FullExpr);
                    return;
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
        self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_STRING_TEMPLATE_EXPR));
    }

    pub(super) fn step_string_template_after_interp(
        &mut self,
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
    ) {
        self.p
            .context_error_code
            .get_or_insert(DiagnosticKind::KUnexpectedInStringTemplate);
        if self.last_expr.is_none() {
            self.missing_expr(DiagnosticKind::KUnexpectedInStringTemplate);
        }
        expressions::skip_rest_of_interpolation(self.p);
        self.p.kt_expect(SyntaxKind::TEMPLATE_ENTRY_END);
        self.tasks.push(KtTask::StringTemplate { m, saved_ctx });
    }
}
