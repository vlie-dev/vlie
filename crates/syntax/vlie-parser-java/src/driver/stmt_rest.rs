// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Switch, `try`, jump, expression-statement, and local-variable steps for
//! [`JavaDriver`].

use vlie_syntax_kind::SyntaxKind;

use super::annotation::AnnTask;
use super::pattern::JavaPatternTask;
use super::types::JavaTypeTask;
use super::{ExprStmtState, JavaDriver, JavaTask, LocalVarState, StatementExprStart, TryState};
use crate::{declarations, lookahead, recovery, statements, types};
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::parser::marker::Marker;

impl JavaDriver<'_, '_> {
    pub(super) fn step_switch_stmt(&mut self) {
        let m = self.p.start();
        self.p.bump(); // switch
        self.p
            .expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
        self.tasks.push(JavaTask::SwitchStmtAfterSelector { m });
        self.push_operand(0);
    }

    pub(super) fn step_switch_stmt_after_selector(&mut self, m: Marker) {
        self.p
            .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
        let body_m = self.p.start();
        self.p
            .expect_diagnostic(SyntaxKind::L_BRACE, DiagnosticKind::JExpectedLBrace);
        self.step_switch_stmt_body_loop(m, body_m);
    }

    pub(super) fn step_switch_stmt_body_loop(&mut self, switch_m: Marker, body_m: Marker) {
        crate::recovery::resync_in_switch_body(self.p);
        if self.p.at(SyntaxKind::R_BRACE) || self.p.at_end() {
            if !self.p.eat(SyntaxKind::R_BRACE) {
                self.p
                    .missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
            }
            body_m.complete(self.p, SyntaxKind::SWITCH_BODY);
            switch_m.complete(self.p, SyntaxKind::SWITCH_STMT);
            return;
        }
        self.tasks
            .push(JavaTask::SwitchStmtBodyLoop { switch_m, body_m });
        self.step_switch_case();
    }

    /// Parse one switch-statement group (`case ...:` / `default:` / arrow rule),
    /// shared between `switch` statement bodies and block-level orphaned switch
    /// groups (`J01076`).
    pub(super) fn step_switch_case(&mut self) {
        let m = self.p.start();
        if self.p.eat(SyntaxKind::CASE_KW) {
            self.tasks.push(JavaTask::SwitchStmtAfterCaseLabels { m });
            self.push_pat(JavaPatternTask::CaseLabels { first: true });
            return;
        } else if self.p.eat(SyntaxKind::DEFAULT_KW) {
            // default
        } else {
            let em = self.p.start();
            self.p
                .error_diagnostic(DiagnosticKind::JUnexpectedInSwitchBody);
            if self.p.at(SyntaxKind::AT) && self.p.nth(1) == SyntaxKind::IDENT {
                m.abandon(self.p);
                self.tasks.push(JavaTask::SwitchStmtBadAnn { em });
                self.push_ann(AnnTask::ParseAnnotation);
                return;
            } else if !self.p.at_end() {
                self.p.bump_any();
            }
            em.complete(self.p, SyntaxKind::ERROR);
            m.abandon(self.p);
            return;
        }
        self.step_switch_stmt_case_when(m);
    }

    pub(super) fn step_switch_stmt_after_case_labels(&mut self, m: Marker) {
        if !self.p.at(SyntaxKind::ARROW)
            && !self.p.at(SyntaxKind::COLON)
            && !self.p.at(SyntaxKind::AT)
            && !self.p.at_ident("when")
            && !self.p.at(SyntaxKind::R_BRACE)
            && !self.p.at_end()
            && statements::starts_statement(self.p)
        {
            self.p
                .missing_token_diagnostic(DiagnosticKind::JExpectedArrow);
            self.step_switch_stmt_colon_stmts(m);
            return;
        }
        if !self.p.at(SyntaxKind::ARROW)
            && !self.p.at(SyntaxKind::COLON)
            && !self.p.at_ident("when")
            && !self.p.at(SyntaxKind::R_BRACE)
            && !self.p.at_end()
        {
            let em = self.p.start();
            self.p
                .error_diagnostic(DiagnosticKind::JUnexpectedAfterCaseLabel);
            self.p.skip_into_error(em, |p| {
                p.at(SyntaxKind::ARROW)
                    || p.at(SyntaxKind::COLON)
                    || p.at_ident("when")
                    || p.at(SyntaxKind::CASE_KW)
                    || p.at(SyntaxKind::DEFAULT_KW)
                    || p.at(SyntaxKind::R_BRACE)
            });
        }
        self.step_switch_stmt_case_when(m);
    }

