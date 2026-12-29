// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Statement and block parsing steps for [`JavaDriver`].

use vlie_common::SyntaxKind;

use super::{BlockKind, ForState, JavaDriver, JavaTask, LocalVarPlace};
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::java::lookahead::Scope;
use crate::parser::java::{declarations, expressions, lookahead, statements};
use crate::parser::marker::Marker;

impl JavaDriver<'_, '_> {
    pub(super) fn step_block(&mut self, kind: BlockKind) {
        let m = self.p.start();
        self.p
            .expect_diagnostic(SyntaxKind::L_BRACE, DiagnosticKind::JExpectedLBrace);
        self.step_block_loop(m, kind);
    }

    pub(super) fn step_block_loop(&mut self, m: Marker, kind: BlockKind) {
        let unclosed = kind == BlockKind::Unclosed;
        if !self.p.at_end() && (unclosed || !self.p.at(SyntaxKind::R_BRACE)) {
            self.tasks.push(JavaTask::BlockAfterStmt { m, kind });
            if kind != BlockKind::Try
                || !self.recover_dangling_annotations(DiagnosticKind::JUnexpectedInTryBlock)
            {
                self.tasks.push(JavaTask::Stmt);
            }
            return;
        }
        if unclosed {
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

    /// Annotations where a statement belongs, with nothing after them to
    /// annotate: report them as `kind` and wrap them in an `ERROR` node.
    fn recover_dangling_annotations(&mut self, kind: DiagnosticKind) -> bool {
        if !self.p.at(SyntaxKind::AT) || !lookahead::only_modifiers_before_close(self.p) {
            return false;
        }
        let start = self.p.current_token_start();
        let em = self.p.start();
        declarations::parse_modifiers(self.p);
        self.p.error_before_current(kind, start);
        em.complete(self.p, SyntaxKind::ERROR);
        true
    }

    pub(super) fn step_stmt(&mut self) {
        let Some(_depth) = vlie_common::depth::enter() else {
            self.p.depth_exceeded(DiagnosticKind::JInternalLimit);
            return;
        };
        let start = self.p.current_pos();
        self.tasks.push(JavaTask::DropDepth { _depth, start });
        match self.p.current() {
            SyntaxKind::L_BRACE => self.tasks.push(JavaTask::Block(BlockKind::Plain)),
            SyntaxKind::IF_KW => self.tasks.push(JavaTask::IfStmt),
            SyntaxKind::FOR_KW => self.tasks.push(JavaTask::ForStmt),
            SyntaxKind::WHILE_KW => self.tasks.push(JavaTask::WhileStmt),
            SyntaxKind::DO_KW => self.tasks.push(JavaTask::DoWhileStmt),
            SyntaxKind::SWITCH_KW => self.tasks.push(JavaTask::Switch { is_expr: false }),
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
                    declarations::parse_type_declaration(self.p, Scope::Local);
                } else if self.p.at(SyntaxKind::PUBLIC_KW)
                    || self.p.at(SyntaxKind::PRIVATE_KW)
                    || self.p.at(SyntaxKind::PROTECTED_KW)
                    || lookahead::looks_like_local_var(self.p)
                {
                    self.tasks
                        .push(JavaTask::LocalVarDecl(LocalVarPlace::Statement));
                } else if expressions::is_expr_start(self.p.current())
                    || lookahead::is_primitive_or_void(self.p.current())
                    || lookahead::type_args_ahead(self.p)
                {
                    self.tasks.push(JavaTask::ExprStmt);
                } else if expressions::at_stray_operator(self.p) {
                    let m = self.p.start();
                    self.tasks.push(JavaTask::CompleteStmt {
                        m,
                        kind: SyntaxKind::ERROR,
                    });
                    self.push_stray_operator(if self.p.at(SyntaxKind::EQ) {
                        DiagnosticKind::JExpectedType
                    } else {
                        DiagnosticKind::JUnexpectedInStatement
                    });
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
                    self.tasks.push(JavaTask::Block(BlockKind::Plain));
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
                    statements::parse_case_labels(self.p);
                } else {
                    self.p.bump();
                }
                if self.p.at_ident("when") {
                    self.p.bump();
                    self.p.at_guard_level(expressions::parse_expr);
                }
                if !self.p.eat(SyntaxKind::COLON) {
                    self.p.eat(SyntaxKind::ARROW);
                }
                m.complete(self.p, SyntaxKind::ERROR);
            }
        }
    }

    pub(super) fn step_body_stmt(&mut self, diag: DiagnosticKind) {
        if self.p.at(SyntaxKind::R_BRACE) || self.p.at(SyntaxKind::ELSE_KW) || self.p.at_end() {
            let em = self.p.start();
            self.p.error_diagnostic(diag);
            em.complete(self.p, SyntaxKind::ERROR);
        } else if !self.recover_dangling_annotations(diag) {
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
            let state = Box::new(ForState { m });
            if !self.p.at(SyntaxKind::SEMICOLON) {
                if lookahead::looks_like_local_var(self.p) {
                    self.tasks.push(JavaTask::ForCond(state));
                    self.tasks
                        .push(JavaTask::LocalVarDecl(LocalVarPlace::ForInit));
                } else {
                    self.tasks.push(JavaTask::ForInitExprLoop(state));
                    self.push_operand(0);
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
            self.push_operand(0);
        } else {
            self.step_for_cond(state);
        }
    }

    pub(super) fn step_for_cond(&mut self, state: Box<ForState>) {
        self.p
            .expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
        if !self.p.at(SyntaxKind::SEMICOLON) {
            if self.p.at(SyntaxKind::COLON) {
                self.recover_for_colon(state);
                return;
            }
            self.tasks.push(JavaTask::ForAfterCond(state));
            self.push_operand(0);
        } else {
            self.step_for_after_cond(state);
        }
    }

    /// A `:` where a `for` header's `;` or an expression belongs: skip the
    /// rest of the header.
    fn recover_for_colon(&mut self, state: Box<ForState>) {
        self.p
            .error_diagnostic(DiagnosticKind::JUnexpectedColonInForEach);
        let em = self.p.start();
        self.p.skip_into_error(em, |p| p.at(SyntaxKind::R_PAREN));
        self.step_for_body(state);
    }

    pub(super) fn step_for_after_cond(&mut self, state: Box<ForState>) {
        if self.p.at(SyntaxKind::COLON) {
            self.recover_for_colon(state);
            return;
        }
        self.p
            .expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
        if self.p.at(SyntaxKind::R_PAREN) {
            self.step_for_body(state);
        } else if self.p.at(SyntaxKind::COLON) {
            self.recover_for_colon(state);
        } else {
            self.tasks.push(JavaTask::ForUpdateLoop(state));
            self.push_operand(0);
        }
    }

    pub(super) fn step_for_update_loop(&mut self, state: Box<ForState>) {
        if self.p.eat(SyntaxKind::COMMA) {
            self.tasks.push(JavaTask::ForUpdateLoop(state));
            self.push_operand(0);
        } else {
            self.step_for_body(state);
        }
    }

    pub(super) fn step_for_body(&mut self, state: Box<ForState>) {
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
