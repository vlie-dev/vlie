// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Statement, block, control-flow, `when`, `try`, and lambda parsing steps for
//! [`KtDriver`].

use vlie_common::{DiagnosticKind, SyntaxKind};

use super::decl::KtDeclTask;
use super::{BlockState, KtDriver, KtTask, LambdaState, TryState, WhenEntryState, WhenState};
use crate::parser::kotlin::{declarations, expressions, statements, types};
use crate::parser::marker::Marker;

impl KtDriver<'_, '_> {
    pub(super) fn step_block(&mut self) {
        let m = self.p.start();
        let saved_ctx = self.p.context_error_code;
        self.p.context_error_code = Some(DiagnosticKind::KExpectedLBrace);
        let saved_local_body = self.p.enter_local_body();
        let saved_newlines = self.p.enter_newlines_reset();
        self.p.kt_expect(SyntaxKind::L_BRACE);
        self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInStatement);
        self.tasks.push(KtTask::FinishBlock(Box::new(BlockState {
            m,
            saved_ctx,
            saved_local_body,
            saved_newlines,
        })));
        self.tasks.push(KtTask::Statements { had_content: false });
    }

    pub(super) fn step_finish_block(&mut self, state: BlockState) {
        self.p.context_error_code = Some(DiagnosticKind::KExpectedRBrace);
        self.p.kt_expect_block_close(self.last_had_content);
        self.p.leave_newlines_reset(state.saved_newlines);
        self.p.leave_local_body(state.saved_local_body);
        self.p.context_error_code = state.saved_ctx;
        state.m.complete(self.p, SyntaxKind::KT_BLOCK);
    }

    pub(super) fn step_statements(&mut self, mut had_content: bool) {
        if !had_content && self.p.at(SyntaxKind::ARROW) {
            self.p.error_and_bump_diagnostic(
                self.p
                    .context_kind_or(DiagnosticKind::KUnexpectedInStatement),
            );
            had_content = true;
        }
        while !self.p.at(SyntaxKind::R_BRACE) && !self.p.at_end() {
            if self.p.at(SyntaxKind::SEMICOLON) {
                self.p.bump();
                continue;
            }
            self.tasks.push(KtTask::StatementsAfterStmt);
            self.tasks.push(KtTask::Stmt);
            return;
        }
        self.last_had_content = had_content;
    }

    pub(super) fn step_stmt(&mut self) {
        match self.p.current() {
            SyntaxKind::KT_FOR_KW => {
                let Some(depth) = vlie_common::depth::enter() else {
                    self.p.depth_exceeded(DiagnosticKind::KInternalLimit);
                    return;
                };
                self.tasks.push(KtTask::DropDepth(depth));
                self.tasks.push(KtTask::ForStmt);
            }
            SyntaxKind::KT_WHILE_KW => {
                let Some(depth) = vlie_common::depth::enter() else {
                    self.p.depth_exceeded(DiagnosticKind::KInternalLimit);
                    return;
                };
                self.tasks.push(KtTask::DropDepth(depth));
                self.tasks.push(KtTask::WhileStmt);
            }
            SyntaxKind::KT_DO_KW => {
                let Some(depth) = vlie_common::depth::enter() else {
                    self.p.depth_exceeded(DiagnosticKind::KInternalLimit);
                    return;
                };
                self.tasks.push(KtTask::DropDepth(depth));
                self.tasks.push(KtTask::DoWhileStmt);
            }
            SyntaxKind::KT_PACKAGE_KW => {
                let m = self.p.start();
                self.p
                    .error_context_diagnostic(DiagnosticKind::KUnexpectedInStatement);
                self.p.bump();
                self.p.skip_into_error(m, |p| {
                    matches!(p.current(), SyntaxKind::SEMICOLON | SyntaxKind::R_BRACE)
                        || p.has_newline_before_nth(0)
                });
            }
            SyntaxKind::KT_VAL_KW
            | SyntaxKind::KT_VAR_KW
            | SyntaxKind::KT_CLASS_KW
            | SyntaxKind::KT_INTERFACE_KW
            | SyntaxKind::KT_TYPEALIAS_KW => {
                self.push_decl(KtDeclTask::Declaration);
            }
            SyntaxKind::KT_FUN_KW => {
                let paren_start = self.p.nth(1) == SyntaxKind::L_PAREN;
                let named_receiver = paren_start
                    && declarations::parenthesized_receiver_end(self.p, 1).is_some_and(|end| {
                        matches!(self.p.nth(end), SyntaxKind::DOT | SyntaxKind::SAFE_DOT)
                            && self.p.nth(end + 1) == SyntaxKind::IDENT
                    });
                let anonymous_receiver = self.p.nth(1) == SyntaxKind::IDENT
                    && matches!(self.p.nth(2), SyntaxKind::DOT | SyntaxKind::SAFE_DOT)
                    && self.p.nth(3) == SyntaxKind::L_PAREN;
                if (paren_start && !named_receiver) || anonymous_receiver {
                    self.tasks.push(KtTask::FullExpr);
                } else {
                    self.push_decl(KtDeclTask::Declaration);
                }
            }
            SyntaxKind::KT_OBJECT_KW => {
                if self.p.nth(1) == SyntaxKind::IDENT {
                    self.push_decl(KtDeclTask::Declaration);
                } else {
                    self.tasks.push(KtTask::FullExpr);
                }
            }
            SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET
                if statements::is_full_form_destructuring_start(self.p) =>
            {
                self.push_decl(KtDeclTask::FullFormDestructuringProperty);
            }
            SyntaxKind::AT => {
                if statements::annotations_followed_by_unnamed_object(self.p) {
                    self.tasks.push(KtTask::FullExpr);
                } else {
                    self.push_decl(KtDeclTask::TryDeclarationInStmt);
                }
            }
            SyntaxKind::IDENT => {
                if statements::is_declaration_start(self.p) {
                    self.push_decl(KtDeclTask::TryDeclarationInStmt);
                } else {
                    self.tasks.push(KtTask::FullExpr);
                }
            }
            _ => {
                if expressions::is_expr_start(self.p.current()) {
                    self.tasks.push(KtTask::FullExpr);
                } else {
                    self.p
                        .error_and_bump_context_diagnostic(DiagnosticKind::KUnexpectedInStatement);
                }
            }
        }
    }

    /// Parse the body of a loop, or of a branch of `if` or `when`. The caller
    /// leaves out an empty body, `;`.
    pub(super) fn step_body(&mut self, kind: DiagnosticKind) {
        if !matches!(
            kind,
            DiagnosticKind::KUnexpectedInWhenEntry | DiagnosticKind::KUnexpectedInWhenBody
        ) {
            if statements::declaration_on_new_line(self.p).is_some() {
                self.last_expr = None;
                self.missing_expr(kind);
                return;
            }
            if statements::declaration_ahead(self.p) == Some(SyntaxKind::KT_FUN_KW) {
                self.p.error_diagnostic(kind);
            }
        }
        if expressions::body_block_brace(self.p).is_none() {
            self.tasks.push(KtTask::BodyAfterExpr { kind });
            self.tasks.push(KtTask::FullExpr);
            return;
        }
        if self.p.at(SyntaxKind::AT) {
            let m = self.p.start();
            while self.p.at(SyntaxKind::AT) {
                declarations::parse_annotation(self.p);
            }
            self.tasks.push(KtTask::CompleteWrapper {
                m,
                kind: SyntaxKind::KT_ANNOTATED_EXPR,
            });
        }
        if self.p.at(SyntaxKind::IDENT) {
            let m = self.p.start();
            declarations::kt_parse_name(self.p);
            self.p.bump(); // @
            self.tasks.push(KtTask::CompleteWrapper {
                m,
                kind: SyntaxKind::KT_LABELED_EXPR,
            });
        }
        self.tasks.push(KtTask::Block);
    }

    /// Open the parentheses of a condition or a loop's header, in which a
    /// newline is whitespace, and return the state for
    /// [`close_condition`](Self::close_condition). With no `(`, report it and
    /// leave an empty `ERROR` node in the condition's place, so the tokens
    /// there are read as the body.
    fn open_condition(&mut self) -> Option<bool> {
        if !self.p.at(SyntaxKind::L_PAREN) {
            let em = self.p.start();
            self.p
                .missing_token_diagnostic(DiagnosticKind::KExpectedLParen);
            em.complete(self.p, SyntaxKind::ERROR);
            return None;
        }
        let saved_no_trailing = self.p.enter_disabled_newlines();
        self.p.bump(); // (
        Some(saved_no_trailing)
    }

    /// Finish a condition whose expression was parsed, and return what
    /// [`close_header`](Self::close_header) does.
    pub(super) fn close_condition(&mut self, saved_no_trailing: bool) -> bool {
        if self.last_expr.is_none() {
            self.missing_expr(DiagnosticKind::KUnexpectedInExpression);
        }
        self.close_header(saved_no_trailing)
    }

    /// Parse the `)` of a condition or a loop's header, and return whether a
    /// body can follow. A declaration on the line after a header with no `)` is
    /// the next one, and not the body.
    pub(super) fn close_header(&mut self, saved_no_trailing: bool) -> bool {
        let is_closed = self
            .p
            .kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
        self.p.leave_disabled_newlines(saved_no_trailing);
        is_closed || !statements::at_declaration_after_unclosed_list(self.p)
    }

    pub(super) fn step_lambda(&mut self) {
        let saved_ctx = self.p.context_error_code;
        if self.p.context_error_code.is_none() {
            self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInLambdaBody);
        }
        let m = self.p.start();
        self.p.kt_expect(SyntaxKind::L_BRACE);
        if expressions::has_lambda_params(self.p, 0) {
            expressions::parse_lambda_param_list(self.p);
            self.p
                .kt_expect_in(SyntaxKind::ARROW, DiagnosticKind::KExpectedArrow);
            self.p.context_error_code = None;
        }
        let bm = self.p.start();
        if self.p.context_error_code.is_none() {
            self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInLambdaBody);
        }
        let saved_local_body = self.p.enter_local_body();
        let saved_newlines = self.p.enter_newlines_reset();
        self.tasks.push(KtTask::FinishLambda(Box::new(LambdaState {
            m,
            bm,
            saved_ctx,
            saved_local_body,
            saved_newlines,
        })));
        self.tasks.push(KtTask::Statements { had_content: false });
    }

    pub(super) fn step_finish_lambda(&mut self, state: LambdaState) {
        self.p.leave_newlines_reset(state.saved_newlines);
        self.p.leave_local_body(state.saved_local_body);
        state.bm.complete(self.p, SyntaxKind::KT_BLOCK);
        self.p.context_error_code = Some(DiagnosticKind::KExpectedRBrace);
        self.p.kt_expect(SyntaxKind::R_BRACE);
        self.p.context_error_code = None;
        let cm = state.m.complete(self.p, SyntaxKind::KT_LAMBDA_EXPR);
        self.p.context_error_code = state.saved_ctx;
        self.last_expr = Some(cm);
    }

    pub(super) fn step_if_expr(&mut self) {
        let m = self.p.start();
        self.p.bump(); // if
        if let Some(saved_no_trailing) = self.open_condition() {
            self.tasks.push(KtTask::IfAfterCond {
                m,
                saved_no_trailing,
            });
            self.tasks.push(KtTask::EnclosedExpr);
        } else {
            self.step_if_after_cond(m, true);
        }
    }

    /// Parse the branches of an `if`. The first can be empty: `if (a) ;`.
    pub(super) fn step_if_after_cond(&mut self, m: Marker, has_body: bool) {
        let saved_ctx = self.p.context_error_code;
        if !has_body
            || matches!(
                self.p.current(),
                SyntaxKind::SEMICOLON | SyntaxKind::KT_ELSE_KW
            )
        {
            self.step_if_after_then(m, saved_ctx);
            return;
        }
        self.tasks.push(KtTask::IfAfterThen { m, saved_ctx });
        self.push_body(DiagnosticKind::KUnexpectedInIfBody);
    }

    /// Continue with the `else` branch, before which a `;` may stand. An
    /// `else ->` is the next branch of the `when` around the `if`.
    pub(super) fn step_if_after_then(&mut self, m: Marker, saved_ctx: Option<DiagnosticKind>) {
        self.p.context_error_code = saved_ctx;
        let semicolon = usize::from(self.p.at(SyntaxKind::SEMICOLON));
        if self.p.nth(semicolon) == SyntaxKind::KT_ELSE_KW
            && self.p.nth(semicolon + 1) != SyntaxKind::ARROW
        {
            self.p.eat(SyntaxKind::SEMICOLON);
            self.p.bump(); // else
            if !self.p.at(SyntaxKind::SEMICOLON) {
                self.tasks.push(KtTask::IfFinish { m, saved_ctx });
                self.push_body(DiagnosticKind::KUnexpectedInIfBody);
                return;
            }
        }
        self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_IF_EXPR));
    }

    /// Parse a body whose own errors `kind` reports. The caller's next step
    /// restores the context.
    fn push_body(&mut self, kind: DiagnosticKind) {
        self.p.context_error_code = Some(kind);
        self.tasks.push(KtTask::Body { kind });
    }

    pub(super) fn step_while_stmt(&mut self) {
        let m = self.p.start();
        self.p.bump(); // while
        if let Some(saved_no_trailing) = self.open_condition() {
            self.tasks.push(KtTask::WhileAfterCond {
                m,
                saved_no_trailing,
            });
            self.tasks.push(KtTask::EnclosedExpr);
        } else {
            self.push_while_body(m, true);
        }
    }

    pub(super) fn push_while_body(&mut self, m: Marker, has_body: bool) {
        self.push_loop_body(
            m,
            has_body,
            SyntaxKind::KT_WHILE_STMT,
            DiagnosticKind::KUnexpectedInWhileBody,
        );
    }

    pub(super) fn push_for_body(&mut self, m: Marker, has_body: bool) {
        self.push_loop_body(
            m,
            has_body,
            SyntaxKind::KT_FOR_STMT,
            DiagnosticKind::KUnexpectedInForBody,
        );
    }

    /// Parse the body of a loop, which can be empty: `while (next()) ;`.
    fn push_loop_body(
        &mut self,
        m: Marker,
        has_body: bool,
        kind: SyntaxKind,
        body_kind: DiagnosticKind,
    ) {
        self.tasks.push(KtTask::LoopFinish {
            m,
            saved_ctx: self.p.context_error_code,
            kind,
        });
        if has_body && !self.p.at(SyntaxKind::SEMICOLON) {
            self.push_body(body_kind);
        }
    }

    pub(super) fn step_do_while_stmt(&mut self) {
        let m = self.p.start();
        self.p.bump(); // do
        if matches!(
            self.p.current(),
            SyntaxKind::KT_WHILE_KW | SyntaxKind::SEMICOLON
        ) {
            self.step_do_while_condition(m);
            return;
        }
        self.tasks.push(KtTask::DoWhileAfterBody {
            m,
            saved_ctx: self.p.context_error_code,
        });
        self.push_body(DiagnosticKind::KUnexpectedInDoBody);
    }

    /// Parse `while (condition)` after the body of a `do`. Without the keyword
    /// the loop ends there, and the statement that follows stays one.
    pub(super) fn step_do_while_condition(&mut self, m: Marker) {
        if self.p.kt_expect_in(
            SyntaxKind::KT_WHILE_KW,
            DiagnosticKind::KExpectedWhileKeyword,
        ) && let Some(saved_no_trailing) = self.open_condition()
        {
            self.tasks.push(KtTask::DoWhileFinish {
                m,
                saved_no_trailing,
            });
            self.tasks.push(KtTask::EnclosedExpr);
            return;
        }
        self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_DO_WHILE_STMT));
    }

    pub(super) fn step_for_stmt(&mut self) {
        let m = self.p.start();
        self.p.bump(); // for
        let Some(saved_no_trailing) = self.open_condition() else {
            self.push_for_body(m, true);
            return;
        };
        if statements::parse_for_header_before_iterable(self.p) {
            self.tasks.push(KtTask::ForAfterIterable {
                m,
                saved_no_trailing,
            });
            self.tasks.push(KtTask::EnclosedExpr);
        } else {
            let has_body = self.close_header(saved_no_trailing);
            self.push_for_body(m, has_body);
        }
    }

    pub(super) fn step_when_expr(&mut self) {
        let m = self.p.start();
        self.p.bump(); // when
        if self.p.at(SyntaxKind::L_PAREN) {
            let subj = self.p.start();
            let saved_no_trailing = self.p.enter_disabled_newlines();
            self.p.bump(); // (
            if expressions::at_when_subject_variable(self.p) {
                let prop_m = self.p.start();
                declarations::parse_modifiers(self.p);
                self.p.bump(); // val or var
                expressions::parse_when_subject_variable(self.p);
                self.last_expr = Some(prop_m.complete(self.p, SyntaxKind::KT_PROPERTY_DECL));
                self.step_when_after_subject(m, subj, saved_no_trailing);
                return;
            }
            self.tasks.push(KtTask::WhenAfterSubject {
                m,
                subj,
                saved_no_trailing,
            });
            if self.p.at(SyntaxKind::AT) {
                declarations::parse_modifiers(self.p);
            }
            self.tasks.push(KtTask::EnclosedExpr);
        } else {
            self.enter_when_body(m);
        }
    }

    pub(super) fn step_when_after_subject(
        &mut self,
        m: Marker,
        subj: Marker,
        saved_no_trailing: bool,
    ) {
        self.close_condition(saved_no_trailing);
        subj.complete(self.p, SyntaxKind::KT_WHEN_SUBJECT);
        self.enter_when_body(m);
    }

    fn enter_when_body(&mut self, m: Marker) {
        if self.p.at(SyntaxKind::L_BRACE) {
            self.p.bump(); // {
            let saved_ctx = self.p.context_error_code;
            self.p.context_error_code = None;
            let saved_newlines = self.p.enter_newlines_reset();
            self.tasks.push(KtTask::WhenEntryLoop(Box::new(WhenState {
                m,
                saved_ctx,
                saved_newlines,
            })));
        } else {
            self.p
                .missing_token_diagnostic(DiagnosticKind::KExpectedLBrace);
            self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_WHEN_EXPR));
        }
    }

    pub(super) fn step_when_entry_loop(&mut self, state: Box<WhenState>) {
        if self.p.at(SyntaxKind::R_BRACE) || self.p.at_end() {
            self.p.leave_newlines_reset(state.saved_newlines);
            self.p.context_error_code = state.saved_ctx;
            self.p
                .kt_expect_in(SyntaxKind::R_BRACE, DiagnosticKind::KExpectedRBrace);
            self.last_expr = Some(state.m.complete(self.p, SyntaxKind::KT_WHEN_EXPR));
            return;
        }
        let before = self.p.current_pos();
        let entry_m = self.p.start();
        if self.p.at(SyntaxKind::KT_ELSE_KW) {
            self.p.bump(); // else
            let entry_state = Box::new(WhenEntryState {
                m: entry_m,
                before,
                cond_start: before,
                condition_code: DiagnosticKind::KUnexpectedInWhenBody,
                when_state: state,
            });
            if self.p.at(SyntaxKind::KT_IF_KW) {
                let gm = self.p.start();
                self.p.bump(); // if
                self.tasks.push(KtTask::WhenAfterGuard {
                    state: entry_state,
                    is_else: true,
                });
                self.tasks.push(KtTask::WhenGuardFinish { m: gm });
                self.tasks.push(KtTask::FullExpr);
            } else {
                self.step_when_after_guard(entry_state, true);
            }
            return;
        }
        let missing = DiagnosticKind::KUnexpectedInWhenBody;
        self.tasks
            .push(KtTask::WhenEntryCondLoop(Box::new(WhenEntryState {
                m: entry_m,
                before,
                cond_start: before,
                condition_code: missing,
                when_state: state,
            })));
        self.push_when_condition(missing);
    }

    pub(super) fn step_when_after_guard(&mut self, state: Box<WhenEntryState>, is_else: bool) {
        if is_else {
            self.p
                .kt_expect_in(SyntaxKind::ARROW, DiagnosticKind::KExpectedWhenArrow);
        } else if !self.p.eat(SyntaxKind::ARROW) {
            // A condition that read nothing is a token with no place in the
            // body. After one that did, the arrow is what is missing.
            if self.p.current_pos() == state.cond_start {
                self.p.error_diagnostic(state.condition_code);
            } else {
                self.p
                    .missing_token_diagnostic(DiagnosticKind::KExpectedWhenArrow);
            }
        }
        let body_kind = DiagnosticKind::KUnexpectedInWhenBody;
        self.tasks.push(KtTask::WhenEntryFinish(state));
        // As in kotlinc, a token that starts the next entry's condition shows
        // that this one has no body.
        if matches!(
            self.p.current(),
            SyntaxKind::KT_ELSE_KW | SyntaxKind::KT_IN_KW | SyntaxKind::KT_IS_KW
        ) || (self.p.at(SyntaxKind::BANG)
            && matches!(self.p.nth(1), SyntaxKind::KT_IN_KW | SyntaxKind::KT_IS_KW))
        {
            self.missing_expr(body_kind);
        } else {
            self.tasks.push(KtTask::Body { kind: body_kind });
        }
    }

    fn push_when_condition(&mut self, missing: DiagnosticKind) {
        let m = self.p.start();
        match self.p.current() {
            SyntaxKind::BANG
                if self.p.nth(1) == SyntaxKind::KT_IN_KW
                    || self.p.nth(1) == SyntaxKind::KT_IS_KW =>
            {
                self.p.bump(); // !
                self.push_when_condition_check(m);
            }
            SyntaxKind::KT_IN_KW | SyntaxKind::KT_IS_KW => self.push_when_condition_check(m),
            _ => {
                self.tasks.push(KtTask::WhenCondFinish { m, missing });
                self.tasks.push(KtTask::FullExpr);
            }
        }
    }

    /// Parse a condition that checks the subject, from its `in` or `is`.
    fn push_when_condition_check(&mut self, m: Marker) {
        let is_type_check = self.p.at(SyntaxKind::KT_IS_KW);
        self.p.bump(); // in or is
        if !is_type_check {
            self.tasks.push(KtTask::WhenCondFinish {
                m,
                missing: DiagnosticKind::KUnexpectedInWhenCondition,
            });
            self.tasks.push(KtTask::FullExpr);
            return;
        }
        types::require_type(self.p, DiagnosticKind::KUnexpectedInWhenCondition);
        m.complete(self.p, SyntaxKind::KT_WHEN_CONDITION);
    }

    pub(super) fn step_when_entry_cond_loop(&mut self, mut state: Box<WhenEntryState>) {
        if self.p.eat(SyntaxKind::COMMA) {
            state.condition_code = DiagnosticKind::KUnexpectedInWhenEntry;
            if !self.p.at(SyntaxKind::ARROW) {
                state.cond_start = self.p.current_pos();
                self.tasks.push(KtTask::WhenEntryCondLoop(state));
                self.push_when_condition(DiagnosticKind::KUnexpectedInWhenEntry);
                return;
            }
        }
        if self.p.at(SyntaxKind::KT_IF_KW) {
            let gm = self.p.start();
            self.p.bump(); // if
            self.tasks.push(KtTask::WhenAfterGuard {
                state,
                is_else: false,
            });
            self.tasks.push(KtTask::WhenGuardFinish { m: gm });
            self.tasks.push(KtTask::FullExpr);
            return;
        }
        self.step_when_after_guard(state, false);
    }

    pub(super) fn step_when_entry_finish(&mut self, state: WhenEntryState) {
        state.m.complete(self.p, SyntaxKind::KT_WHEN_ENTRY);
        self.p.eat(SyntaxKind::SEMICOLON);
        if self.p.current_pos() == state.before
            && !self.p.at(SyntaxKind::R_BRACE)
            && !self.p.at_end()
        {
            let em = self.p.start();
            self.p.bump_any();
            em.complete(self.p, SyntaxKind::ERROR);
        }
        self.tasks.push(KtTask::WhenEntryLoop(state.when_state));
    }

    pub(super) fn step_try_expr(&mut self) {
        let m = self.p.start();
        self.p.bump(); // try
        let state = Box::new(TryState {
            m,
            has_clause: false,
        });
        if self.p.at(SyntaxKind::L_BRACE) {
            let saved_ctx = self.p.context_error_code;
            self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInTryBlock);
            self.tasks.push(KtTask::TryAfterBody { state, saved_ctx });
            self.tasks.push(KtTask::Block);
        } else {
            self.p
                .missing_token_diagnostic(DiagnosticKind::KExpectedLBrace);
            self.tasks.push(KtTask::TryClauses(state));
        }
    }

    pub(super) fn step_try_clauses(&mut self, mut state: Box<TryState>) {
        if self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "catch" {
            state.has_clause = true;
            self.tasks.push(KtTask::TryClauses(state));
            let cm = self.p.start();
            let saved_ctx = self.p.context_error_code;
            self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInCatchClause);
            self.p.bump(); // catch
            expressions::parse_catch_header_after_kw(self.p);
            if self.p.at(SyntaxKind::L_BRACE) {
                self.tasks.push(KtTask::TryCatchFinish { m: cm, saved_ctx });
                self.tasks.push(KtTask::Block);
            } else {
                self.p
                    .missing_token_diagnostic(DiagnosticKind::KExpectedLBrace);
                self.p.context_error_code = saved_ctx;
                cm.complete(self.p, SyntaxKind::KT_CATCH_CLAUSE);
            }
            return;
        }
        if self.p.at(SyntaxKind::IDENT) && self.p.current_text() == "finally" {
            state.has_clause = true;
            let fm = self.p.start();
            self.p.bump(); // finally
            self.tasks.push(KtTask::CompleteExpr {
                m: state.m,
                kind: SyntaxKind::KT_TRY_EXPR,
            });
            if self.p.at(SyntaxKind::L_BRACE) {
                self.tasks.push(KtTask::TryFinallyFinish { m: fm });
                self.tasks.push(KtTask::Block);
            } else {
                self.p
                    .missing_token_diagnostic(DiagnosticKind::KExpectedLBrace);
                fm.complete(self.p, SyntaxKind::KT_FINALLY_CLAUSE);
            }
            return;
        }
        if !state.has_clause {
            self.p
                .missing_token_diagnostic(DiagnosticKind::KExpectedCatchOrFinally);
        }
        self.last_expr = Some(state.m.complete(self.p, SyntaxKind::KT_TRY_EXPR));
    }
}
