// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Statement and block parsing steps for [`JavaDriver`].

use vlie_syntax_kind::SyntaxKind;

use super::annotation::AnnTask;
use super::decl::JavaDeclTask;
use super::pattern::JavaPatternTask;
use super::{ForState, JavaDriver, JavaTask};
use crate::{declarations, expressions, lookahead, statements, types};
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::parser::marker::Marker;

impl JavaDriver<'_, '_> {
    pub(super) fn step_block(&mut self, recovering: bool) {
        let m = self.p.start();
        self.p
            .expect_diagnostic(SyntaxKind::L_BRACE, DiagnosticKind::JExpectedLBrace);
        self.step_block_loop(m, recovering);
    }

    pub(super) fn step_block_loop(&mut self, m: Marker, recovering: bool) {
        if !self.p.at_end() && (recovering || !self.p.at(SyntaxKind::R_BRACE)) {
            if self.p.at(SyntaxKind::CASE_KW) || self.p.at(SyntaxKind::DEFAULT_KW) {
                // A rule's block reads its own orphaned groups, without passing
                // through `step_stmt`, so this level counts against the budget here.
                let Some(depth) = vlie_runtime::depth::enter() else {
                    self.p.depth_exceeded(DiagnosticKind::JInternalLimit);
                    self.tasks.push(JavaTask::BlockLoop { m, recovering });
                    return;
                };
                let err_m = self.p.start();
                self.p
                    .error_diagnostic(DiagnosticKind::JOrphanedCaseOrDefault);
                self.tasks.push(JavaTask::BlockLoop { m, recovering });
                self.tasks.push(JavaTask::DropDepth(depth));
                self.step_orphaned_switch_groups(err_m);
                return;
            }
            self.tasks.push(JavaTask::BlockAfterStmt { m, recovering });
            self.tasks.push(JavaTask::Stmt);
            return;
        }
        self.finish_block(m, recovering);
    }

    fn finish_block(&mut self, m: Marker, recovering: bool) {
        if recovering {
            if self.p.has_remaining_tokens() {
                let tail = self.p.start();
                while self.p.has_remaining_tokens() {
                    self.p.bump();
                }
                tail.complete(self.p, SyntaxKind::ERROR);
            }
        } else if !self.p.eat(SyntaxKind::R_BRACE) {
            self.p
                .missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
        }
        self.last_expr = Some(m.complete(self.p, SyntaxKind::BLOCK));
    }

    pub(super) fn step_orphaned_switch_groups(&mut self, err_m: Marker) {
        if self.p.at(SyntaxKind::R_BRACE) || self.p.at_end() {
            err_m.complete(self.p, SyntaxKind::ERROR);
            return;
        }
        self.tasks.push(JavaTask::OrphanedSwitchGroups { err_m });
        self.step_switch_case();
    }

