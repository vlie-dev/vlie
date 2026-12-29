// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Postfix, infix, ternary, variable-initializer, and switch-expression steps
//! for [`JavaDriver`].

use vlie_common::SyntaxKind;
use vlie_common::depth::DepthGuard;

use super::{JavaDriver, JavaTask, TernaryState};
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::java::{declarations, expressions, patterns, statements, types};
use crate::parser::marker::Marker;

impl JavaDriver<'_, '_> {
    pub(super) fn step_postfix_infix_loop(
        &mut self,
        start: usize,
        min_bp: u8,
        _depth: DepthGuard,
    ) {
        let mut lhs = self
            .last_expr
            .expect("invariant: PostfixInfixLoop entered with an expression lhs");
        loop {
            // Postfix: ++, --
            if matches!(
                self.p.current(),
                SyntaxKind::PLUS_PLUS | SyntaxKind::MINUS_MINUS
            ) {
                if 29 < min_bp {
                    break;
                }
                let m = lhs.precede(self.p);
                self.p.bump();
                lhs = m.complete(self.p, SyntaxKind::POSTFIX_EXPR);
                continue;
            }

            match self.p.current() {
                SyntaxKind::DOT if 31 >= min_bp => {
                    let m = lhs.precede(self.p);
                    self.p.bump(); // .
                    if self.p.at(SyntaxKind::CLASS_KW) {
                        self.p.bump();
                        lhs = m.complete(self.p, SyntaxKind::CLASS_LITERAL_EXPR);
                        continue;
                    }
                    if self.p.at(SyntaxKind::THIS_KW) && expressions::after_name(self.p) {
                        self.p.bump();
                        lhs = m.complete(self.p, SyntaxKind::THIS_EXPR);
                        continue;
                    }
                    if self.p.at(SyntaxKind::SUPER_KW) {
                        self.p.bump();
                        lhs = m.complete(self.p, SyntaxKind::SUPER_EXPR);
                        continue;
                    }
                    if self.p.at(SyntaxKind::NEW_KW) {
                        self.p.bump(); // new
                        if self.p.at(SyntaxKind::LT) && types::try_type_arguments(self.p) {
                            types::parse_type_arg_list(self.p);
                        }
                        types::parse_type(self.p);
                        if self.p.at(SyntaxKind::L_PAREN) {
                            self.tasks.push(JavaTask::AfterNewAfterDot {
                                m,
                                start,
                                min_bp,
                                _depth,
                            });
                            self.tasks.push(JavaTask::ArgList);
                            return;
                        }
                        if self.p.at(SyntaxKind::L_BRACE) {
                            declarations::parse_class_body(self.p);
                        }
                        lhs = m.complete(self.p, SyntaxKind::NEW_EXPR);
                        continue;
                    }
                    let mut had_type_args = false;
                    if self.p.at(SyntaxKind::LT) && types::try_type_arguments(self.p) {
                        types::parse_type_arg_list(self.p);
                        had_type_args = true;
                    }
                    if self.p.at(SyntaxKind::SUPER_KW) {
                        self.p.bump();
                        if self.p.at(SyntaxKind::L_PAREN) {
                            self.tasks.push(JavaTask::CompleteAndResumeLoop {
                                m,
                                kind: SyntaxKind::CALL_EXPR,
                                start,
                                min_bp,
                                _depth,
                            });
                            self.tasks.push(JavaTask::ArgList);
                            return;
                        }
                        lhs = m.complete(self.p, SyntaxKind::SUPER_EXPR);
                        continue;
                    }
                    if had_type_args && self.p.at(SyntaxKind::THIS_KW) {
                        self.p.bump();
                        if self.p.at(SyntaxKind::L_PAREN) {
                            self.tasks.push(JavaTask::CompleteAndResumeLoop {
                                m,
                                kind: SyntaxKind::CALL_EXPR,
                                start,
                                min_bp,
                                _depth,
                            });
                            self.tasks.push(JavaTask::ArgList);
                            return;
                        }
                        lhs = m.complete(self.p, SyntaxKind::THIS_EXPR);
                        continue;
                    }
                    while self.p.at(SyntaxKind::AT) {
                        declarations::parse_annotation(self.p);
                    }
                    if self.p.at(SyntaxKind::THIS_KW) {
                        self.p.error_beside_frontier(DiagnosticKind::JThisAsIdentifier);
                        let name = self.p.start();
                        self.p.bump();
                        name.complete(self.p, SyntaxKind::NAME_REF);
                    } else {
                        declarations::parse_name_ref(self.p, DiagnosticKind::JExpectedIdent);
                    }
                    if self.p.at(SyntaxKind::L_PAREN) {
                        if had_type_args {
                            self.tasks.push(JavaTask::CompleteAndResumeLoop {
                                m,
                                kind: SyntaxKind::CALL_EXPR,
                                start,
                                min_bp,
                                _depth,
                            });
                            self.tasks.push(JavaTask::ArgList);
                            return;
                        }
                        let fa = m.complete(self.p, SyntaxKind::FIELD_ACCESS_EXPR);
                        let call = fa.precede(self.p);
                        self.tasks.push(JavaTask::AfterDotFieldCall {
                            m: call,
                            start,
                            min_bp,
                            _depth,
                        });
                        self.tasks.push(JavaTask::ArgList);
                        return;
                    }
                    lhs = m.complete(self.p, SyntaxKind::FIELD_ACCESS_EXPR);
                    continue;
                }
                SyntaxKind::L_BRACKET if 31 >= min_bp => {
                    if self.p.nth(1) == SyntaxKind::R_BRACKET
                        && (matches!(
                            self.p.nth(2),
                            SyntaxKind::COLON_COLON | SyntaxKind::L_BRACKET
                        ) || matches!(
                            lhs.kind(),
                            SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR
                        ))
                    {
                        let lhs_ty = lhs.change_kind(self.p, SyntaxKind::CLASS_TYPE);
                        let array_m = lhs_ty.precede(self.p);
                        self.p.bump();
                        self.p.bump();
                        let mut cur = array_m.complete(self.p, SyntaxKind::ARRAY_TYPE);
                        while self.p.at(SyntaxKind::L_BRACKET)
                            && self.p.nth(1) == SyntaxKind::R_BRACKET
                        {
                            let outer = cur.precede(self.p);
                            self.p.bump();
                            self.p.bump();
                            cur = outer.complete(self.p, SyntaxKind::ARRAY_TYPE);
                        }
                        if !self.p.at(SyntaxKind::COLON_COLON) {
                            let m = cur.precede(self.p);
                            cur = m.complete(self.p, SyntaxKind::NAME_EXPR);
                        }
                        lhs = cur;
                        continue;
                    }
                    let m = lhs.precede(self.p);
                    self.p.bump(); // [
                    self.tasks.push(JavaTask::AfterArrayIndex {
                        m,
                        start,
                        min_bp,
                        _depth,
                    });
                    self.tasks.push(JavaTask::Expr { min_bp: 0 });
                    return;
                }
                SyntaxKind::L_PAREN if 31 >= min_bp => {
                    let m = lhs.precede(self.p);
                    self.tasks.push(JavaTask::CompleteAndResumeLoop {
                        m,
                        kind: SyntaxKind::CALL_EXPR,
                        start,
                        min_bp,
                        _depth,
                    });
                    self.tasks.push(JavaTask::ArgList);
                    return;
                }
                SyntaxKind::COLON_COLON if 31 >= min_bp => {
                    let m = lhs.precede(self.p);
                    self.p.bump(); // ::
                    if self.p.at(SyntaxKind::LT) && types::try_type_arguments(self.p) {
                        types::parse_type_arg_list(self.p);
                    }
                    if self.p.at(SyntaxKind::NEW_KW) {
                        self.p.bump();
                    } else if self.p.at(SyntaxKind::IDENT) {
                        declarations::parse_name_ref(self.p, DiagnosticKind::JExpectedIdent);
                    } else {
                        self.p
                            .error_diagnostic(DiagnosticKind::JUnexpectedAfterMethodRef);
                        if !self.p.at_end()
                            && !self.p.at(SyntaxKind::SEMICOLON)
                            && !self.p.at(SyntaxKind::R_BRACE)
                            && !self.p.at(SyntaxKind::R_PAREN)
                        {
                            self.p.bump_any();
                        }
                    }
                    lhs = m.complete(self.p, SyntaxKind::METHOD_REF_EXPR);
                    continue;
                }
                _ => {}
            }

            let Some((l_bp, r_bp)) = expressions::infix_binding_power(self.p.current()) else {
                break;
            };
            if l_bp < min_bp {
                break;
            }

            if self.p.at(SyntaxKind::QUESTION) {
                let m = lhs.precede(self.p);
                self.p.bump(); // ?
                let state = Box::new(TernaryState {
                    m,
                    start,
                    min_bp,
                    r_bp,
                    _depth,
                });
                if self.p.at(SyntaxKind::AT) && !expressions::starts_annotated_method_ref(self.p) {
                    let err_start = self.p.current_token_start();
                    let em = self.p.start();
                    declarations::parse_annotation(self.p);
                    self.p.error_before_current(
                        DiagnosticKind::JUnexpectedInTernaryExpression,
                        err_start,
                    );
                    em.complete(self.p, SyntaxKind::ERROR);
                    self.last_expr = Some(lhs); // non-None so TernaryAfterThen skips missing-then error
                    self.step_ternary_after_then(state);
                } else {
                    self.tasks.push(JavaTask::TernaryAfterThen(state));
                    self.tasks.push(JavaTask::Expr { min_bp: 0 });
                }
                return;
            }

            if self.p.at(SyntaxKind::INSTANCEOF_KW) {
                let m = lhs.precede(self.p);
                self.p.bump();
                patterns::parse_pattern(self.p);
                lhs = m.complete(self.p, SyntaxKind::INSTANCEOF_EXPR);
                continue;
            }

            let kind = if expressions::is_assignment_op(self.p.current()) {
                SyntaxKind::ASSIGN_EXPR
            } else {
                SyntaxKind::BINARY_EXPR
            };
            let m = lhs.precede(self.p);
            self.p.bump();
            self.tasks.push(JavaTask::CompleteAndResumeLoop {
                m,
                kind,
                start,
                min_bp,
                _depth,
            });
            self.tasks.push(JavaTask::Operand { min_bp: r_bp });
            return;
        }

        if self.p.current_pos() > start {
            self.p.refuel();
        }
        self.last_expr = Some(lhs);
    }

