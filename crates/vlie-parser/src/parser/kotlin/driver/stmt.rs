// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Statement, block, control-flow, `when`, `try`, and lambda parsing steps for
//! [`KtDriver`].

use vlie_common::SyntaxKind;

use super::{
    BlockState, IfState, KtDriver, KtTask, LambdaState, TryState, WhenEntryState, WhenState,
};
use crate::parser::diagnostic::DiagnosticKind;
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
        self.p.context_error_code = saved_ctx.or(Some(DiagnosticKind::KExpectedRBrace));
        self.tasks.push(KtTask::FinishBlock(Box::new(BlockState {
            m,
            saved_ctx,
            saved_local_body,
            saved_newlines,
        })));
        self.tasks.push(KtTask::Statements { had_content: false });
    }

    pub(super) fn step_finish_block(&mut self, state: Box<BlockState>) {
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
                declarations::parse_declaration(self.p);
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
                    declarations::parse_declaration(self.p);
                }
            }
            SyntaxKind::KT_OBJECT_KW => {
                if self.p.nth(1) == SyntaxKind::IDENT {
                    declarations::parse_declaration(self.p);
                } else {
                    self.tasks.push(KtTask::FullExpr);
                }
            }
            SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET
                if statements::is_full_form_destructuring_start(self.p) =>
            {
                declarations::parse_full_form_destructuring_property(self.p);
            }
            SyntaxKind::AT => {
                if statements::annotations_followed_by_unnamed_object(self.p) {
                    self.tasks.push(KtTask::FullExpr);
                } else if !self.p.try_declaration(declarations::parse_declaration) {
                    self.tasks.push(KtTask::FullExpr);
                }
            }
            SyntaxKind::IDENT => {
                if statements::is_declaration_start(self.p) {
                    if !self.p.try_declaration(declarations::parse_declaration) {
                        self.tasks.push(KtTask::FullExpr);
                    }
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

    /// Report the declaration that stands where a loop or a branch needs its
    /// body, which is a block or an expression, and say whether the body is
    /// missing.
    ///
    /// On a line of its own the declaration is the next statement. On the line
    /// of the construct, a function is the body and only its name is wrong, as
    /// kotlinc reads it.
    fn declaration_replaces_body(&mut self, kind: DiagnosticKind) -> bool {
        if statements::declaration_on_new_line(self.p).is_some() {
            self.last_expr = None;
            self.report_missing_expr(kind);
            return true;
        }
        if statements::declaration_ahead(self.p) == Some(SyntaxKind::KT_FUN_KW) {
            self.p.error_diagnostic(kind);
        }
        false
    }

    /// Parse the body of a loop, reporting a missing one as `missing`.
    pub(super) fn step_control_body(&mut self, missing: DiagnosticKind) {
        if self.declaration_replaces_body(missing) {
            return;
        }
        if self.p.at(SyntaxKind::L_BRACE) {
            if statements::brace_control_body_is_lambda(self.p) {
                self.tasks.push(KtTask::Lambda);
            } else {
                self.tasks.push(KtTask::Block);
            }
        } else if self.p.at(SyntaxKind::IDENT)
            && self.p.nth(1) == SyntaxKind::AT
            && self.p.nth(2) == SyntaxKind::L_BRACE
        {
            let m = self.p.start();
            declarations::kt_parse_name(self.p);
            self.p.bump(); // @
            self.tasks.push(KtTask::CompleteWrapper {
                m,
                kind: SyntaxKind::KT_LABELED_EXPR,
            });
            self.tasks.push(KtTask::Block);
        } else if self.p.at(SyntaxKind::AT) && expressions::annotated_brace_is_block(self.p) {
            let m = self.p.start();
            while self.p.at(SyntaxKind::AT) {
                declarations::parse_annotation(self.p);
            }
            self.tasks.push(KtTask::CompleteWrapper {
                m,
                kind: SyntaxKind::KT_ANNOTATED_EXPR,
            });
            self.tasks.push(KtTask::Block);
        } else if matches!(
            self.p.current(),
            SyntaxKind::KT_FOR_KW | SyntaxKind::KT_WHILE_KW | SyntaxKind::KT_DO_KW
        ) {
            self.tasks.push(KtTask::Stmt);
        } else if expressions::is_expr_start(self.p.current()) {
            self.tasks.push(KtTask::FullExpr);
        } else if !self.p.at(SyntaxKind::SEMICOLON) {
            // The body is missing. What stands here, such as the `}` of the
            // block around the loop or a declaration, is no part of the loop.
            self.last_expr = None;
            self.report_missing_expr(missing);
        }
    }

    /// Parse the body of an `if` or `else` branch.
    pub(super) fn step_control_structure_body(&mut self) {
        if self.declaration_replaces_body(DiagnosticKind::KUnexpectedInIfBody) {
            return;
        }
        if self.p.at(SyntaxKind::L_BRACE) {
            if expressions::plain_brace_is_block(self.p) {
                self.tasks.push(KtTask::Block);
            } else {
                self.tasks.push(KtTask::Lambda);
            }
        } else if self.p.at(SyntaxKind::SEMICOLON) {
            self.p.bump();
        } else if matches!(
            self.p.current(),
            SyntaxKind::KT_FOR_KW | SyntaxKind::KT_WHILE_KW | SyntaxKind::KT_DO_KW
        ) {
            self.tasks.push(KtTask::Stmt);
        } else if self.p.at(SyntaxKind::AT) && expressions::annotated_brace_is_block(self.p) {
            let m = self.p.start();
            while self.p.at(SyntaxKind::AT) {
                declarations::parse_annotation(self.p);
            }
            self.tasks.push(KtTask::CompleteWrapper {
                m,
                kind: SyntaxKind::KT_ANNOTATED_EXPR,
            });
            self.tasks.push(KtTask::Block);
        } else {
            self.push_required_expr(DiagnosticKind::KUnexpectedInIfBody);
        }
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
        let saved_no_trailing = std::mem::take(&mut self.p.no_trailing_lambda);
        if self.p.context_error_code.is_none() {
            self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInLambdaBody);
        }
        let saved_local_body = self.p.enter_local_body();
        let saved_newlines = self.p.enter_newlines_reset();
        self.tasks.push(KtTask::FinishLambda(Box::new(LambdaState {
            m,
            bm,
            saved_ctx,
            saved_no_trailing,
            saved_local_body,
            saved_newlines,
        })));
        self.tasks.push(KtTask::Statements { had_content: false });
    }

    pub(super) fn step_finish_lambda(&mut self, state: Box<LambdaState>) {
        self.p.leave_newlines_reset(state.saved_newlines);
        self.p.leave_local_body(state.saved_local_body);
        self.p.no_trailing_lambda = state.saved_no_trailing;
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
        if self.p.at(SyntaxKind::L_PAREN) {
            let saved_no_trailing = self.p.enter_disabled_newlines();
            self.p.bump();
            self.tasks.push(KtTask::IfAfterCond(Box::new(IfState {
                m,
                saved_no_trailing,
                had_lparen: true,
            })));
            self.tasks
                .push(KtTask::RequireExpr(DiagnosticKind::KUnexpectedInExpression));
            self.tasks.push(KtTask::EnclosedExpr);
        } else {
            self.p
                .missing_token_diagnostic(DiagnosticKind::KExpectedLParen);
            self.step_if_after_cond(Box::new(IfState {
                m,
                saved_no_trailing: false,
                had_lparen: false,
            }));
        }
    }

    pub(super) fn step_if_after_cond(&mut self, state: Box<IfState>) {
        let closed = if state.had_lparen {
            let c = self
                .p
                .kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
            self.p.leave_disabled_newlines(state.saved_no_trailing);
            c
        } else {
            true
        };
        let interrupted = !closed && statements::declaration_on_new_line(self.p).is_some();
        let semicolon_then_body =
            self.p.at(SyntaxKind::SEMICOLON) && self.p.nth(1) == SyntaxKind::KT_ELSE_KW;
        if !interrupted
            && !self.p.at(SyntaxKind::KT_ELSE_KW)
            && (semicolon_then_body || !self.p.at(SyntaxKind::SEMICOLON))
        {
            let saved_ctx = self.p.context_error_code;
            self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInIfBody);
            self.tasks.push(KtTask::IfAfterThen {
                m: state.m,
                saved_ctx,
            });
            self.tasks.push(KtTask::ControlStructureBody);
        } else {
            let saved_ctx = self.p.context_error_code;
            self.step_if_after_then(state.m, saved_ctx);
        }
    }

    pub(super) fn step_if_after_then(&mut self, m: Marker, saved_ctx: Option<DiagnosticKind>) {
        self.p.context_error_code = saved_ctx;
        if self.p.at(SyntaxKind::KT_ELSE_KW)
            && !(self.p.at_newline_boundary() && self.p.nth(1) == SyntaxKind::ARROW)
        {
            self.p.bump();
            if !self.p.at(SyntaxKind::SEMICOLON) {
                let saved = self.p.context_error_code;
                self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInIfBody);
                self.tasks.push(KtTask::IfFinish {
                    m,
                    saved_ctx: saved,
                });
                self.tasks.push(KtTask::ControlStructureBody);
                return;
            }
        }
        self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_IF_EXPR));
    }

    pub(super) fn step_while_stmt(&mut self) {
        let saved_ctx = self.p.context_error_code;
        if self.p.context_error_code.is_none() {
            self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInWhileBody);
        }
        let m = self.p.start();
        self.p.kt_expect(SyntaxKind::KT_WHILE_KW);
        self.p.kt_expect(SyntaxKind::L_PAREN);
        self.tasks.push(KtTask::WhileAfterCond { m, saved_ctx });
        self.push_required_expr(DiagnosticKind::KUnexpectedInExpression);
    }

    pub(super) fn step_while_after_cond(&mut self, m: Marker, saved_ctx: Option<DiagnosticKind>) {
        if self.p.context_error_code.is_none() {
            self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInWhileBody);
        }
        self.p.kt_expect(SyntaxKind::R_PAREN);
        let body_saved = self.p.context_error_code;
        self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInWhileBody);
        self.tasks.push(KtTask::WhileFinish {
            m,
            saved_ctx,
            body_saved,
        });
        self.tasks
            .push(KtTask::ControlBody(DiagnosticKind::KUnexpectedInWhileBody));
    }

    pub(super) fn step_do_while_stmt(&mut self) {
        let saved_ctx = self.p.context_error_code;
        if self.p.context_error_code.is_none() {
            self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInDoBody);
        }
        let m = self.p.start();
        self.p.kt_expect(SyntaxKind::KT_DO_KW);
        if !self.p.at(SyntaxKind::KT_WHILE_KW) {
            let body_saved = self.p.context_error_code;
            self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInDoBody);
            self.tasks.push(KtTask::DoWhileAfterBody {
                m,
                saved_ctx,
                body_saved,
            });
            self.tasks
                .push(KtTask::ControlBody(DiagnosticKind::KUnexpectedInDoBody));
        } else {
            self.p.kt_expect_in(
                SyntaxKind::KT_WHILE_KW,
                DiagnosticKind::KExpectedWhileKeyword,
            );
            self.p
                .kt_expect_in(SyntaxKind::L_PAREN, DiagnosticKind::KExpectedLParen);
            self.tasks.push(KtTask::DoWhileFinish { m, saved_ctx });
            self.push_required_expr(DiagnosticKind::KUnexpectedInExpression);
        }
    }

    pub(super) fn step_do_while_after_body(
        &mut self,
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        body_saved: Option<DiagnosticKind>,
    ) {
        self.p.context_error_code = body_saved;
        if !self.p.kt_expect_in(
            SyntaxKind::KT_WHILE_KW,
            DiagnosticKind::KExpectedWhileKeyword,
        ) {
            // What follows is the next statement, not a condition.
            self.p.context_error_code = saved_ctx;
            self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_DO_WHILE_STMT));
            return;
        }
        self.p
            .kt_expect_in(SyntaxKind::L_PAREN, DiagnosticKind::KExpectedLParen);
        self.tasks.push(KtTask::DoWhileFinish { m, saved_ctx });
        self.push_required_expr(DiagnosticKind::KUnexpectedInExpression);
    }

    pub(super) fn step_for_stmt(&mut self) {
        let saved_ctx = self.p.context_error_code;
        if self.p.context_error_code.is_none() {
            self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInForHeader);
        }
        let m = self.p.start();
        self.p.kt_expect(SyntaxKind::KT_FOR_KW);
        self.p.kt_expect(SyntaxKind::L_PAREN);
        self.p.disable_newlines();
        statements::parse_for_header_before_iterable(self.p);
        self.tasks.push(KtTask::ForAfterIterable { m, saved_ctx });
        self.push_required_expr(DiagnosticKind::KUnexpectedInForHeader);
    }

    pub(super) fn step_for_after_iterable(&mut self, m: Marker, saved_ctx: Option<DiagnosticKind>) {
        self.p.enable_newlines();
        if self.p.context_error_code.is_none() {
            self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInForHeader);
        }
        self.p.kt_expect(SyntaxKind::R_PAREN);
        let body_saved = self.p.context_error_code;
        self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInForBody);
        self.tasks.push(KtTask::ForFinish {
            m,
            saved_ctx,
            body_saved,
        });
        self.tasks
            .push(KtTask::ControlBody(DiagnosticKind::KUnexpectedInForBody));
    }

    pub(super) fn step_when_expr(&mut self) {
        let m = self.p.start();
        self.p.bump(); // when
        if self.p.at(SyntaxKind::L_PAREN) {
            let subj = self.p.start();
            let saved_no_trailing = self.p.enter_disabled_newlines();
            self.p.bump(); // (
            if self.p.at(SyntaxKind::AT) {
                let next_after_ann = expressions::peek_after_when_subject_annotations(self.p);
                if matches!(
                    next_after_ann,
                    SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW
                ) {
                    let prop_m = self.p.start();
                    let mod_m = self.p.start();
                    while self.p.at(SyntaxKind::AT) {
                        declarations::parse_annotation(self.p);
                    }
                    mod_m.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
                    self.p.bump(); // val or var
                    expressions::parse_when_subject_variable(self.p);
                    prop_m.complete(self.p, SyntaxKind::KT_PROPERTY_DECL);
                    self.step_when_after_subject(m, subj, saved_no_trailing);
                } else {
                    let mod_m = self.p.start();
                    while self.p.at(SyntaxKind::AT) {
                        declarations::parse_annotation(self.p);
                    }
                    mod_m.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
                    self.tasks.push(KtTask::WhenAfterSubject {
                        m,
                        subj,
                        saved_no_trailing,
                    });
                    self.push_required_expr(DiagnosticKind::KUnexpectedInExpression);
                }
            } else if self.p.at(SyntaxKind::KT_VAL_KW) || self.p.at(SyntaxKind::KT_VAR_KW) {
                let prop_m = self.p.start();
                self.p.bump();
                expressions::parse_when_subject_variable(self.p);
                prop_m.complete(self.p, SyntaxKind::KT_PROPERTY_DECL);
                self.step_when_after_subject(m, subj, saved_no_trailing);
            } else {
                self.tasks.push(KtTask::WhenAfterSubject {
                    m,
                    subj,
                    saved_no_trailing,
                });
                self.push_required_expr(DiagnosticKind::KUnexpectedInExpression);
            }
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
        self.p
            .kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
        self.p.leave_disabled_newlines(saved_no_trailing);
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
                entry_default_code: DiagnosticKind::KUnexpectedInWhenBody,
            })));
        } else {
            self.p
                .error_diagnostic(DiagnosticKind::KUnexpectedInPrimaryExpression);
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
                self.push_required_expr(DiagnosticKind::KUnexpectedInWhenCondition);
            } else {
                self.step_when_after_guard(entry_state, true);
            }
            return;
        }
        self.tasks
            .push(KtTask::WhenEntryCondLoop(Box::new(WhenEntryState {
                m: entry_m,
                before,
                when_state: state,
            })));
        self.push_when_condition();
    }

    pub(super) fn step_when_after_guard(&mut self, state: Box<WhenEntryState>, is_else: bool) {
        if is_else {
            self.p
                .kt_expect_in(SyntaxKind::ARROW, DiagnosticKind::KExpectedWhenArrow);
        } else if !self.p.eat(SyntaxKind::ARROW) {
            let diag =
                if self.p.context_error_code == Some(DiagnosticKind::KUnexpectedInWhenCondition) {
                    DiagnosticKind::KUnexpectedInWhenCondition
                } else {
                    state.when_state.entry_default_code
                };
            self.p.error_diagnostic(diag);
        }
        self.tasks.push(KtTask::WhenEntryFinish(state));
        self.tasks.push(KtTask::WhenEntryBody);
    }

    fn push_when_condition(&mut self) {
        let m = self.p.start();
        match self.p.current() {
            SyntaxKind::KT_IN_KW => {
                self.p.bump();
                self.tasks.push(KtTask::WhenCondFinish { m });
                self.tasks.push(KtTask::FullExpr);
            }
            SyntaxKind::KT_IS_KW => {
                self.p.bump();
                types::require_type(self.p, DiagnosticKind::KUnexpectedInWhenCondition);
                m.complete(self.p, SyntaxKind::KT_WHEN_CONDITION);
            }
            SyntaxKind::BANG
                if self.p.nth(1) == SyntaxKind::KT_IN_KW
                    || self.p.nth(1) == SyntaxKind::KT_IS_KW =>
            {
                self.p.bump(); // !
                if self.p.at(SyntaxKind::KT_IN_KW) {
                    self.p.bump();
                    self.tasks.push(KtTask::WhenCondFinish { m });
                    self.tasks.push(KtTask::FullExpr);
                } else {
                    self.p.bump();
                    types::require_type(self.p, DiagnosticKind::KUnexpectedInWhenCondition);
                    m.complete(self.p, SyntaxKind::KT_WHEN_CONDITION);
                }
            }
            _ => {
                self.tasks.push(KtTask::WhenCondFinish { m });
                self.tasks.push(KtTask::FullExpr);
            }
        }
    }

    pub(super) fn step_when_entry_cond_loop(&mut self, mut state: Box<WhenEntryState>) {
        if self.p.eat(SyntaxKind::COMMA) {
            state.when_state.entry_default_code = DiagnosticKind::KUnexpectedInWhenEntry;
            if !self.p.at(SyntaxKind::ARROW) {
                self.tasks.push(KtTask::WhenEntryCondLoop(state));
                self.push_when_condition();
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
            self.push_required_expr(DiagnosticKind::KUnexpectedInWhenCondition);
            return;
        }
        self.step_when_after_guard(state, false);
    }

    pub(super) fn step_when_entry_finish(&mut self, state: Box<WhenEntryState>) {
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

    pub(super) fn step_when_entry_body(&mut self) {
        if self.p.at(SyntaxKind::L_BRACE) {
            if expressions::has_lambda_params(self.p, 1) {
                self.tasks.push(KtTask::FullExpr);
            } else {
                self.tasks.push(KtTask::Block);
            }
        } else if self.p.at(SyntaxKind::AT) && expressions::annotated_brace_is_block(self.p) {
            let m = self.p.start();
            while self.p.at(SyntaxKind::AT) {
                declarations::parse_annotation(self.p);
            }
            self.tasks.push(KtTask::CompleteWrapper {
                m,
                kind: SyntaxKind::KT_ANNOTATED_EXPR,
            });
            self.tasks.push(KtTask::Block);
        } else if matches!(
            self.p.current(),
            SyntaxKind::KT_FOR_KW | SyntaxKind::KT_WHILE_KW | SyntaxKind::KT_DO_KW
        ) {
            self.tasks.push(KtTask::Stmt);
        } else {
            self.tasks.push(KtTask::WhenEntryBodyAfterExpr);
            self.tasks.push(KtTask::FullExpr);
        }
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
                    .missing_token_diagnostic(DiagnosticKind::KUnexpectedInCatchClause);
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
                .error_diagnostic(DiagnosticKind::KExpectedCatchOrFinally);
        }
        self.last_expr = Some(state.m.complete(self.p, SyntaxKind::KT_TRY_EXPR));
    }
}