    pub(super) fn step_stmt(&mut self) {
        let Some(depth) = vlie_runtime::depth::enter() else {
            self.p.depth_exceeded(DiagnosticKind::JInternalLimit);
            return;
        };
        self.tasks.push(JavaTask::DropDepth(depth));
        match self.p.current() {
            SyntaxKind::L_BRACE => self.tasks.push(JavaTask::Block { recovering: false }),
            SyntaxKind::IF_KW => self.tasks.push(JavaTask::IfStmt),
            SyntaxKind::FOR_KW => self.tasks.push(JavaTask::ForStmt),
            SyntaxKind::WHILE_KW => self.tasks.push(JavaTask::WhileStmt),
            SyntaxKind::DO_KW => self.tasks.push(JavaTask::DoWhileStmt),
            SyntaxKind::SWITCH_KW => self.tasks.push(JavaTask::SwitchStmt),
            SyntaxKind::TRY_KW => self.tasks.push(JavaTask::TryStmt),
            SyntaxKind::RETURN_KW => self.tasks.push(JavaTask::ReturnStmt),
            SyntaxKind::THROW_KW => self.tasks.push(JavaTask::ThrowStmt),
            SyntaxKind::BREAK_KW => statements::parse_break_stmt(self.p),
            SyntaxKind::CONTINUE_KW => statements::parse_continue_stmt(self.p),
            SyntaxKind::ASSERT_KW => self.tasks.push(JavaTask::AssertStmt),
            SyntaxKind::SYNCHRONIZED_KW => self.tasks.push(JavaTask::SyncStmt),
            SyntaxKind::ELSE_KW
            | SyntaxKind::CATCH_KW
            | SyntaxKind::FINALLY_KW
            | SyntaxKind::DEFAULT_KW
            | SyntaxKind::CASE_KW => self.push_orphaned_clause(),
            SyntaxKind::SEMICOLON => {
                let m = self.p.start();
                self.p.bump();
                m.complete(self.p, SyntaxKind::EMPTY_STMT);
            }
            SyntaxKind::IDENT
                if self.p.current_text() == "yield" && lookahead::looks_like_yield_stmt(self.p) =>
            {
                self.tasks.push(JavaTask::YieldStmt);
            }
            SyntaxKind::IDENT if self.p.nth(1) == SyntaxKind::COLON => {
                self.tasks.push(JavaTask::LabeledStmt);
            }
            SyntaxKind::CLASS_KW | SyntaxKind::INTERFACE_KW | SyntaxKind::ENUM_KW => {
                self.push_decl(JavaDeclTask::TypeDecl(lookahead::Scope::Local));
            }
            SyntaxKind::AT if self.p.nth(1) == SyntaxKind::INTERFACE_KW => {
                self.push_decl(JavaDeclTask::TypeDecl(lookahead::Scope::Local));
            }
            SyntaxKind::IDENT if lookahead::record_decl_at(self.p, 0, lookahead::Scope::Local) => {
                self.push_decl(JavaDeclTask::TypeDecl(lookahead::Scope::Local));
            }
            _ => {
                if self.p.at(SyntaxKind::AT)
                    && !matches!(self.p.nth(1), SyntaxKind::IDENT | SyntaxKind::INTERFACE_KW)
                {
                    let (at_start, at_end) =
                        (self.p.current_token_start(), self.p.current_token_end());
                    self.p.error_over_found_at(
                        DiagnosticKind::JUnexpectedInStatement,
                        at_start,
                        at_end,
                        at_end,
                    );
                    self.p.bump();
                    return;
                }
                if lookahead::looks_like_local_type_decl(self.p) {
                    if self.p.at(SyntaxKind::STATIC_KW) {
                        self.p
                            .error_diagnostic(DiagnosticKind::JUnexpectedInStatement);
                    }
                    self.push_decl(JavaDeclTask::TypeDecl(lookahead::Scope::Local));
                } else if self.p.at(SyntaxKind::PUBLIC_KW)
                    || self.p.at(SyntaxKind::PRIVATE_KW)
                    || self.p.at(SyntaxKind::PROTECTED_KW)
                {
                    self.tasks
                        .push(JavaTask::LocalVarDecl { expect_semi: true });
                } else if lookahead::looks_like_type_without_name(self.p) {
                    let m = self.p.start();
                    self.parse_type_as_expression();
                    self.p.expect_diagnostic(
                        SyntaxKind::SEMICOLON,
                        DiagnosticKind::JExpectedSemicolon,
                    );
                    m.complete(self.p, SyntaxKind::EXPR_STMT);
                } else if lookahead::looks_like_local_var(self.p) {
                    self.tasks
                        .push(JavaTask::LocalVarDecl { expect_semi: true });
                } else if expressions::is_expr_start(self.p.current())
                    || lookahead::is_primitive_or_void(self.p.current())
                    || self.p.at(SyntaxKind::VOID_KW)
                    || (self.p.at(SyntaxKind::LT) && lookahead::type_args_ahead(self.p))
                {
                    self.tasks.push(JavaTask::ExprStmt);
                } else if statements::is_stray_operator_statement(self.p) {
                    let kind = if self.p.at(SyntaxKind::EQ) {
                        DiagnosticKind::JExpectedType
                    } else {
                        DiagnosticKind::JUnexpectedInStatement
                    };
                    let m = self.p.start();
                    self.tasks.push(JavaTask::CompleteStmt {
                        m,
                        kind: SyntaxKind::EXPR_STMT,
                        expect_semi: true,
                    });
                    self.push_stray_operator(kind);
                } else {
                    self.p
                        .error_diagnostic(DiagnosticKind::JUnexpectedInStatement);
                    if !self.p.at_end() {
                        self.p.bump_any();
                    }
                }
            }
        }
    }

