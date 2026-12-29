// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Expression parsing steps for [`KtDriver`].

use vlie_common::SyntaxKind;
use vlie_common::depth::DepthGuard;

use super::{CollectionState, KtDriver, KtTask};
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::kotlin::{declarations, expressions, statements, types};
use crate::parser::marker::Marker;

fn is_assignment_op(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::EQ
            | SyntaxKind::PLUS_EQ
            | SyntaxKind::MINUS_EQ
            | SyntaxKind::STAR_EQ
            | SyntaxKind::SLASH_EQ
            | SyntaxKind::PERCENT_EQ
    )
}

impl KtDriver<'_, '_> {
    /// Push the expression a position requires, reporting a missing one as
    /// `kind`.
    pub(super) fn push_required_expr(&mut self, kind: DiagnosticKind) {
        self.tasks.push(KtTask::RequireExpr(kind));
        self.tasks.push(KtTask::FullExpr);
    }

    /// Report `kind` when the expression just parsed is missing, at the token
    /// that stands in its place, which stays for the construct around it. An
    /// empty `ERROR` node marks the place.
    pub(super) fn report_missing_expr(&mut self, kind: DiagnosticKind) {
        if self.last_expr.is_none() {
            let em = self.p.start();
            self.p
                .error_diagnostic_expecting(kind, expressions::EXPR_START_TOKENS);
            em.complete(self.p, SyntaxKind::ERROR);
        }
    }

    pub(super) fn step_full_expr(&mut self) {
        self.tasks.push(KtTask::FullExprAfterLhs);
        self.tasks.push(KtTask::Expr { min_bp: 0 });
    }

    pub(super) fn step_full_expr_after_lhs(&mut self) {
        let Some(target) = self.last_expr else {
            return;
        };
        if !is_assignment_op(self.p.current()) || self.p.interrupted_with_newline() {
            return;
        }
        let m = target.precede(self.p);
        self.p.bump();
        self.tasks.push(KtTask::FinishAssign { m });
        self.push_required_expr(DiagnosticKind::KUnexpectedInExpression);
    }

    pub(super) fn step_expr(&mut self, min_bp: u8) {
        let Some(_depth) = vlie_common::depth::enter() else {
            self.last_expr = Some(self.p.depth_exceeded(DiagnosticKind::KInternalLimit));
            return;
        };
        let start = self.p.current_pos();
        self.tasks.push(KtTask::ExprAfterPrefix {
            start,
            min_bp,
            _depth,
        });
        self.tasks.push(KtTask::Prefix);
    }

    pub(super) fn step_expr_after_prefix(&mut self, start: usize, min_bp: u8, _depth: DepthGuard) {
        let Some(lhs) = self.last_expr else {
            return;
        };
        self.tasks.push(KtTask::InfixLoop {
            start,
            min_bp,
            _depth,
        });
        self.tasks.push(KtTask::PostfixLoop { lhs });
    }