    pub(super) fn step_ternary_after_then(&mut self, state: Box<TernaryState>) {
        if self.last_expr.is_none() && !self.p.at_end() {
            self.p
                .error_diagnostic(DiagnosticKind::JUnexpectedInTernaryExpression);
            self.p.bump_any();
        }
        self.p
            .expect_diagnostic(SyntaxKind::COLON, DiagnosticKind::JExpectedColon);
        if self.p.at(SyntaxKind::AT) && !expressions::starts_annotated_method_ref(self.p) {
            let err_start = self.p.current_token_start();
            let em = self.p.start();
            declarations::parse_annotation(self.p);
            self.p
                .error_before_current(DiagnosticKind::JUnexpectedInTernaryExpression, err_start);
            em.complete(self.p, SyntaxKind::ERROR);
            let cm = state.m.complete(self.p, SyntaxKind::TERNARY_EXPR);
            self.last_expr = Some(cm);
            self.step_postfix_infix_loop(state.start, state.min_bp, state._depth);
        } else {
            let r_bp = state.r_bp;
            self.tasks.push(JavaTask::TernaryAfterElse(state));
            self.tasks.push(JavaTask::Expr { min_bp: r_bp });
        }
    }

    pub(super) fn step_after_operand(&mut self) {
        if self.last_expr.is_none() && !self.p.at_end() {
            let em = self.p.start();
            if matches!(
                self.p.current(),
                SyntaxKind::SEMICOLON
                    | SyntaxKind::R_PAREN
                    | SyntaxKind::R_BRACE
                    | SyntaxKind::COMMA
            ) {
                self.p.error_diagnostic(DiagnosticKind::JExpectedExpr);
            } else {
                self.p
                    .error_diagnostic(DiagnosticKind::JUnexpectedInExpression);
            }
            em.complete(self.p, SyntaxKind::ERROR);
        }
    }