    fn parse_type_as_expression(&mut self) {
        let m = self.p.start();
        let start = self.p.current_token_start();
        types::parse_type(self.p);
        self.p.error_over(
            DiagnosticKind::JNotAStatement,
            start,
            self.p.previous_token_text_end(),
        );
        m.complete(self.p, SyntaxKind::ERROR);
    }

    fn push_orphaned_clause(&mut self) {
        let kind = match self.p.current() {
            SyntaxKind::ELSE_KW => DiagnosticKind::JElseWithoutIf,
            SyntaxKind::CATCH_KW => DiagnosticKind::JCatchWithoutTry,
            SyntaxKind::FINALLY_KW => DiagnosticKind::JFinallyWithoutTry,
            _ => DiagnosticKind::JOrphanedCaseOrDefault,
        };
        let m = self.p.start();
        self.p.error_diagnostic(kind);
        match self.p.current() {
            SyntaxKind::CATCH_KW => {
                self.tasks.push(JavaTask::CompleteNode {
                    m,
                    kind: SyntaxKind::ERROR,
                });
                self.push_catch_clause();
            }
            SyntaxKind::FINALLY_KW => {
                self.p.bump();
                self.tasks.push(JavaTask::CompleteNode {
                    m,
                    kind: SyntaxKind::ERROR,
                });
                if self.p.at(SyntaxKind::L_BRACE) {
                    self.tasks.push(JavaTask::Block { recovering: false });
                }
            }
            SyntaxKind::ELSE_KW => {
                self.p.bump();
                self.tasks.push(JavaTask::CompleteNode {
                    m,
                    kind: SyntaxKind::ERROR,
                });
                if !self.p.at(SyntaxKind::R_BRACE) && !self.p.at_end() {
                    self.tasks.push(JavaTask::Stmt);
                }
            }
            _ => {
                let is_case = self.p.eat(SyntaxKind::CASE_KW);
                if is_case {
                    self.tasks.push(JavaTask::OrphanedClauseAfterLabels { m });
                    self.push_pat(JavaPatternTask::CaseLabels { first: true });
                } else {
                    self.p.bump();
                    self.step_orphaned_clause_after_labels(m);
                }
            }
        }
    }

    pub(super) fn step_orphaned_clause_after_labels(&mut self, m: Marker) {
        if self.p.at_ident("when") {
            self.p.bump();
            let saved_guard = self.p.swap_no_inferred_lambda(true);
            self.tasks.push(JavaTask::CompleteNode {
                m,
                kind: SyntaxKind::ERROR,
            });
            self.tasks
                .push(JavaTask::OrphanedSwitchAfterGuard { saved_guard });
            self.push_operand(0);
            return;
        }
        if !self.p.eat(SyntaxKind::COLON) {
            self.p.eat(SyntaxKind::ARROW);
        }
        m.complete(self.p, SyntaxKind::ERROR);
    }