    fn step_switch_stmt_case_when(&mut self, m: Marker) {
        if self.p.at_ident("when") {
            self.p.bump();
            let saved_guard = self.p.swap_no_inferred_lambda(true);
            self.tasks
                .push(JavaTask::SwitchStmtCaseAfterGuard { m, saved_guard });
            self.push_operand(0);
        } else {
            self.step_switch_stmt_case_body(m);
        }
    }

    pub(super) fn step_switch_stmt_case_after_guard(&mut self, m: Marker, saved_guard: bool) {
        self.p.swap_no_inferred_lambda(saved_guard);
        self.step_switch_stmt_case_body(m);
    }

    fn step_switch_stmt_case_body(&mut self, m: Marker) {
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
                self.tasks.push(JavaTask::ThrowStmt);
            } else if self.p.at(SyntaxKind::R_BRACE) {
                // A rule's body is a statement, so no expression is missing.
                self.p
                    .error_diagnostic(DiagnosticKind::JUnexpectedInSwitchBody);
                m.complete(self.p, SyntaxKind::SWITCH_RULE);
            } else if statements::is_disallowed_switch_rule_statement_start(self.p) {
                self.p
                    .error_diagnostic(DiagnosticKind::JUnexpectedInSwitchBody);
                self.tasks.push(JavaTask::CompleteNode {
                    m,
                    kind: SyntaxKind::SWITCH_RULE,
                });
                self.tasks.push(JavaTask::Stmt);
            } else {
                self.push_expr_stmt(m, SyntaxKind::SWITCH_RULE);
            }
        } else if self.p.eat(SyntaxKind::COLON) {
            self.step_switch_stmt_colon_stmts(m);
        } else {
            self.p.error_diagnostic(DiagnosticKind::JExpectedArrow);
            m.complete(self.p, SyntaxKind::SWITCH_CASE);
        }
    }

    pub(super) fn step_switch_stmt_colon_stmts(&mut self, m: Marker) {
        recovery::resync_after_fault(self.p, recovery::ResyncStops::STATEMENTS);
        if !self.p.at(SyntaxKind::CASE_KW)
            && !self.p.at(SyntaxKind::DEFAULT_KW)
            && !self.p.at(SyntaxKind::R_BRACE)
            && !self.p.at_end()
        {
            self.tasks.push(JavaTask::SwitchStmtColonStmts { m });
            self.tasks.push(JavaTask::Stmt);
        } else {
            m.complete(self.p, SyntaxKind::SWITCH_CASE);
        }
    }

    pub(super) fn step_try_stmt(&mut self) {
        let m = self.p.start();
        self.p.bump(); // try
        let state = Box::new(TryState { m });
        if self.p.at(SyntaxKind::L_PAREN) {
            let list_m = self.p.start();
            self.p
                .expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
            self.step_try_resource_loop(list_m, state, true);
        } else {
            if !self.p.at(SyntaxKind::L_BRACE) {
                self.p
                    .error_diagnostic(DiagnosticKind::JUnexpectedInTryBlock);
                if !self.p.at_end() {
                    self.p.bump_any();
                }
            }
            self.step_try_body_block(state);
        }
    }

    pub(super) fn step_try_resource_loop(
        &mut self,
        list_m: Marker,
        try_state: Box<TryState>,
        first: bool,
    ) {
        if first {
            // The list holds a resource at least (JLS 14.20.3).
            self.tasks.push(JavaTask::TryResourceLoop {
                list_m,
                try_state,
                first: false,
            });
            self.push_resource();
        } else if self.p.eat(SyntaxKind::SEMICOLON) {
            if self.p.at(SyntaxKind::R_PAREN) {
                self.finish_resource_list(list_m, try_state);
                return;
            }
            self.tasks.push(JavaTask::TryResourceLoop {
                list_m,
                try_state,
                first: false,
            });
            self.push_resource();
        } else {
            self.finish_resource_list(list_m, try_state);
        }
    }

    fn finish_resource_list(&mut self, list_m: Marker, try_state: Box<TryState>) {
        self.p
            .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
        list_m.complete(self.p, SyntaxKind::RESOURCE_LIST);
        self.step_try_body_block(try_state);
    }

    fn push_resource(&mut self) {
        if lookahead::looks_like_local_var(self.p) {
            let m = self.p.start();
            self.push_first_declarator_for_resource(m);
        } else {
            self.push_operand(0);
        }
    }

    pub(super) fn step_try_body_block(&mut self, try_state: Box<TryState>) {
        let block_m = self.p.start();
        self.p
            .expect_diagnostic(SyntaxKind::L_BRACE, DiagnosticKind::JExpectedLBrace);
        self.step_try_body_loop(block_m, try_state);
    }

    pub(super) fn step_try_body_loop(&mut self, block_m: Marker, try_state: Box<TryState>) {
        recovery::resync_after_fault(self.p, recovery::ResyncStops::STATEMENTS);
        if !self.p.at(SyntaxKind::R_BRACE) && !self.p.at_end() {
            if self.p.at(SyntaxKind::AT)
                && self.p.nth(1) == SyntaxKind::IDENT
                && declarations::looks_like_dangling_modifiers_before_rbrace(self.p)
            {
                let start = self.p.current_token_start();
                let m = self.p.start();
                declarations::parse_modifiers(self.p);
                let missing_type = self.p.start();
                self.p
                    .error_before_current(DiagnosticKind::JUnexpectedInTryBlock, start);
                missing_type.complete(self.p, SyntaxKind::ERROR);
                m.complete(self.p, SyntaxKind::LOCAL_VAR_DECL);
                self.tasks
                    .push(JavaTask::TryBodyLoop { block_m, try_state });
            } else {
                self.tasks
                    .push(JavaTask::TryBodyLoop { block_m, try_state });
                self.tasks.push(JavaTask::Stmt);
            }
            return;
        }
        if !self.p.eat(SyntaxKind::R_BRACE) {
            self.p
                .missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
        }
        block_m.complete(self.p, SyntaxKind::BLOCK);
        self.step_try_clauses(try_state);
    }

    pub(super) fn step_try_clauses(&mut self, try_state: Box<TryState>) {
        if self.p.at(SyntaxKind::CATCH_KW) {
            self.tasks.push(JavaTask::TryClauses(try_state));
            self.push_catch_clause();
            return;
        }
        if self.p.at(SyntaxKind::FINALLY_KW) {
            let fm = self.p.start();
            self.p.bump(); // finally
            self.tasks.push(JavaTask::CompleteNode {
                m: try_state.m,
                kind: SyntaxKind::TRY_STMT,
            });
            self.tasks.push(JavaTask::CompleteNode {
                m: fm,
                kind: SyntaxKind::FINALLY_CLAUSE,
            });
            self.tasks.push(JavaTask::Block { recovering: false });
            return;
        }
        try_state.m.complete(self.p, SyntaxKind::TRY_STMT);
    }

    pub(super) fn push_catch_clause(&mut self) {
        let m = self.p.start();
        self.p.bump(); // catch
        self.p
            .expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
        declarations::parse_modifiers(self.p);
        if types::parse_type(self.p).is_none() {
            self.p.error_diagnostic(DiagnosticKind::JExpectedType);
        }
        while self.p.eat(SyntaxKind::PIPE) {
            if types::parse_type(self.p).is_none() {
                self.p.error_diagnostic(DiagnosticKind::JExpectedType);
            }
        }
        declarations::parse_name(self.p, DiagnosticKind::JExpectedIdent);
        self.p
            .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
        self.tasks.push(JavaTask::CompleteNode {
            m,
            kind: SyntaxKind::CATCH_CLAUSE,
        });
        self.tasks.push(JavaTask::Block { recovering: false });
    }

    pub(super) fn step_return_stmt(&mut self) {
        let m = self.p.start();
        self.p.bump(); // return
        if !self.p.at(SyntaxKind::SEMICOLON) {
            if self.p.at(SyntaxKind::AT) && !lookahead::annotated_method_ref_ahead(self.p) {
                let em = self.p.start();
                self.p
                    .error_diagnostic(DiagnosticKind::JUnexpectedInReturnStatement);
                declarations::parse_annotation(self.p);
                em.complete(self.p, SyntaxKind::ERROR);
            }
            self.tasks.push(JavaTask::CompleteStmt {
                m,
                kind: SyntaxKind::RETURN_STMT,
                expect_semi: true,
            });
            self.push_operand(0);
        } else {
            self.p
                .expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
            m.complete(self.p, SyntaxKind::RETURN_STMT);
        }
    }

    pub(super) fn step_throw_stmt(&mut self) {
        let m = self.p.start();
        self.p.bump(); // throw
        if self.p.at(SyntaxKind::AT) && self.p.nth(1) == SyntaxKind::IDENT {
            let em = self.p.start();
            self.p
                .error_diagnostic(DiagnosticKind::JUnexpectedInThrowStatement);
            declarations::parse_annotation(self.p);
            em.complete(self.p, SyntaxKind::ERROR);
        }
        self.tasks.push(JavaTask::CompleteStmt {
            m,
            kind: SyntaxKind::THROW_STMT,
            expect_semi: true,
        });
        self.push_operand(0);
    }

    pub(super) fn step_assert_stmt(&mut self) {
        let m = self.p.start();
        self.p.bump(); // assert
        if self.p.at(SyntaxKind::AT) {
            if self.p.nth(1) == SyntaxKind::IDENT {
                let em = self.p.start();
                self.p
                    .error_diagnostic(DiagnosticKind::JUnexpectedInAssertStatement);
                declarations::parse_annotation(self.p);
                em.complete(self.p, SyntaxKind::ERROR);
            } else {
                let (at_start, at_end) = (self.p.current_token_start(), self.p.current_token_end());
                self.p.error_over_found_at(
                    DiagnosticKind::JExpectedAnnotationName,
                    at_start,
                    at_end,
                    at_end,
                );
                self.p.bump();
            }
        }
        self.tasks.push(JavaTask::AssertAfterCond { m });
        self.push_operand(0);
    }

    pub(super) fn step_assert_after_cond(&mut self, m: Marker) {
        if self.p.eat(SyntaxKind::COLON) {
            self.tasks.push(JavaTask::CompleteStmt {
                m,
                kind: SyntaxKind::ASSERT_STMT,
                expect_semi: true,
            });
            self.push_operand(0);
        } else {
            self.p
                .expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
            m.complete(self.p, SyntaxKind::ASSERT_STMT);
        }
    }

    pub(super) fn step_sync_stmt(&mut self) {
        let m = self.p.start();
        self.p.bump(); // synchronized
        self.p
            .expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
        self.tasks.push(JavaTask::SyncAfterExpr { m });
        self.push_operand(0);
    }

    pub(super) fn step_sync_after_expr(&mut self, m: Marker) {
        self.p
            .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
        self.tasks.push(JavaTask::CompleteNode {
            m,
            kind: SyntaxKind::SYNCHRONIZED_STMT,
        });
        self.tasks.push(JavaTask::Block { recovering: false });
    }

    pub(super) fn step_labeled_stmt(&mut self) {
        let m = self.p.start();
        declarations::parse_name(self.p, DiagnosticKind::JExpectedIdent);
        self.p.bump(); // :
        self.tasks.push(JavaTask::CompleteNode {
            m,
            kind: SyntaxKind::LABELED_STMT,
        });
        self.tasks.push(JavaTask::Stmt);
    }

    pub(super) fn step_yield_stmt(&mut self) {
        let m = self.p.start();
        self.p.bump(); // yield
        self.tasks.push(JavaTask::YieldFinish { m });
        self.tasks.push(JavaTask::Expr { min_bp: 0 });
    }

    pub(super) fn step_expr_stmt(&mut self) {
        let m = self.p.start();
        self.push_expr_stmt(m, SyntaxKind::EXPR_STMT);
    }

    /// Push an expression that stands as a statement, completing `m` as
    /// `kind` after its `;`.
    pub(super) fn push_expr_stmt(&mut self, m: Marker, kind: SyntaxKind) {
        let expr = self.statement_expr_start();
        self.tasks
            .push(JavaTask::ExprStmtFinish(Box::new(ExprStmtState {
                m,
                kind,
                expr,
            })));
        self.push_operand(0);
    }

    /// The start of the statement expression about to be read, for
    /// [`Self::check_statement_expr`] once it is.
    pub(super) fn statement_expr_start(&self) -> StatementExprStart {
        StatementExprStart {
            start: self.p.current_token_start(),
            first: self.p.nth(0),
        }
    }

    /// Reports the expression just read, which starts at `expr`, where it is
    /// no statement expression (JLS 14.8), as javac's `checkExprStat` does
    /// for an expression statement, a `switch` rule and each operand of a
    /// `for`'s initialization and update.
    pub(super) fn check_statement_expr(&mut self, expr: StatementExprStart) {
        // A missing expression and one past the nesting limit are reported
        // already.
        if let Some(read) = self
            .last_expr
            .filter(|read| read.kind() != SyntaxKind::ERROR)
            && !statements::is_statement_expression(read.kind(), expr.first)
        {
            let end = self.p.previous_token_text_end();
            self.p
                .error_over(DiagnosticKind::JNotAStatement, expr.start, end);
        }
    }

    pub(super) fn step_expr_stmt_finish(&mut self, state: ExprStmtState) {
        self.check_statement_expr(state.expr);
        self.p
            .expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
        state.m.complete(self.p, state.kind);
    }

    pub(super) fn step_local_var_decl(&mut self, expect_semi: bool) {
        let m = self.p.start();
        if self.p.at(SyntaxKind::PUBLIC_KW)
            || self.p.at(SyntaxKind::PRIVATE_KW)
            || self.p.at(SyntaxKind::PROTECTED_KW)
        {
            self.p.bump();
        }
        if self.p.at(SyntaxKind::FINAL_KW) || self.p.at(SyntaxKind::AT) {
            self.tasks
                .push(JavaTask::LocalVarAfterMods { m, expect_semi });
            self.push_ann(AnnTask::Modifiers);
            return;
        }
        self.push_local_var_type(m, expect_semi);
    }

    pub(super) fn step_local_var_next_declarator(
        &mut self,
        mut decl_m: Marker,
        mut decl_start: usize,
        state: Box<LocalVarState>,
    ) {
        loop {
            decl_m.complete_unless_empty(self.p, decl_start, SyntaxKind::DECLARATOR);
            if state.more_declarators && self.p.eat(SyntaxKind::COMMA) {
                let d = self.p.start();
                let start = self.p.current_pos();
                declarations::parse_name(self.p, DiagnosticKind::JExpectedIdent);
                declarations::parse_extra_dims_public(self.p);
                if self.p.eat(SyntaxKind::EQ) {
                    self.tasks.push(JavaTask::LocalVarNextDeclarator {
                        decl_m: d,
                        decl_start: start,
                        state,
                    });
                    self.tasks.push(JavaTask::VarInit);
                    return;
                }
                decl_m = d;
                decl_start = start;
                continue;
            }
            if state.expect_semi {
                self.p
                    .expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
            }
            state.m.complete(self.p, SyntaxKind::LOCAL_VAR_DECL);
            return;
        }
    }

    pub(super) fn step_local_var_after_mods(&mut self, m: Marker, expect_semi: bool) {
        let is_var = self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "var";
        if !is_var
            && self.p.at(SyntaxKind::IDENT)
            && matches!(
                self.p.nth(1),
                SyntaxKind::EQ | SyntaxKind::SEMICOLON | SyntaxKind::COMMA
            )
        {
            let at = self.p.current_token_end();
            self.p
                .error_found_at(DiagnosticKind::JMissingTypeInDeclaration, at);
            types::parse_type(self.p);
            let decl_m = self.p.start();
            let decl_start = self.p.current_pos();
            let state = Box::new(LocalVarState {
                m,
                expect_semi,
                more_declarators: true,
            });
            if self.p.eat(SyntaxKind::EQ) {
                self.tasks.push(JavaTask::LocalVarNextDeclarator {
                    decl_m,
                    decl_start,
                    state,
                });
                self.tasks.push(JavaTask::VarInit);
            } else {
                self.step_local_var_next_declarator(decl_m, decl_start, state);
            }
            return;
        }
        self.push_local_var_type(m, expect_semi);
    }

    fn push_local_var_type(&mut self, m: Marker, expect_semi: bool) {
        // Unlike a method result, a local variable cannot have a void type.
        if self.p.at(SyntaxKind::VOID_KW) {
            self.p
                .error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInExpression);
            self.push_local_var_declarator(m, expect_semi);
        } else {
            self.tasks
                .push(JavaTask::LocalVarAfterType { m, expect_semi });
            self.push_type(JavaTypeTask::ParseType { with_dims: true });
        }
    }

    pub(super) fn step_local_var_after_type(&mut self, m: Marker, expect_semi: bool) {
        if self.last_type.is_none() && !self.p.at_end() {
            let missing_type = self.p.start();
            self.p.error_diagnostic(DiagnosticKind::JExpectedType);
            missing_type.complete(self.p, SyntaxKind::ERROR);
        }
        self.push_local_var_declarator(m, expect_semi);
    }

    fn push_local_var_declarator(&mut self, m: Marker, expect_semi: bool) {
        let decl_m = self.p.start();
        let decl_start = self.p.current_pos();
        declarations::parse_name(self.p, DiagnosticKind::JExpectedIdent);
        declarations::parse_extra_dims_public(self.p);
        let state = Box::new(LocalVarState {
            m,
            expect_semi,
            more_declarators: true,
        });
        if self.p.eat(SyntaxKind::EQ) {
            self.tasks.push(JavaTask::LocalVarNextDeclarator {
                decl_m,
                decl_start,
                state,
            });
            self.tasks.push(JavaTask::VarInit);
        } else {
            self.step_local_var_next_declarator(decl_m, decl_start, state);
        }
    }

    fn push_first_declarator_for_resource(&mut self, m: Marker) {
        if self.p.at(SyntaxKind::PUBLIC_KW)
            || self.p.at(SyntaxKind::PRIVATE_KW)
            || self.p.at(SyntaxKind::PROTECTED_KW)
        {
            self.p.bump();
        }
        if self.p.at(SyntaxKind::FINAL_KW) || self.p.at(SyntaxKind::AT) {
            self.tasks.push(JavaTask::ResourceVarAfterMods { m });
            self.push_ann(AnnTask::Modifiers);
            return;
        }
        self.push_resource_var_type(m);
    }

    pub(super) fn step_resource_var_after_mods(&mut self, m: Marker) {
        let is_var = self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "var";
        if !is_var
            && self.p.at(SyntaxKind::IDENT)
            && matches!(
                self.p.nth(1),
                SyntaxKind::EQ | SyntaxKind::SEMICOLON | SyntaxKind::COMMA
            )
        {
            let at = self.p.current_token_end();
            self.p
                .error_found_at(DiagnosticKind::JMissingTypeInDeclaration, at);
            let decl = self.p.start();
            declarations::parse_name(self.p, DiagnosticKind::JExpectedIdent);
            declarations::parse_extra_dims_public(self.p);
            if self.p.eat(SyntaxKind::EQ) {
                self.tasks.push(JavaTask::CompleteNode {
                    m,
                    kind: SyntaxKind::LOCAL_VAR_DECL,
                });
                self.tasks.push(JavaTask::CompleteNode {
                    m: decl,
                    kind: SyntaxKind::DECLARATOR,
                });
                self.tasks.push(JavaTask::VarInit);
                return;
            }
            self.p.missing_token_diagnostic(DiagnosticKind::JExpectedEq);
            decl.complete(self.p, SyntaxKind::DECLARATOR);
            m.complete(self.p, SyntaxKind::LOCAL_VAR_DECL);
            return;
        }
        self.push_resource_var_type(m);
    }

    fn push_resource_var_type(&mut self, m: Marker) {
        if self.p.at(SyntaxKind::VOID_KW) {
            self.p
                .error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInExpression);
            self.push_resource_var_declarator(m);
        } else {
            self.tasks.push(JavaTask::ResourceVarAfterType { m });
            self.push_type(JavaTypeTask::ParseType { with_dims: true });
        }
    }

    pub(super) fn step_resource_var_after_type(&mut self, m: Marker) {
        if self.last_type.is_none() && !self.p.at_end() {
            self.p.error_diagnostic(DiagnosticKind::JExpectedType);
        }
        self.push_resource_var_declarator(m);
    }

    fn push_resource_var_declarator(&mut self, m: Marker) {
        let decl_m = self.p.start();
        let decl_start = self.p.current_pos();
        declarations::parse_name(self.p, DiagnosticKind::JExpectedIdent);
        declarations::parse_extra_dims_public(self.p);
        if self.p.eat(SyntaxKind::EQ) {
            self.tasks.push(JavaTask::ResourceVarFinish {
                m,
                decl_m,
                decl_start,
            });
            self.tasks.push(JavaTask::VarInit);
        } else {
            self.p.missing_token_diagnostic(DiagnosticKind::JExpectedEq);
            decl_m.complete_unless_empty(self.p, decl_start, SyntaxKind::DECLARATOR);
            m.complete(self.p, SyntaxKind::LOCAL_VAR_DECL);
        }
    }
}