    pub(super) fn step_var_init(&mut self) {
        if self.p.at(SyntaxKind::L_BRACE) {
            self.tasks.push(JavaTask::ArrayInit);
        } else if matches!(
            self.p.current(),
            SyntaxKind::SEMICOLON | SyntaxKind::COMMA | SyntaxKind::R_PAREN | SyntaxKind::R_BRACE
        ) || self.p.at_end()
        {
            let em = self.p.start();
            self.p.error_diagnostic(DiagnosticKind::JExpectedExpr);
            em.complete(self.p, SyntaxKind::ERROR);
        } else {
            self.tasks.push(JavaTask::AfterVarInitExpr);
            self.tasks.push(JavaTask::Expr { min_bp: 0 });
        }
    }

    pub(super) fn step_after_var_init_expr(&mut self) {
        if self.last_expr.is_some() {
            return;
        }
        if (expressions::is_infix_op(self.p.current())
            || expressions::is_assignment_op(self.p.current()))
            && !expressions::is_expr_start(self.p.current())
        {
            let m = self.p.start();
            self.p
                .error_diagnostic(DiagnosticKind::JUnexpectedInExpression);
            self.p.bump();
            self.tasks.push(JavaTask::CompleteStrayOp { m });
            self.tasks.push(JavaTask::Expr { min_bp: 0 });
            return;
        }
        if !self.p.at_end()
            && !matches!(
                self.p.current(),
                SyntaxKind::SEMICOLON
                    | SyntaxKind::COMMA
                    | SyntaxKind::R_PAREN
                    | SyntaxKind::R_BRACE
            )
        {
            self.p
                .error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInExpression);
        }
    }

    pub(super) fn step_switch_expr(&mut self) {
        let m = self.p.start();
        self.p.bump(); // switch
        self.p
            .expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
        self.tasks.push(JavaTask::SwitchExprAfterSelector { m });
        self.tasks.push(JavaTask::Expr { min_bp: 0 });
    }

    pub(super) fn step_switch_expr_after_selector(&mut self, m: Marker) {
        self.p
            .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
        let body_m = self.p.start();
        self.p
            .expect_diagnostic(SyntaxKind::L_BRACE, DiagnosticKind::JExpectedLBrace);
        let saved_guard = self.p.swap_no_inferred_lambda(false);
        self.step_switch_expr_body_loop(m, body_m, saved_guard);
    }

    pub(super) fn step_switch_expr_body_loop(
        &mut self,
        switch_m: Marker,
        body_m: Marker,
        saved_guard: bool,
    ) {
        if self.p.at(SyntaxKind::R_BRACE) || self.p.at_end() {
            self.p.swap_no_inferred_lambda(saved_guard);
            if !self.p.eat(SyntaxKind::R_BRACE) {
                self.p
                    .missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
            }
            body_m.complete(self.p, SyntaxKind::SWITCH_BODY);
            self.last_expr = Some(switch_m.complete(self.p, SyntaxKind::SWITCH_EXPR));
            return;
        }
        self.tasks.push(JavaTask::SwitchExprBodyLoop {
            switch_m,
            body_m,
            saved_guard,
        });
        let m = self.p.start();
        if self.p.eat(SyntaxKind::CASE_KW) {
            statements::parse_case_label_public(self.p);
            while self.p.eat(SyntaxKind::COMMA) {
                statements::parse_case_label_public(self.p);
            }
        } else if self.p.eat(SyntaxKind::DEFAULT_KW) {
            // default
        } else {
            self.p
                .error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInSwitchExpression);
            m.abandon(self.p);
            return;
        }
        if self.p.at_ident("when") {
            self.p.bump();
            let guard_saved = self.p.swap_no_inferred_lambda(true);
            self.tasks.push(JavaTask::SwitchExprCaseAfterGuard {
                m,
                saved_guard: guard_saved,
            });
            self.tasks.push(JavaTask::Expr { min_bp: 0 });
        } else {
            self.step_switch_expr_case_body(m);
        }
    }

    pub(super) fn step_switch_expr_case_after_guard(&mut self, m: Marker, saved_guard: bool) {
        self.p.swap_no_inferred_lambda(saved_guard);
        self.step_switch_expr_case_body(m);
    }

    fn step_switch_expr_case_body(&mut self, m: Marker) {
        if self.p.eat(SyntaxKind::ARROW) {
            if self.p.at(SyntaxKind::L_BRACE) {
                self.tasks.push(JavaTask::CompleteNode {
                    m,
                    kind: SyntaxKind::SWITCH_RULE,
                });
                self.tasks.push(JavaTask::Block { recovering: false });
            } else if self.p.at(SyntaxKind::THROW_KW) {
                self.tasks.push(JavaTask::CompleteNode {
                    m,
                    kind: SyntaxKind::SWITCH_RULE,
                });
                self.tasks.push(JavaTask::Stmt);
            } else if self.p.at(SyntaxKind::AT) && self.p.nth(1) == SyntaxKind::IDENT {
                let start = self.p.current_token_start();
                let em = self.p.start();
                declarations::parse_annotation(self.p);
                self.p
                    .error_before_current(DiagnosticKind::JUnexpectedInSwitchExpression, start);
                em.complete(self.p, SyntaxKind::ERROR);
                self.p.eat(SyntaxKind::SEMICOLON);
                m.complete(self.p, SyntaxKind::SWITCH_RULE);
            } else {
                self.tasks.push(JavaTask::SwitchExprRuleAfterExpr { m });
                self.tasks.push(JavaTask::Expr { min_bp: 0 });
            }
        } else if self.p.eat(SyntaxKind::COLON) {
            self.step_switch_expr_colon_stmts(m);
        } else {
            self.p.error_diagnostic(DiagnosticKind::JExpectedArrow);
            m.complete(self.p, SyntaxKind::SWITCH_CASE);
        }
    }

    pub(super) fn step_switch_expr_colon_stmts(&mut self, m: Marker) {
        if !self.p.at(SyntaxKind::CASE_KW)
            && !self.p.at(SyntaxKind::DEFAULT_KW)
            && !self.p.at(SyntaxKind::R_BRACE)
            && !self.p.at_end()
        {
            self.tasks.push(JavaTask::SwitchExprColonStmts { m });
            self.tasks.push(JavaTask::Stmt);
        } else {
            m.complete(self.p, SyntaxKind::SWITCH_CASE);
        }
    }
}
