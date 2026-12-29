// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Switch, `try`, jump, expression-statement, and local-variable steps for
//! [`JavaDriver`].

use vlie_common::SyntaxKind;

use super::{BlockKind, ExprStmtState, JavaDriver, JavaTask, LocalVarPlace, Missing, TryState};
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::java::{declarations, lookahead, statements, types};
use crate::parser::marker::Marker;

impl JavaDriver<'_, '_> {
    pub(super) fn step_switch(&mut self, is_expr: bool) {
        let m = self.p.start();
        self.p.bump(); // switch
        self.p
            .expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
        self.tasks
            .push(JavaTask::SwitchAfterSelector { m, is_expr });
        self.push_operand(0);
    }

    pub(super) fn step_switch_after_selector(&mut self, m: Marker, is_expr: bool) {
        self.p
            .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
        let body_m = self.p.start();
        self.p
            .expect_diagnostic(SyntaxKind::L_BRACE, DiagnosticKind::JExpectedLBrace);
        let saved_guard = self.p.swap_no_inferred_lambda(false);
        self.step_switch_body_loop(m, body_m, saved_guard, is_expr);
    }

    pub(super) fn step_switch_body_loop(
        &mut self,
        switch_m: Marker,
        body_m: Marker,
        saved_guard: bool,
        is_expr: bool,
    ) {
        if self.p.at(SyntaxKind::R_BRACE) || self.p.at_end() {
            self.p.swap_no_inferred_lambda(saved_guard);
            if !self.p.eat(SyntaxKind::R_BRACE) {
                self.p
                    .missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
            }
            body_m.complete(self.p, SyntaxKind::SWITCH_BODY);
            let kind = if is_expr {
                SyntaxKind::SWITCH_EXPR
            } else {
                SyntaxKind::SWITCH_STMT
            };
            self.last_expr = Some(switch_m.complete(self.p, kind));
            return;
        }
        self.tasks.push(JavaTask::SwitchBodyLoop {
            switch_m,
            body_m,
            saved_guard,
            is_expr,
        });
        let m = self.p.start();
        if self.p.eat(SyntaxKind::CASE_KW) {
            statements::parse_case_labels(self.p);
            let continues = matches!(
                self.p.current(),
                SyntaxKind::ARROW | SyntaxKind::COLON | SyntaxKind::R_BRACE
            ) || self.p.at_ident("when")
                || self.p.at_end();
            if !continues && !self.p.at(SyntaxKind::AT) && statements::starts_statement(self.p) {
                self.p
                    .missing_token_diagnostic(DiagnosticKind::JExpectedArrow);
                self.step_switch_group_stmts(m);
                return;
            }
            if !continues {
                let em = self.p.start();
                self.p
                    .error_diagnostic(DiagnosticKind::JUnexpectedAfterCaseLabel);
                self.p.skip_into_error(em, |p| {
                    matches!(
                        p.current(),
                        SyntaxKind::ARROW
                            | SyntaxKind::COLON
                            | SyntaxKind::CASE_KW
                            | SyntaxKind::DEFAULT_KW
                            | SyntaxKind::R_BRACE
                    ) || p.at_ident("when")
                });
            }
        } else if !self.p.eat(SyntaxKind::DEFAULT_KW) {
            m.abandon(self.p);
            let em = self.p.start();
            self.p.error_diagnostic(if is_expr {
                DiagnosticKind::JUnexpectedInSwitchExpression
            } else {
                DiagnosticKind::JUnexpectedInSwitchBody
            });
            if self.p.at(SyntaxKind::AT) && self.p.nth(1) == SyntaxKind::IDENT {
                declarations::parse_annotation(self.p);
            } else {
                self.p.bump_any();
            }
            em.complete(self.p, SyntaxKind::ERROR);
            return;
        }
        if self.p.at_ident("when") {
            self.p.bump();
            let saved_guard = self.p.swap_no_inferred_lambda(true);
            self.tasks.push(JavaTask::SwitchCaseAfterGuard {
                m,
                saved_guard,
                is_expr,
            });
            self.push_operand(0);
        } else {
            self.step_switch_case_body(m, is_expr);
        }
    }

