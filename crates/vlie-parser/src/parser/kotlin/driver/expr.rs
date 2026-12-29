// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Expression parsing steps for [`KtDriver`].

use vlie_common::SyntaxKind;
use vlie_common::depth::DepthGuard;

use super::{BracketState, KtDriver, KtTask};
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::kotlin::{declarations, expressions, statements, types};
use crate::parser::marker::{CompletedMarker, Marker};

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
        let Some(_depth) = vlie_common::depth::enter() else {
            self.p.depth_exceeded(DiagnosticKind::KInternalLimit);
            return;
        };
        let m = target.precede(self.p);
        self.p.bump();
        self.tasks.push(KtTask::FinishAssign { m, _depth });
        self.tasks.push(KtTask::RequiredExpr);
    }

    pub(super) fn step_expr(&mut self, min_bp: u8) {
        let Some(_depth) = vlie_common::depth::enter() else {
            self.p.depth_exceeded(DiagnosticKind::KInternalLimit);
            self.last_expr = None;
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
            SyntaxKind::PLUS
            | SyntaxKind::MINUS
            | SyntaxKind::BANG
            | SyntaxKind::PLUS_PLUS
            | SyntaxKind::MINUS_MINUS
            | SyntaxKind::BANG_BANG => {
                let m = self.p.start();
                if self.p.at(SyntaxKind::BANG_BANG) {
                    self.p.bump_split(SyntaxKind::BANG, SyntaxKind::BANG);
                } else {
                    self.p.bump();
                }
                self.tasks.push(KtTask::FinishUnary {
                    m,
                    kind: SyntaxKind::KT_UNARY_EXPR,
                });
                self.tasks.push(KtTask::Expr { min_bp: 29 });
            }
            SyntaxKind::STAR => {
                // Only an argument can be spread.
                self.p
                    .error_diagnostic(DiagnosticKind::KUnexpectedInExpression);
                self.push_spread();
            }
            SyntaxKind::IDENT if expressions::is_label(self.p) => {
                let Some(depth) = self.enter_prefixed() else {
                    return;
                };
                let m = self.p.start();
                declarations::kt_parse_name(self.p);
                self.p.bump(); // @
                self.push_prefixed_operand(m, SyntaxKind::KT_LABELED_EXPR, depth, false);
            }
            SyntaxKind::COLON_COLON => {
                let m = self.p.start();
                self.last_expr = Some(self.finish_callable_ref(m));
            }
            SyntaxKind::AT => {
                let Some(depth) = self.enter_prefixed() else {
                    return;
                };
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
                self.push_prefixed_operand(
                    m,
                    SyntaxKind::KT_ANNOTATED_EXPR,
                    depth,
                    newline_before_expr,
                );
            }
            _ => self.step_primary(),
        }
    }

    /// Parse `*argument`.
    pub(super) fn push_spread(&mut self) {
        let m = self.p.start();
        self.p.bump(); // *
        self.tasks.push(KtTask::FinishUnary {
            m,
            kind: SyntaxKind::KT_SPREAD_EXPR,
        });
        self.tasks.push(KtTask::FullExpr);
    }

    /// Finish the callable reference or class literal at `m`, from its `::` or
    /// from the `?`s before it: `::name`, `Type?::name`, `Type::class`.
    pub(super) fn finish_callable_ref(&mut self, m: Marker) -> CompletedMarker {
        while self.p.eat(SyntaxKind::QUESTION) {}
        self.p.bump(); // ::
        if self.p.at(SyntaxKind::IDENT) {
            declarations::kt_parse_name_ref(self.p);
        } else if !self.p.eat(SyntaxKind::KT_CLASS_KW) {
            self.p
                .error_diagnostic(DiagnosticKind::KUnexpectedAfterCallableRef);
        }
        m.complete(self.p, SyntaxKind::KT_CALLABLE_REF)
    }

    /// Take the level of a label or annotation, whose operand can be labeled or
    /// annotated again.
    fn enter_prefixed(&mut self) -> Option<DepthGuard> {
        let depth = vlie_common::depth::enter();
        if depth.is_none() {
            self.p.depth_exceeded(DiagnosticKind::KInternalLimit);
            self.last_expr = None;
        }
        depth
    }

    /// Parse what a label or annotation at `m` applies to. A loop and a
    /// declaration are operands with no value. An annotation on a line of its
    /// own applies to the `full_expr` after it, and any other to one operand.
    fn push_prefixed_operand(
        &mut self,
        m: Marker,
        kind: SyntaxKind,
        _depth: DepthGuard,
        full_expr: bool,
    ) {
        let task = match self.p.current() {
            SyntaxKind::KT_FOR_KW => Some(KtTask::ForStmt),
            SyntaxKind::KT_WHILE_KW => Some(KtTask::WhileStmt),
            SyntaxKind::KT_DO_KW => Some(KtTask::DoWhileStmt),
            _ => None,
        };
        let declaration = kind == SyntaxKind::KT_LABELED_EXPR
            && matches!(
                self.p.current(),
                SyntaxKind::KT_VAL_KW
                    | SyntaxKind::KT_VAR_KW
                    | SyntaxKind::KT_CLASS_KW
                    | SyntaxKind::KT_INTERFACE_KW
                    | SyntaxKind::KT_TYPEALIAS_KW
            );
        self.tasks.push(KtTask::FinishPrefixed {
            m,
            kind,
            expects_expr: task.is_none() && !declaration,
            _depth,
        });
        if let Some(task) = task {
            self.tasks.push(task);
        } else if declaration {
            declarations::parse_declaration(self.p);
        } else if full_expr {
            self.tasks.push(KtTask::FullExpr);
        } else {
            self.tasks.push(KtTask::PostfixOnly);
            self.tasks.push(KtTask::Prefix);
        }
    }

    /// Report `kind` at the current token, which should start an expression,
    /// and leave an empty `ERROR` node in the expression's place.
    pub(super) fn missing_expr(&mut self, kind: DiagnosticKind) {
        let em = self.p.start();
        self.p
            .error_diagnostic_expecting(kind, expressions::EXPR_START_TOKENS);
        em.complete(self.p, SyntaxKind::ERROR);
    }

    pub(super) fn step_finish_unary(&mut self, m: Marker, kind: SyntaxKind) {
        if self.last_expr.is_none() {
            self.missing_expr(DiagnosticKind::KUnexpectedInExpression);
        }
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
            SyntaxKind::INTERPOLATION_PREFIX | SyntaxKind::STRING_TEMPLATE_START => {
                let m = self.p.start();
                let has_prefix = self.p.eat(SyntaxKind::INTERPOLATION_PREFIX);
                let saved_ctx = self.p.context_error_code;
                self.p
                    .context_error_code
                    .get_or_insert(DiagnosticKind::KUnexpectedInStringTemplate);
                // A prefix with no string after it stands alone.
                if !self.p.eat(SyntaxKind::STRING_TEMPLATE_START) && has_prefix {
                    self.p.kt_expect(SyntaxKind::STRING_TEMPLATE_START);
                    self.p.context_error_code = saved_ctx;
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_STRING_TEMPLATE_EXPR));
                    return;
                }
                self.tasks.push(KtTask::StringTemplate { m, saved_ctx });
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
                        types::expect_type_after(p);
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
                self.open_brackets(m, false);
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
            SyntaxKind::KT_OBJECT_KW => {
                let m = self.p.start();
                self.p.bump();
                if self.p.at(SyntaxKind::COLON) {
                    declarations::parse_super_type_list(self.p);
                }
                if self.p.at(SyntaxKind::L_BRACE) {
                    declarations::parse_class_body(self.p);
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
        let has_name = declarations::parse_fun_signature(self.p);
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
            self.tasks.push(KtTask::RequiredExpr);
        } else {
            self.last_expr = Some(m.complete(self.p, kind));
        }
    }

    pub(super) fn step_finish_paren(&mut self, m: Marker, saved_no_trailing: bool) {
        if self.last_expr.is_none() {
            self.missing_expr(DiagnosticKind::KEmptyParenthesizedExpression);
        }
        self.p
            .kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
        self.p.leave_disabled_newlines(saved_no_trailing);
        self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_PAREN_EXPR));
    }

    /// Open the brackets of the index expression or the collection literal at
    /// `m`. Only a literal can be empty.
    pub(super) fn open_brackets(&mut self, m: Marker, is_index: bool) {
        let saved_no_trailing = self.p.enter_disabled_newlines();
        self.p.bump(); // [
        let state = Box::new(BracketState {
            m,
            saved_ctx: self.p.context_error_code,
            saved_no_trailing,
            is_index,
        });
        self.p.context_error_code = Some(state.error_kind());
        if !self.p.at(SyntaxKind::R_BRACKET) {
            self.tasks.push(KtTask::BracketAfterItem(state));
            self.tasks.push(KtTask::EnclosedExpr);
            return;
        }
        if is_index {
            self.missing_expr(state.error_kind());
        }
        self.finish_brackets(state);
    }

    pub(super) fn step_bracket_after_item(&mut self, state: Box<BracketState>) {
        if self.last_expr.is_none() {
            self.missing_expr(state.error_kind());
        }
        if declarations::list_goes_on(
            self.p,
            SyntaxKind::R_BRACKET,
            state.error_kind(),
            statements::at_unclosed_bracket_end,
            |p| expressions::is_expr_start(p.current()),
        ) {
            self.tasks.push(KtTask::BracketAfterItem(state));
            self.tasks.push(KtTask::EnclosedExpr);
        } else {
            self.finish_brackets(state);
        }
    }

    fn finish_brackets(&mut self, state: Box<BracketState>) {
        let BracketState {
            m,
            saved_ctx,
            saved_no_trailing,
            is_index,
        } = *state;
        self.p.context_error_code = saved_ctx;
        self.p
            .kt_expect_in(SyntaxKind::R_BRACKET, DiagnosticKind::KExpectedRBracket);
        self.p.leave_disabled_newlines(saved_no_trailing);
        if is_index {
            let lhs = m.complete(self.p, SyntaxKind::KT_INDEX_EXPR);
            self.tasks.push(KtTask::PostfixLoop { lhs });
        } else {
            self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_COLLECTION_LITERAL_EXPR));
        }
    }
}

impl BracketState {
    /// The kind that reports what can't stand in these brackets.
    fn error_kind(&self) -> DiagnosticKind {
        if self.is_index {
            DiagnosticKind::KUnexpectedInIndexArguments
        } else {
            DiagnosticKind::KUnexpectedInCollectionLiteral
        }
    }
}