    pub(super) fn step_body_stmt(&mut self, diag: DiagnosticKind) {
        if self.p.at(SyntaxKind::R_BRACE) || self.p.at(SyntaxKind::ELSE_KW) || self.p.at_end() {
            let em = self.p.start();
            self.p.error_diagnostic(diag);
            em.complete(self.p, SyntaxKind::ERROR);
        } else if self.p.at(SyntaxKind::AT)
            && self.p.nth(1) == SyntaxKind::IDENT
            && declarations::looks_like_dangling_modifiers_before_rbrace(self.p)
        {
            let start = self.p.current_token_start();
            let em = self.p.start();
            self.tasks
                .push(JavaTask::BodyStmtAfterBadAnn { em, start, diag });
            self.push_ann(AnnTask::Modifiers);
        } else {
            self.tasks.push(JavaTask::Stmt);
        }
    }

    pub(super) fn step_if_stmt(&mut self) {
        let m = self.p.start();
        self.p.bump(); // if
        self.p
            .expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
        self.tasks.push(JavaTask::IfAfterCond { m });
        self.push_operand(0);
    }

    pub(super) fn step_if_after_cond(&mut self, m: Marker) {
        self.p
            .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
        self.tasks.push(JavaTask::IfAfterThen { m });
        self.tasks.push(JavaTask::BodyStmt {
            diag: DiagnosticKind::JUnexpectedInIfBody,
        });
    }

    pub(super) fn step_if_after_then(&mut self, m: Marker) {
        // Every enclosing if may finish at the same token. Finishing a
        // pending frame is progress even when it consumes no token.
        if self.p.nth(0) == SyntaxKind::ELSE_KW {
            self.p.bump();
            self.tasks.push(JavaTask::CompleteNode {
                m,
                kind: SyntaxKind::IF_STMT,
            });
            self.tasks.push(JavaTask::BodyStmt {
                diag: DiagnosticKind::JUnexpectedInIfBody,
            });
        } else {
            m.complete(self.p, SyntaxKind::IF_STMT);
        }
    }

    pub(super) fn step_while_stmt(&mut self) {
        let m = self.p.start();
        self.p.bump(); // while
        self.p
            .expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
        self.tasks.push(JavaTask::WhileAfterCond { m });
        self.push_operand(0);
    }

    pub(super) fn step_while_after_cond(&mut self, m: Marker) {
        self.p
            .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
        self.tasks.push(JavaTask::CompleteNode {
            m,
            kind: SyntaxKind::WHILE_STMT,
        });
        self.tasks.push(JavaTask::BodyStmt {
            diag: DiagnosticKind::JUnexpectedInWhileBody,
        });
    }

    pub(super) fn step_do_while_stmt(&mut self) {
        let m = self.p.start();
        self.p.bump(); // do
        self.tasks.push(JavaTask::DoWhileAfterBody { m });
        self.tasks.push(JavaTask::Stmt);
    }

    pub(super) fn step_do_while_after_body(&mut self, m: Marker) {
        self.p
            .expect_diagnostic(SyntaxKind::WHILE_KW, DiagnosticKind::JExpectedWhileKeyword);
        self.p
            .expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
        self.tasks.push(JavaTask::DoWhileFinish { m });
        self.push_operand(0);
    }

    pub(super) fn step_for_stmt(&mut self) {
        let m = self.p.start();
        self.p.bump(); // for
        self.p
            .expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
        if lookahead::looks_like_foreach(self.p) {
            statements::parse_foreach_header_before_iterable(self.p);
            self.tasks.push(JavaTask::ForEachAfterIterable { m });
            self.push_operand(0);
        } else {
            let mut state = Box::new(ForState {
                m,
                declaration_initializer: false,
            });
            if !self.p.at(SyntaxKind::SEMICOLON) {
                if lookahead::looks_like_type_without_name(self.p) {
                    self.parse_type_as_expression();
                    self.step_for_init_expr_loop(state);
                } else if lookahead::looks_like_local_var(self.p) {
                    state.declaration_initializer = true;
                    self.tasks.push(JavaTask::ForCond(state));
                    self.tasks
                        .push(JavaTask::LocalVarDecl { expect_semi: false });
                } else {
                    self.push_for_init_operand(state);
                }
            } else {
                self.step_for_cond(state);
            }
        }
    }