    pub(super) fn step_switch_case_body(&mut self, m: Marker, is_expr: bool) {
        if self.p.eat(SyntaxKind::COLON) {
            self.step_switch_group_stmts(m);
            return;
        }
        if !self.p.eat(SyntaxKind::ARROW) {
            self.p.error_diagnostic(DiagnosticKind::JExpectedArrow);
            m.complete(self.p, SyntaxKind::SWITCH_CASE);
            return;
        }
        let kind = SyntaxKind::SWITCH_RULE;
        if self.p.at(SyntaxKind::L_BRACE) {
            self.tasks.push(JavaTask::CompleteNode { m, kind });
            self.tasks.push(JavaTask::Block(BlockKind::Plain));
        } else if self.p.at(SyntaxKind::THROW_KW) {
            self.tasks.push(JavaTask::CompleteNode { m, kind });
            self.tasks.push(JavaTask::Stmt);
        } else if is_expr {
            let unexpected = DiagnosticKind::JUnexpectedInSwitchExpression;
            if self.recover_annotation(unexpected) {
                self.p.eat(SyntaxKind::SEMICOLON);
                m.complete(self.p, kind);
            } else {
                self.tasks.push(JavaTask::SwitchRuleAfterExpr { m });
                self.tasks.push(JavaTask::Operand {
                    min_bp: 0,
                    missing: Missing::reporting(unexpected),
                });
            }
        } else if self.p.at(SyntaxKind::R_BRACE)
            || statements::is_disallowed_switch_rule_statement_start(self.p)
        {
            // Only an expression, a block or a `throw` follows the `->` of a
            // rule (JLS 14.11.1). Any other statement still reads as one.
            self.p
                .error_diagnostic(DiagnosticKind::JUnexpectedInSwitchBody);
            self.tasks.push(JavaTask::CompleteNode { m, kind });
            if !self.p.at(SyntaxKind::R_BRACE) {
                self.tasks.push(JavaTask::Stmt);
            }
        } else {
            self.push_expr_stmt(m, kind);
        }
    }

    pub(super) fn step_switch_group_stmts(&mut self, m: Marker) {
        if matches!(
            self.p.current(),
            SyntaxKind::CASE_KW | SyntaxKind::DEFAULT_KW | SyntaxKind::R_BRACE
        ) || self.p.at_end()
        {
            m.complete(self.p, SyntaxKind::SWITCH_CASE);
        } else {
            self.tasks.push(JavaTask::SwitchGroupStmts { m });
            self.tasks.push(JavaTask::Stmt);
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
            self.push_resource(list_m, state);
        } else {
            if !self.p.at(SyntaxKind::L_BRACE) {
                self.p
                    .error_diagnostic(DiagnosticKind::JUnexpectedInTryBlock);
                if !self.p.at_end() {
                    self.p.bump_any();
                }
            }
            self.push_try_body(state);
        }
    }

    pub(super) fn step_try_resource_loop(&mut self, list_m: Marker, try_state: Box<TryState>) {
        // The last resource may end in a `;` of its own (JLS 14.20.3).
        if self.p.eat(SyntaxKind::SEMICOLON) && !self.p.at(SyntaxKind::R_PAREN) {
            self.push_resource(list_m, try_state);
            return;
        }
        self.p
            .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
        list_m.complete(self.p, SyntaxKind::RESOURCE_LIST);
        self.push_try_body(try_state);
    }

    fn push_resource(&mut self, list_m: Marker, try_state: Box<TryState>) {
        self.tasks
            .push(JavaTask::TryResourceLoop { list_m, try_state });
        if lookahead::looks_like_local_var(self.p) {
            self.tasks
                .push(JavaTask::LocalVarDecl(LocalVarPlace::Resource));
        } else {
            self.push_operand(0);
        }
    }

    fn push_try_body(&mut self, try_state: Box<TryState>) {
        self.tasks.push(JavaTask::TryClauses(try_state));
        self.tasks.push(JavaTask::Block(BlockKind::Try));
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
            self.tasks.push(JavaTask::Block(BlockKind::Plain));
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
        types::require_type(self.p);
        while self.p.eat(SyntaxKind::PIPE) {
            types::require_type(self.p);
        }
        declarations::parse_name(self.p, DiagnosticKind::JExpectedIdent);
        self.p
            .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
        self.tasks.push(JavaTask::CompleteNode {
            m,
            kind: SyntaxKind::CATCH_CLAUSE,
        });
        self.tasks.push(JavaTask::Block(BlockKind::Plain));
    }

    pub(super) fn step_return_stmt(&mut self) {
        let m = self.p.start();
        self.p.bump(); // return
        self.tasks.push(JavaTask::CompleteStmt {
            m,
            kind: SyntaxKind::RETURN_STMT,
        });
        if !self.p.at(SyntaxKind::SEMICOLON) {
            self.push_statement_operand(DiagnosticKind::JUnexpectedInReturnStatement);
        }
    }

    pub(super) fn step_throw_stmt(&mut self) {
        let m = self.p.start();
        self.p.bump(); // throw
        self.tasks.push(JavaTask::CompleteStmt {
            m,
            kind: SyntaxKind::THROW_STMT,
        });
        self.push_statement_operand(DiagnosticKind::JUnexpectedInThrowStatement);
    }

    /// Push the operand of a `return`, `throw` or `assert`. An annotation
    /// ahead of it is one fault, reported at its `@`, and the operand after
    /// it, if any, still reads as one.
    fn push_statement_operand(&mut self, annotation: DiagnosticKind) {
        if !self.p.at(SyntaxKind::AT) || lookahead::annotated_method_ref_ahead(self.p) {
            self.push_operand(0);
            return;
        }
        let em = self.p.start();
        self.p.error_diagnostic(annotation);
        declarations::parse_annotation(self.p);
        em.complete(self.p, SyntaxKind::ERROR);
        self.tasks.push(JavaTask::Expr { min_bp: 0 });
    }