    pub(super) fn step_prefix(&mut self) {
        match self.p.current() {
            SyntaxKind::PLUS | SyntaxKind::MINUS | SyntaxKind::BANG => {
                let m = self.p.start();
                self.p.bump();
                self.tasks.push(KtTask::FinishUnary {
                    m,
                    kind: SyntaxKind::KT_UNARY_EXPR,
                });
                self.tasks.push(KtTask::Expr { min_bp: 29 });
            }
            SyntaxKind::BANG_BANG => {
                let m = self.p.start();
                self.p.bump_split(SyntaxKind::BANG, SyntaxKind::BANG);
                self.tasks.push(KtTask::FinishUnary {
                    m,
                    kind: SyntaxKind::KT_UNARY_EXPR,
                });
                self.tasks.push(KtTask::Expr { min_bp: 29 });
            }
            SyntaxKind::PLUS_PLUS | SyntaxKind::MINUS_MINUS => {
                let m = self.p.start();
                self.p.bump();
                self.tasks.push(KtTask::FinishUnary {
                    m,
                    kind: SyntaxKind::KT_UNARY_EXPR,
                });
                self.tasks.push(KtTask::Expr { min_bp: 29 });
            }
            SyntaxKind::IDENT if expressions::is_label(self.p) => {
                let m = self.p.start();
                declarations::kt_parse_name(self.p);
                self.p.bump(); // @
                self.tasks.push(KtTask::FinishLabeled { m });
                match self.p.current() {
                    SyntaxKind::KT_FOR_KW => self.tasks.push(KtTask::ForStmt),
                    SyntaxKind::KT_WHILE_KW => self.tasks.push(KtTask::WhileStmt),
                    SyntaxKind::KT_DO_KW => self.tasks.push(KtTask::DoWhileStmt),
                    SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW
                        if !self.p.at_newline_boundary() =>
                    {
                        declarations::parse_declaration(self.p);
                    }
                    _ => {
                        self.tasks
                            .push(KtTask::RequireExpr(DiagnosticKind::KUnexpectedInExpression));
                        self.tasks.push(KtTask::PostfixOnly);
                        self.tasks.push(KtTask::Prefix);
                    }
                }
            }
            SyntaxKind::COLON_COLON => {
                let m = self.p.start();
                self.p.bump(); // ::
                if self.p.at(SyntaxKind::KT_CLASS_KW) {
                    self.p.bump();
                } else if self.p.at(SyntaxKind::IDENT) {
                    declarations::kt_parse_name_ref(self.p);
                } else {
                    self.p
                        .error_diagnostic(DiagnosticKind::KUnexpectedAfterCallableRef);
                }
                self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_CALLABLE_REF));
            }
            SyntaxKind::AT => {
                let m = self.p.start();
                let mod_m = self.p.start();
                while self.p.at(SyntaxKind::AT) {
                    declarations::parse_annotation(self.p);
                }
                if self.p.at(SyntaxKind::KT_FUN_KW) {
                    mod_m.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
                    self.p.bump(); // fun
                    self.push_anon_fun_rest(m, false);
                    return;
                }
                mod_m.abandon(self.p);
                let newline_before_expr = self.p.at_newline_boundary();
                match self.p.current() {
                    SyntaxKind::KT_FOR_KW => {
                        self.tasks.push(KtTask::FinishAnnotated {
                            m,
                            check_found: false,
                        });
                        self.tasks.push(KtTask::ForStmt);
                    }
                    SyntaxKind::KT_WHILE_KW => {
                        self.tasks.push(KtTask::FinishAnnotated {
                            m,
                            check_found: false,
                        });
                        self.tasks.push(KtTask::WhileStmt);
                    }
                    SyntaxKind::KT_DO_KW => {
                        self.tasks.push(KtTask::FinishAnnotated {
                            m,
                            check_found: false,
                        });
                        self.tasks.push(KtTask::DoWhileStmt);
                    }
                    _ => {
                        self.tasks.push(KtTask::FinishAnnotated {
                            m,
                            check_found: true,
                        });
                        if newline_before_expr {
                            self.tasks.push(KtTask::FullExpr);
                        } else {
                            self.tasks.push(KtTask::PostfixOnly);
                            self.tasks.push(KtTask::Prefix);
                        }
                    }
                }
            }
            _ => self.step_primary(),
        }
    }

    pub(super) fn step_finish_unary(&mut self, m: Marker, kind: SyntaxKind) {
        self.report_missing_expr(DiagnosticKind::KUnexpectedInExpression);
        self.last_expr = Some(m.complete(self.p, kind));
    }

    pub(super) fn step_primary(&mut self) {
        match self.p.current() {
            SyntaxKind::INT_LITERAL
            | SyntaxKind::LONG_LITERAL
            | SyntaxKind::UINT_LITERAL
            | SyntaxKind::ULONG_LITERAL
            | SyntaxKind::FLOAT_LITERAL
            | SyntaxKind::DOUBLE_LITERAL
            | SyntaxKind::CHAR_LITERAL
            | SyntaxKind::STRING_LITERAL
            | SyntaxKind::TEXT_BLOCK
            | SyntaxKind::KT_TRUE_KW
            | SyntaxKind::KT_FALSE_KW
            | SyntaxKind::KT_NULL_KW => {
                let m = self.p.start();
                self.p.bump();
                self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_LITERAL_EXPR));
            }
            SyntaxKind::INTERPOLATION_PREFIX => {
                let m = self.p.start();
                self.p.bump();
                let inner_saved_ctx = self.p.context_error_code;
                if self.p.context_error_code.is_none() {
                    self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInStringTemplate);
                }
                self.p.kt_expect(SyntaxKind::STRING_TEMPLATE_START);
                let saved_ctx = self.p.context_error_code;
                if self.p.context_error_code.is_none() {
                    self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInStringTemplate);
                }
                self.tasks.push(KtTask::RestoreCtx(inner_saved_ctx));
                self.tasks.push(KtTask::StringTemplate {
                    m,
                    saved_ctx,
                    inner_saved_ctx: None,
                });
            }
            SyntaxKind::STRING_TEMPLATE_START => {
                let m = self.p.start();
                self.p.bump();
                let saved_ctx = self.p.context_error_code;
                if self.p.context_error_code.is_none() {
                    self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInStringTemplate);
                }
                self.tasks.push(KtTask::StringTemplate {
                    m,
                    saved_ctx,
                    inner_saved_ctx: None,
                });
            }
            SyntaxKind::KT_THIS_KW => {
                let m = self.p.start();
                self.p.bump();
                expressions::parse_receiver_label(self.p);
                self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_THIS_EXPR));
            }
            SyntaxKind::KT_SUPER_KW => {
                let m = self.p.start();
                self.p.bump();
                if self.p.at(SyntaxKind::LT) {
                    self.p.with_disabled_newlines(|p| {
                        p.bump();
                        types::expect_type(p);
                        p.kt_expect_in(SyntaxKind::GT, DiagnosticKind::KExpectedGt);
                    });
                }
                expressions::parse_receiver_label(self.p);
                self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_SUPER_EXPR));
            }
            SyntaxKind::L_PAREN => {
                let m = self.p.start();
                let saved_no_trailing = self.p.enter_disabled_newlines();
                self.p.bump(); // (
                self.tasks.push(KtTask::FinishParen {
                    m,
                    saved_no_trailing,
                });
                self.tasks.push(KtTask::EnclosedExpr);
            }
            SyntaxKind::L_BRACKET => {
                let m = self.p.start();
                let saved_no_trailing = self.p.enter_disabled_newlines();
                self.p.bump(); // [
                let saved_ctx = self.p.context_error_code;
                self.p.context_error_code = Some(DiagnosticKind::KUnexpectedInCollectionLiteral);
                self.tasks
                    .push(KtTask::CollectionItem(Box::new(CollectionState {
                        m,
                        saved_ctx,
                        saved_no_trailing,
                        first: true,
                    })));
            }
            SyntaxKind::L_BRACE => self.tasks.push(KtTask::Lambda),
            SyntaxKind::KT_IF_KW => self.tasks.push(KtTask::IfExpr),
            SyntaxKind::KT_WHEN_KW => self.tasks.push(KtTask::WhenExpr),
            SyntaxKind::KT_TRY_KW => self.tasks.push(KtTask::TryExpr),
            SyntaxKind::KT_WHILE_KW => self.tasks.push(KtTask::WhileStmt),
            SyntaxKind::KT_FOR_KW => self.tasks.push(KtTask::ForStmt),
            SyntaxKind::KT_DO_KW => self.tasks.push(KtTask::DoWhileStmt),
            SyntaxKind::KT_RETURN_KW
            | SyntaxKind::KT_THROW_KW
            | SyntaxKind::KT_BREAK_KW
            | SyntaxKind::KT_CONTINUE_KW => {
                let m = self.p.start();
                let kind = self.p.current();
                self.p.bump();
                if kind != SyntaxKind::KT_THROW_KW {
                    expressions::parse_jump_label(self.p);
                }
                if kind == SyntaxKind::KT_THROW_KW {
                    self.tasks.push(KtTask::FinishJump {
                        m,
                        require_expr: true,
                    });
                    self.tasks.push(KtTask::FullExpr);
                } else if kind == SyntaxKind::KT_RETURN_KW
                    && !self.p.at_end()
                    && !self.p.at_newline_boundary()
                    && expressions::is_expr_start(self.p.current())
                {
                    self.tasks.push(KtTask::FinishJump {
                        m,
                        require_expr: false,
                    });
                    self.tasks.push(KtTask::FullExpr);
                } else {
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_JUMP_EXPR));
                }
            }
            // On a line of its own, a function or an object with a name is the
            // next declaration, so `val a =` before it has no value.
            SyntaxKind::KT_FUN_KW | SyntaxKind::KT_OBJECT_KW
                if self.p.at_newline_boundary()
                    && statements::declaration_on_new_line(self.p).is_some() =>
            {
                self.last_expr = None;
            }
            SyntaxKind::KT_OBJECT_KW => {
                let m = self.p.start();
                self.p.bump();
                if self.p.at(SyntaxKind::COLON) {
                    declarations::parse_super_type_list_public(self.p);
                }
                if self.p.at(SyntaxKind::L_BRACE) {
                    declarations::parse_class_body_public(self.p);
                } else {
                    self.p
                        .error_diagnostic(DiagnosticKind::KUnexpectedInObjectLiteral);
                }
                self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_OBJECT_LITERAL));
            }
            SyntaxKind::IDENT => {
                if self.p.current_text() == "suspend" && self.p.nth(1) == SyntaxKind::KT_FUN_KW {
                    let m = self.p.start();
                    let mod_m = self.p.start();
                    self.p.bump(); // suspend
                    mod_m.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
                    self.p.bump(); // fun
                    self.push_anon_fun_rest(m, false);
                } else if self.p.current_text() == "context"
                    && self.p.nth(1) == SyntaxKind::L_PAREN
                    && declarations::looks_like_context_lambda(self.p)
                {
                    let m = self.p.start();
                    declarations::parse_context_receiver_list(self.p);
                    if self.p.at(SyntaxKind::KT_FUN_KW) {
                        self.p.bump(); // fun
                        self.push_anon_fun_rest(m, false);
                    } else if self.p.at(SyntaxKind::L_BRACE) {
                        self.tasks.push(KtTask::CompleteExpr {
                            m,
                            kind: SyntaxKind::KT_ANONYMOUS_FUN_EXPR,
                        });
                        self.tasks.push(KtTask::Lambda);
                    } else {
                        self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_NAME_EXPR));
                    }
                } else {
                    let m = self.p.start();
                    declarations::kt_parse_name_ref(self.p);
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_NAME_EXPR));
                }
            }
            SyntaxKind::KT_FUN_KW => {
                let m = self.p.start();
                self.p.bump(); // fun
                self.push_anon_fun_rest(m, true);
            }
            _ => {
                self.last_expr = None;
            }
        }
    }

    fn push_anon_fun_rest(&mut self, m: Marker, allow_named: bool) {
        let has_name = expressions::parse_anon_fun_header(self.p);
        let kind = if allow_named && has_name {
            SyntaxKind::KT_FUN_DECL
        } else {
            SyntaxKind::KT_ANONYMOUS_FUN_EXPR
        };
        if self.p.at(SyntaxKind::L_BRACE) {
            self.tasks.push(KtTask::FinishAnonFun { m, kind });
            self.tasks.push(KtTask::Block);
        } else if self.p.eat(SyntaxKind::EQ) {
            self.tasks.push(KtTask::FinishAnonFun { m, kind });
            self.push_required_expr(DiagnosticKind::KUnexpectedInExpression);
        } else {
            self.last_expr = Some(m.complete(self.p, kind));
        }
    }

    pub(super) fn step_finish_paren(&mut self, m: Marker, saved_no_trailing: bool) {
        if self.last_expr.is_none() {
            let em = self.p.start();
            self.p
                .error_diagnostic(DiagnosticKind::KEmptyParenthesizedExpression);
            em.complete(self.p, SyntaxKind::ERROR);
        }
        self.p
            .kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
        self.p.leave_disabled_newlines(saved_no_trailing);
        self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_PAREN_EXPR));
    }

    pub(super) fn step_collection_item(&mut self, state: Box<CollectionState>) {
        if state.first {
            if self.p.at(SyntaxKind::R_BRACKET) {
                self.finish_collection(state);
                return;
            }
            self.tasks.push(KtTask::CollectionAfterItem(state));
            self.tasks.push(KtTask::EnclosedExpr);
        } else if self.p.eat(SyntaxKind::COMMA) {
            if self.p.at(SyntaxKind::R_BRACKET) {
                self.finish_collection(state);
                return;
            }
            self.tasks.push(KtTask::CollectionAfterItem(state));
            self.tasks.push(KtTask::EnclosedExpr);
        } else {
            self.finish_collection(state);
        }
    }

    pub(super) fn step_collection_after_item(&mut self, mut state: Box<CollectionState>) {
        if self.last_expr.is_none() {
            self.p
                .error_diagnostic(DiagnosticKind::KUnexpectedInCollectionLiteral);
            expressions::skip_to_literal_end(self.p);
            self.finish_collection(state);
        } else {
            state.first = false;
            self.tasks.push(KtTask::CollectionItem(state));
        }
    }

    fn finish_collection(&mut self, state: Box<CollectionState>) {
        self.p.context_error_code = state.saved_ctx;
        self.p
            .kt_expect_in(SyntaxKind::R_BRACKET, DiagnosticKind::KExpectedRBracket);
        self.p.leave_disabled_newlines(state.saved_no_trailing);
        self.last_expr = Some(
            state
                .m
                .complete(self.p, SyntaxKind::KT_COLLECTION_LITERAL_EXPR),
        );
    }
}
