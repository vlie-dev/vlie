// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Statement and block parsing steps for [`JavaDriver`].

use vlie_common::SyntaxKind;

use super::annotation::AnnTask;
use super::decl::JavaDeclTask;
use super::pattern::JavaPatternTask;
use super::{ForState, JavaDriver, JavaTask};
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::java::{declarations, expressions, statements, types};
use crate::parser::marker::Marker;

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
                let Some(depth) = vlie_common::depth::enter() else {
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
        let Some(depth) = vlie_common::depth::enter() else {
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
                if self.p.current_text() == "yield"
                    && statements::looks_like_yield_stmt(self.p) =>
            {
                self.tasks.push(JavaTask::YieldStmt);
            }
            SyntaxKind::IDENT if self.p.nth(1) == SyntaxKind::COLON => {
                self.tasks.push(JavaTask::LabeledStmt);
            }
            SyntaxKind::CLASS_KW | SyntaxKind::INTERFACE_KW | SyntaxKind::ENUM_KW => {
                self.push_decl(JavaDeclTask::TypeDecl);
            }
            SyntaxKind::AT if self.p.nth(1) == SyntaxKind::INTERFACE_KW => {
                self.push_decl(JavaDeclTask::TypeDecl);
            }
            SyntaxKind::IDENT
                if self.p.current_text() == "record"
                    && (self.p.nth(1) == SyntaxKind::IDENT || self.p.nth(1) == SyntaxKind::LT) =>
            {
                self.push_decl(JavaDeclTask::TypeDecl);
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
                if statements::looks_like_local_type_decl(self.p) {
                    if self.p.at(SyntaxKind::STATIC_KW) {
                        self.p
                            .error_diagnostic(DiagnosticKind::JUnexpectedInStatement);
                    }
                    self.push_decl(JavaDeclTask::TypeDecl);
                } else if self.p.at(SyntaxKind::PUBLIC_KW)
                    || self.p.at(SyntaxKind::PRIVATE_KW)
                    || self.p.at(SyntaxKind::PROTECTED_KW)
                    || statements::looks_like_local_var(self.p)
                {
                    self.tasks
                        .push(JavaTask::LocalVarDecl { expect_semi: true });
                } else if expressions::is_expr_start(self.p.current())
                    || expressions::is_primitive_type_kw(self.p.current())
                    || self.p.at(SyntaxKind::VOID_KW)
                    || (self.p.at(SyntaxKind::LT) && types::try_type_arguments(self.p))
                {
                    self.tasks.push(JavaTask::ExprStmt);
                } else if statements::is_stray_operator_statement(self.p) {
                    let kind = if self.p.at(SyntaxKind::EQ) {
                        DiagnosticKind::JExpectedType
                    } else {
                        DiagnosticKind::JUnexpectedInStatement
                    };
                    let m = self.p.start();
                    expressions::parse_operand_of_stray_operator(self.p, kind);
                    self.p.expect_diagnostic(
                        SyntaxKind::SEMICOLON,
                        DiagnosticKind::JExpectedSemicolon,
                    );
                    m.complete(self.p, SyntaxKind::ERROR);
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
            self.tasks.push(JavaTask::Operand { min_bp: 0 });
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
            self.push_ann(AnnTask::ParseAnnotation);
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
        self.tasks.push(JavaTask::Operand { min_bp: 0 });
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
        if self.p.eat(SyntaxKind::ELSE_KW) {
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
        self.tasks.push(JavaTask::Operand { min_bp: 0 });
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
        self.tasks.push(JavaTask::Operand { min_bp: 0 });
    }

    pub(super) fn step_for_stmt(&mut self) {
        let m = self.p.start();
        self.p.bump(); // for
        self.p
            .expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
        if statements::looks_like_foreach(self.p) {
            statements::parse_foreach_header_before_iterable(self.p);
            self.tasks.push(JavaTask::ForEachAfterIterable { m });
            self.tasks.push(JavaTask::Operand { min_bp: 0 });
        } else {
            let state = Box::new(ForState { m });
            if !self.p.at(SyntaxKind::SEMICOLON) {
                if statements::looks_like_local_var(self.p) {
                    self.tasks.push(JavaTask::ForCond(state));
                    self.tasks
                        .push(JavaTask::LocalVarDecl { expect_semi: false });
                } else {
                    self.tasks.push(JavaTask::ForInitExprLoop(state));
                    self.tasks.push(JavaTask::Operand { min_bp: 0 });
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

    pub(super) fn step_for_init_expr_loop(&mut self, state: Box<ForState>) {
        if self.p.eat(SyntaxKind::COMMA) {
            self.tasks.push(JavaTask::ForInitExprLoop(state));
            self.tasks.push(JavaTask::Operand { min_bp: 0 });
        } else {
            self.step_for_cond(state);
        }
    }

    pub(super) fn step_for_cond(&mut self, state: Box<ForState>) {
        self.p
            .expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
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
            self.tasks.push(JavaTask::Operand { min_bp: 0 });
        } else {
            self.step_for_after_cond_colon_ok(state);
        }
    }

    pub(super) fn step_for_after_cond(&mut self, state: Box<ForState>) {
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
                self.tasks.push(JavaTask::ForUpdateLoop {
                    state,
                    first: false,
                });
                self.tasks.push(JavaTask::Operand { min_bp: 0 });
            }
        } else {
            self.step_for_body(*state);
        }
    }

    pub(super) fn step_for_update_loop(&mut self, state: Box<ForState>, first: bool) {
        if !first && self.p.eat(SyntaxKind::COMMA) {
            self.tasks.push(JavaTask::ForUpdateLoop {
                state,
                first: false,
            });
            self.tasks.push(JavaTask::Operand { min_bp: 0 });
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