    pub(super) fn step_assert_stmt(&mut self) {
        let m = self.p.start();
        self.p.bump(); // assert
        self.tasks.push(JavaTask::AssertAfterCond { m });
        if self.p.at(SyntaxKind::AT) && self.p.nth(1) != SyntaxKind::IDENT {
            let (at_start, at_end) = (self.p.current_token_start(), self.p.current_token_end());
            self.p.error_over_found_at(
                DiagnosticKind::JExpectedAnnotationName,
                at_start,
                at_end,
                at_end,
            );
            self.p.bump();
            self.tasks.push(JavaTask::Expr { min_bp: 0 });
        } else {
            self.push_statement_operand(DiagnosticKind::JUnexpectedInAssertStatement);
        }
    }

    pub(super) fn step_assert_after_cond(&mut self, m: Marker) {
        if self.p.eat(SyntaxKind::COLON) {
            self.tasks.push(JavaTask::CompleteStmt {
                m,
                kind: SyntaxKind::ASSERT_STMT,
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
        self.tasks.push(JavaTask::Block(BlockKind::Plain));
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

    /// Push an expression that stands as a statement, completing `m` as
    /// `kind` after its `;`.
    pub(super) fn push_expr_stmt(&mut self, m: Marker, kind: SyntaxKind) {
        let start = self.p.current_token_start();
        let first = self.p.nth(0);
        self.tasks
            .push(JavaTask::ExprStmtFinish(Box::new(ExprStmtState {
                m,
                kind,
                start,
                first,
            })));
        self.push_operand(0);
    }

    pub(super) fn step_expr_stmt_finish(&mut self, state: Box<ExprStmtState>) {
        // An expression past the nesting limit is reported already.
        if let Some(expr) = self
            .last_expr
            .filter(|expr| expr.kind() != SyntaxKind::ERROR)
            && !statements::is_statement_expression(expr.kind(), state.first)
        {
            let end = self.p.previous_token_text_end();
            self.p
                .error_over(DiagnosticKind::JNotAStatement, state.start, end);
        }
        self.p
            .expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
        state.m.complete(self.p, state.kind);
    }

    pub(super) fn step_local_var_decl(&mut self, place: LocalVarPlace) {
        let m = self.p.start();
        if matches!(
            self.p.current(),
            SyntaxKind::PUBLIC_KW | SyntaxKind::PRIVATE_KW | SyntaxKind::PROTECTED_KW
        ) {
            self.p.bump();
        }
        let had_modifiers = self.p.at(SyntaxKind::FINAL_KW) || self.p.at(SyntaxKind::AT);
        if had_modifiers {
            declarations::parse_modifiers(self.p);
        }
        // `final x = 1`: javac reads the name as the type and finds the name
        // missing after it.
        let lacks_type = had_modifiers
            && self.p.at(SyntaxKind::IDENT)
            && !self.p.at_ident("var")
            && matches!(
                self.p.nth(1),
                SyntaxKind::EQ | SyntaxKind::SEMICOLON | SyntaxKind::COMMA
            );
        if lacks_type {
            let at = self.p.current_token_end();
            self.p
                .error_found_at(DiagnosticKind::JMissingTypeInDeclaration, at);
        } else if self.p.at(SyntaxKind::VOID_KW) {
            // `void f() {}` in a block: no variable has this type.
            self.p
                .error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInExpression);
        } else {
            types::require_type(self.p);
        }
        self.push_declarator(m, place);
    }

    /// Parse a declarator's name and dimensions and push its initializer.
    fn push_declarator(&mut self, m: Marker, place: LocalVarPlace) {
        let decl_m = self.p.start();
        let decl_start = self.p.current_pos();
        declarations::parse_name(self.p, DiagnosticKind::JExpectedIdent);
        types::parse_dimensions(self.p);
        self.tasks.push(JavaTask::LocalVarNextDeclarator {
            m,
            decl_m,
            decl_start,
            place,
        });
        if self.p.eat(SyntaxKind::EQ) {
            self.tasks.push(JavaTask::VarInit);
        } else if place == LocalVarPlace::Resource {
            // A resource always has an initializer (JLS 14.20.3).
            self.p.missing_token_diagnostic(DiagnosticKind::JExpectedEq);
        }
    }

    pub(super) fn step_local_var_next_declarator(
        &mut self,
        m: Marker,
        decl_m: Marker,
        decl_start: usize,
        place: LocalVarPlace,
    ) {
        decl_m.complete_unless_empty(self.p, decl_start, SyntaxKind::DECLARATOR);
        if place != LocalVarPlace::Resource && self.p.eat(SyntaxKind::COMMA) {
            self.push_declarator(m, place);
            return;
        }
        if place == LocalVarPlace::Statement {
            self.p
                .expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
        }
        m.complete(self.p, SyntaxKind::LOCAL_VAR_DECL);
    }
}
