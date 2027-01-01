// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Expression parsing steps for [`KtDriver`].

use vlie_diagnostics::DiagnosticKind;
use vlie_runtime::depth::DepthGuard;
use vlie_syntax_kind::SyntaxKind;

use super::decl::KtDeclTask;
use super::{BracketState, KtDriver, KtTask};
use crate::declarations::{AfterElement, AnnotationKind};
use crate::lists::ListEnd;
use crate::{declarations, expressions, statements, types};
use vlie_syntax::parser::marker::{CompletedMarker, Marker};

/// The end of an index expression's arguments.
const INDEX_END: ListEnd = ListEnd {
    token: SyntaxKind::R_BRACKET,
    missing: DiagnosticKind::KExpectedRBracket,
};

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
        if !is_assignment_op(self.p.current()) || crate::newlines::interrupted_with_newline(self.p)
        {
            return;
        }
        let Some(_depth) = vlie_runtime::depth::enter() else {
            self.p.depth_exceeded(DiagnosticKind::KInternalLimit);
            return;
        };
        let m = target.precede(self.p);
        self.p.bump();
        self.tasks.push(KtTask::FinishAssign { m, _depth });
        self.tasks.push(KtTask::RequiredExpr);
    }

    pub(super) fn step_expr(&mut self, min_bp: u8) {
        let Some(_depth) = vlie_runtime::depth::enter() else {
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
                let start = self.p.current_pos();
                let m = self.p.start();
                declarations::kt_parse_name(self.p);
                self.p.bump(); // @
                self.push_prefixed_operand(m, start, SyntaxKind::KT_LABELED_EXPR, depth, false);
            }
            SyntaxKind::COLON_COLON => {
                let m = self.p.start();
                self.last_expr = Some(self.finish_callable_ref(m));
            }
            SyntaxKind::AT => {
                let Some(depth) = self.enter_prefixed() else {
                    return;
                };
                let start = self.p.current_pos();
                let m = self.p.start();
                let mod_m = self.p.start();
                self.step_annotated_prefix_loop(m, mod_m, start, depth);
            }
            _ => self.step_primary(),
        }
    }

    pub(super) fn step_annotated_prefix_loop(
        &mut self,
        m: Marker,
        mod_m: Marker,
        start: usize,
        _depth: DepthGuard,
    ) {
        if self.p.at(SyntaxKind::AT) {
            self.tasks.push(KtTask::AnnotatedPrefixLoop {
                m,
                mod_m,
                start,
                _depth,
            });
            self.push_decl(KtDeclTask::Annotation(AnnotationKind::Declaration));
            return;
        }
        if self.p.at(SyntaxKind::KT_FUN_KW) {
            mod_m.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
            self.p.bump(); // fun
            self.tasks.push(KtTask::DropDepth(_depth));
            self.push_anon_fun(m, false);
            return;
        }
        mod_m.abandon(self.p);
        let full_expr = self.p.at_newline_boundary();
        self.push_prefixed_operand(m, start, SyntaxKind::KT_ANNOTATED_EXPR, _depth, full_expr);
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
        let depth = vlie_runtime::depth::enter();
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
        start: usize,
        kind: SyntaxKind,
        _depth: DepthGuard,
        full_expr: bool,
    ) {
        if kind == SyntaxKind::KT_LABELED_EXPR
            && self.p.at_newline_boundary()
            && statements::declaration_on_new_line(self.p).is_some()
        {
            self.missing_expr(DiagnosticKind::KUnexpectedInPrimaryExpression);
            self.last_expr = Some(m.complete(self.p, kind));
            return;
        }
        let task = match self.p.current() {
            SyntaxKind::KT_FOR_KW => Some(KtTask::ForStmt),
            SyntaxKind::KT_WHILE_KW => Some(KtTask::WhileStmt),
            SyntaxKind::KT_DO_KW => Some(KtTask::DoWhileStmt),
            _ => None,
        };
        let declaration = kind == SyntaxKind::KT_LABELED_EXPR
            && !self.p.at_newline_boundary()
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
            start,
            kind,
            expects_expr: task.is_none() && !declaration,
            _depth,
        });
        if let Some(task) = task {
            self.tasks.push(task);
        } else if declaration {
            self.push_decl(KtDeclTask::Declaration);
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
                // Optional type: super<Type>. As in kotlinc, a `<` with no `>`
                // after its type is the comparison operator.
                if self.p.at(SyntaxKind::LT) {
                    let before_qualifier = self.p.checkpoint();
                    let closed = self.p.with_disabled_newlines(|p| {
                        p.bump();
                        types::expect_type_after(p);
                        p.eat(SyntaxKind::GT)
                    });
                    if !closed {
                        self.p.rollback(before_qualifier);
                    }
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
            // The named declaration after an unfinished expression belongs
            // to the enclosing statement list, even if it is a function.
            SyntaxKind::KT_FUN_KW | SyntaxKind::KT_OBJECT_KW
                if self.p.at_newline_boundary()
                    && statements::declaration_on_new_line(self.p).is_some() =>
            {
                self.last_expr = None;
            }
            SyntaxKind::KT_OBJECT_KW => {
                self.push_decl(KtDeclTask::ObjectLiteral);
            }
            SyntaxKind::IDENT => {
                if self.p.current_text() == "suspend" && self.p.nth(1) == SyntaxKind::KT_FUN_KW {
                    let m = self.p.start();
                    let mod_m = self.p.start();
                    self.p.bump(); // suspend
                    mod_m.complete(self.p, SyntaxKind::KT_MODIFIER_LIST);
                    self.p.bump(); // fun
                    self.push_anon_fun(m, false);
                } else if self.p.current_text() == "context"
                    && self.p.nth(1) == SyntaxKind::L_PAREN
                    && declarations::looks_like_context_lambda(self.p)
                {
                    let m = self.p.start();
                    declarations::parse_context_receiver_list(self.p);
                    if self.p.at(SyntaxKind::KT_FUN_KW) {
                        self.p.bump(); // fun
                        self.push_anon_fun(m, false);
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
                self.push_anon_fun(m, true);
            }
            _ => {
                self.last_expr = None;
            }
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
            entry_start: self.p.current_pos(),
            recovered_entry: None,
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
        self.finish_brackets(*state);
    }

    pub(super) fn step_bracket_after_item(&mut self, mut state: Box<BracketState>) {
        if self.last_expr.is_none() {
            self.missing_expr(state.error_kind());
        }
        let more = if state.is_index {
            self.index_list_goes_on(&mut state)
        } else {
            declarations::list_goes_on(
                self.p,
                SyntaxKind::R_BRACKET,
                state.error_kind(),
                // The `->` is that of a lambda whose pattern isn't closed.
                |p| p.at(SyntaxKind::ARROW) || statements::at_unclosed_bracket_end(p),
                |p| expressions::is_expr_start(p.current()),
            )
        };
        if more {
            state.entry_start = self.p.current_pos();
            self.tasks.push(KtTask::BracketAfterItem(state));
            self.tasks.push(KtTask::EnclosedExpr);
        } else {
            self.finish_brackets(*state);
        }
    }

    /// Retain an index after a missing comma when it forms a complete entry
    /// up to the next separator. Otherwise the entire run belongs to the
    /// reported fault and is skipped in bounded pieces.
    fn index_list_goes_on(&mut self, state: &mut BracketState) -> bool {
        let ends = |p: &vlie_syntax::parser::core::Parser| {
            p.at(SyntaxKind::ARROW) || statements::at_unclosed_bracket_end(p)
        };
        let after = if let Some(checkpoint) = state.recovered_entry.take()
            && !matches!(self.p.current(), SyntaxKind::COMMA | SyntaxKind::R_BRACKET)
        {
            self.p.rollback(checkpoint);
            self.last_expr = None;
            INDEX_END.skip_fault(self.p, ends)
        } else {
            INDEX_END.after_entry(self.p, state.entry_start, ends, |p| {
                expressions::is_expr_start(p.current())
            })
        };
        match after {
            AfterElement::Comma => !self.p.at(SyntaxKind::R_BRACKET),
            AfterElement::Element => {
                state.recovered_entry = Some(self.p.checkpoint());
                true
            }
            AfterElement::End => false,
        }
    }

    fn finish_brackets(&mut self, state: BracketState) {
        let BracketState {
            m,
            saved_ctx,
            saved_no_trailing,
            is_index,
            ..
        } = state;
        self.p.context_error_code = saved_ctx;
        if is_index {
            INDEX_END.close(self.p);
        } else {
            self.p
                .kt_expect_in(SyntaxKind::R_BRACKET, DiagnosticKind::KExpectedRBracket);
        }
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