    pub(super) fn step_for_each_after_iterable(&mut self, m: Marker) {
        self.p
            .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
        self.tasks.push(JavaTask::CompleteNode {
            m,
            kind: SyntaxKind::FOR_EACH_STMT,
        });
        self.tasks.push(JavaTask::BodyStmt {
            diag: DiagnosticKind::JUnexpectedInForBody,
        });
    }

    fn push_for_init_operand(&mut self, state: Box<ForState>) {
        let operand = self.statement_expr_start();
        self.tasks
            .push(JavaTask::ForInitExprLoop { state, operand });
        self.push_operand(0);
    }

    pub(super) fn step_for_init_expr_loop(&mut self, state: Box<ForState>) {
        if self.p.eat(SyntaxKind::COMMA) {
            self.push_for_init_operand(state);
        } else {
            self.step_for_cond(state);
        }
    }

    pub(super) fn step_for_cond(&mut self, state: Box<ForState>) {
        let separator = if state.declaration_initializer
            && self.p.at(SyntaxKind::IDENT)
            && self.p.nth_back(1) == SyntaxKind::IDENT
        {
            DiagnosticKind::JExpectedIn
        } else {
            DiagnosticKind::JExpectedSemicolon
        };
        self.p.expect_diagnostic(SyntaxKind::SEMICOLON, separator);
        if !self.p.at(SyntaxKind::SEMICOLON) {
            if self.p.at(SyntaxKind::COLON) {
                self.p
                    .error_diagnostic(DiagnosticKind::JUnexpectedColonInForEach);
                let em = self.p.start();
                self.p.skip_into_error(em, |p| p.at(SyntaxKind::R_PAREN));
                self.p
                    .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
                self.tasks.push(JavaTask::CompleteNode {
                    m: state.m,
                    kind: SyntaxKind::FOR_STMT,
                });
                self.tasks.push(JavaTask::Stmt);
                return;
            }
            self.tasks.push(JavaTask::ForAfterCond(state));
            self.push_operand(0);
        } else {
            self.step_for_after_cond_colon_ok(state);
        }
    }

    pub(super) fn step_for_after_cond(&mut self, state: Box<ForState>) {
        if self.p.at(SyntaxKind::COLON) {
            self.p
                .missing_token_diagnostic(DiagnosticKind::JExpectedSemicolon);
            let missing_body = self.p.start();
            self.p
                .error_at_token(DiagnosticKind::JUnexpectedColonInForEach);
            missing_body.complete(self.p, SyntaxKind::ERROR);
            state.m.complete(self.p, SyntaxKind::FOR_STMT);
            return;
        }
        self.step_for_after_cond_colon_ok(state);
    }

    fn step_for_after_cond_colon_ok(&mut self, state: Box<ForState>) {
        self.p
            .expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
        if !self.p.at(SyntaxKind::R_PAREN) {
            if self.p.at(SyntaxKind::COLON) {
                self.p
                    .error_and_bump_diagnostic(DiagnosticKind::JUnexpectedColonInForEach);
                self.step_for_body(*state);
            } else {
                self.push_for_update_operand(state);
            }
        } else {
            self.step_for_body(*state);
        }
    }

    fn push_for_update_operand(&mut self, state: Box<ForState>) {
        let operand = self.statement_expr_start();
        self.tasks.push(JavaTask::ForUpdateLoop { state, operand });
        self.push_operand(0);
    }

    pub(super) fn step_for_update_loop(&mut self, state: Box<ForState>) {
        if self.p.eat(SyntaxKind::COMMA) {
            self.push_for_update_operand(state);
        } else {
            self.step_for_body(*state);
        }
    }

    pub(super) fn step_for_body(&mut self, state: ForState) {
        self.p
            .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
        self.tasks.push(JavaTask::CompleteNode {
            m: state.m,
            kind: SyntaxKind::FOR_STMT,
        });
        self.tasks.push(JavaTask::BodyStmt {
            diag: DiagnosticKind::JUnexpectedInForBody,
        });
    }
}
