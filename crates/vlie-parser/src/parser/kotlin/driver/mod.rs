// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit heap-backed parser stack for Kotlin expressions, statements, and
//! blocks (`REQ-9889`).
//!
//! All mutually recursive Kotlin expression, block, statement, control-flow,
//! lambda, `when`, `try`, call-argument, index, collection-literal, and
//! string-template rules execute in one loop over `Vec<KtTask>` instead of
//! growing the native call stack. Each nesting level stores its
//! [`vlie_common::depth::DepthGuard`] on the heap frame so `MAX_DEPTH` still
//! bounds CST depth deterministically and `rowan::GreenNode` drop depth stays
//! bounded on a 2 MiB stack.

mod decl;
mod decl_members;
mod expr;
mod expr_infix;
mod stmt;
mod task;
mod types;
mod types_fn;

use vlie_common::SyntaxKind;

use self::decl::KtDeclTask;
use self::task::{
    BlockState, CollectionState, IfState, IndexState, KtTask, LambdaState, TryState,
    ValueArgListState, WhenEntryState, WhenState,
};
use self::types::KtTypeTask;
use crate::parser::core::Parser;
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::kotlin::declarations::ConsumedModifiers;
use crate::parser::marker::CompletedMarker;

struct KtDriver<'a, 't> {
    pub(super) p: &'a mut Parser<'t>,
    pub(super) tasks: Vec<KtTask>,
    pub(super) last_expr: Option<CompletedMarker>,
    pub(super) last_type: Option<CompletedMarker>,
    pub(super) last_modifiers: ConsumedModifiers,
    pub(super) last_decl_matched: bool,
    pub(super) last_had_content: bool,
}

impl<'a, 't> KtDriver<'a, 't> {
    fn new(p: &'a mut Parser<'t>) -> Self {
        Self {
            p,
            tasks: Vec::with_capacity(16),
            last_expr: None,
            last_type: None,
            last_modifiers: ConsumedModifiers::default(),
            last_decl_matched: false,
            last_had_content: false,
        }
    }

    fn run(&mut self) {
        while let Some(task) = self.tasks.pop() {
            match task {
                KtTask::FullExpr => self.step_full_expr(),
                KtTask::FullExprAfterLhs => self.step_full_expr_after_lhs(),
                KtTask::FinishAssign { m } => {
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_ASSIGNMENT_STMT));
                }
                KtTask::RequiredExpr => {
                    let saved_ctx = self.p.context_error_code;
                    self.tasks.push(KtTask::FinishRequiredExpr { saved_ctx });
                    self.tasks.push(KtTask::FullExpr);
                }
                KtTask::FinishRequiredExpr { saved_ctx } => {
                    if self.last_expr.is_none() {
                        self.p.context_error_code = saved_ctx;
                        let em = self.p.start();
                        self.p.error_diagnostic_expecting(
                            DiagnosticKind::KUnexpectedInExpression,
                            super::expressions::EXPR_START_TOKENS,
                        );
                        em.complete(self.p, SyntaxKind::ERROR);
                    }
                }
                KtTask::EnclosedExpr => {
                    if super::statements::at_declaration_after_unclosed_list(self.p) {
                        self.last_expr = None;
                    } else {
                        self.tasks.push(KtTask::FullExpr);
                    }
                }
                KtTask::Expr { min_bp } => self.step_expr(min_bp),
                KtTask::ExprAfterPrefix {
                    start,
                    min_bp,
                    _depth,
                } => self.step_expr_after_prefix(start, min_bp, _depth),
                KtTask::Prefix => self.step_prefix(),
                KtTask::Primary => self.step_primary(),
                KtTask::FinishUnary { m, kind } => self.step_finish_unary(m, kind),
                KtTask::FinishLabeled { m, start } => {
                    if self.p.current_pos() > start {
                        self.p.refuel();
                    }
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_LABELED_EXPR));
                }
                KtTask::AnnotatedPrefixLoop { m, mod_m, start } => {
                    self.step_annotated_prefix_loop(m, mod_m, start);
                }
                KtTask::FinishAnnotated {
                    m,
                    start,
                    check_found,
                } => {
                    if check_found && self.last_expr.is_none() {
                        let em = self.p.start();
                        self.p
                            .error_diagnostic(DiagnosticKind::KUnexpectedInPrimaryExpression);
                        em.complete(self.p, SyntaxKind::ERROR);
                    }
                    if self.p.current_pos() > start {
                        self.p.refuel();
                    }
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_ANNOTATED_EXPR));
                }
                KtTask::FinishParen {
                    m,
                    saved_no_trailing,
                } => self.step_finish_paren(m, saved_no_trailing),
                KtTask::CollectionItem(state) => self.step_collection_item(state),
                KtTask::CollectionAfterItem(state) => self.step_collection_after_item(state),
                KtTask::FinishJump { m, require_expr } => {
                    if require_expr && self.last_expr.is_none() {
                        let em = self.p.start();
                        self.p
                            .error_diagnostic(DiagnosticKind::KThrowRequiresExpression);
                        em.complete(self.p, SyntaxKind::ERROR);
                    }
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_JUMP_EXPR));
                }
                KtTask::FinishAnonFun { m, kind } => {
                    self.last_expr = Some(m.complete(self.p, kind));
                }
                KtTask::CompleteExpr { m, kind } => {
                    self.last_expr = Some(m.complete(self.p, kind));
                }
                KtTask::PostfixOnly => {
                    if let Some(lhs) = self.last_expr {
                        self.tasks.push(KtTask::PostfixLoop { lhs });
                    }
                }
                KtTask::PostfixLoop { lhs } => self.step_postfix_loop(lhs),
                KtTask::PostfixDotFinish { m, is_safe } => {
                    self.step_postfix_dot_finish(m, is_safe);
                }
                KtTask::PostfixDotCallFinish { m_outer } => {
                    let lhs = m_outer.complete(self.p, SyntaxKind::KT_CALL_EXPR);
                    self.tasks.push(KtTask::PostfixLoop { lhs });
                }
                KtTask::PostfixAfterCallArgs { m } => self.step_postfix_after_call_args(m),
                KtTask::PostfixTrailingLambdas { m, first_done } => {
                    self.step_postfix_trailing_lambdas(m, first_done);
                }
                KtTask::IndexItem(state) => self.step_index_item(state),
                KtTask::IndexAfterItem(state) => self.step_index_after_item(state),
                KtTask::InfixLoop {
                    start,
                    min_bp,
                    _depth,
                } => self.step_infix_loop(start, min_bp, _depth),
                KtTask::InfixAfterRhs {
                    m,
                    start,
                    min_bp,
                    node_kind,
                    err_kind,
                    _depth,
                } => self.step_infix_after_rhs(m, start, min_bp, node_kind, err_kind, _depth),
                KtTask::ValueArgList => self.step_value_arg_list(),
                KtTask::ValueArgLoop(state) => self.step_value_arg_loop(state),
                KtTask::ValueArgFinish { m } => self.step_value_arg_finish(m),
                KtTask::StringTemplate {
                    m,
                    saved_ctx,
                    inner_saved_ctx,
                } => self.step_string_template(m, saved_ctx, inner_saved_ctx),
                KtTask::StringTemplateAfterInterp {
                    m,
                    saved_ctx,
                    inner_saved_ctx,
                } => self.step_string_template_after_interp(m, saved_ctx, inner_saved_ctx),
                KtTask::Lambda => self.step_lambda(),
                KtTask::FinishLambda(state) => self.step_finish_lambda(*state),
                KtTask::FinishTrailingLabeledLambda { m } => {
                    m.complete(self.p, SyntaxKind::KT_LABELED_EXPR);
                }
                KtTask::FinishAnnotatedTrailingLambda { m, saved_ctx } => {
                    m.complete(self.p, SyntaxKind::KT_ANNOTATED_EXPR);
                    self.p.context_error_code = saved_ctx;
                }
                KtTask::IfExpr => self.step_if_expr(),
                KtTask::IfAfterCond(state) => self.step_if_after_cond(*state),
                KtTask::IfAfterThen { m, saved_ctx } => self.step_if_after_then(m, saved_ctx),
                KtTask::IfFinish { m, saved_ctx } => {
                    self.p.context_error_code = saved_ctx;
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_IF_EXPR));
                }
                KtTask::WhenExpr => self.step_when_expr(),
                KtTask::WhenAfterSubject {
                    m,
                    subj,
                    saved_no_trailing,
                } => self.step_when_after_subject(m, subj, saved_no_trailing),
                KtTask::WhenEntryLoop(state) => self.step_when_entry_loop(state),
                KtTask::WhenEntryCondLoop(state) => self.step_when_entry_cond_loop(state),
                KtTask::WhenCondFinish { m } => {
                    if self.last_expr.is_none() {
                        let em = self.p.start();
                        self.p
                            .error_diagnostic(DiagnosticKind::KUnexpectedInWhenCondition);
                        em.complete(self.p, SyntaxKind::ERROR);
                    }
                    m.complete(self.p, SyntaxKind::KT_WHEN_CONDITION);
                }
                KtTask::WhenGuardFinish { m } => {
                    m.complete(self.p, SyntaxKind::KT_WHEN_GUARD);
                }
                KtTask::WhenAfterGuard { state, is_else } => {
                    self.step_when_after_guard(state, is_else);
                }
                KtTask::WhenEntryFinish(state) => self.step_when_entry_finish(*state),
                KtTask::WhenEntryBody => self.step_when_entry_body(),
                KtTask::WhenEntryBodyAfterExpr => {
                    if self.last_expr.is_none() && self.p.current() != SyntaxKind::EOF {
                        let em = self.p.start();
                        em.complete(self.p, SyntaxKind::ERROR);
                    }
                }
                KtTask::TryExpr => self.step_try_expr(),
                KtTask::TryAfterBody { state, saved_ctx } => {
                    self.p.context_error_code = saved_ctx;
                    self.tasks.push(KtTask::TryClauses(state));
                }
                KtTask::TryClauses(state) => self.step_try_clauses(state),
                KtTask::TryCatchFinish { m, saved_ctx } => {
                    self.p.context_error_code = saved_ctx;
                    m.complete(self.p, SyntaxKind::KT_CATCH_CLAUSE);
                }
                KtTask::TryFinallyFinish { m } => {
                    m.complete(self.p, SyntaxKind::KT_FINALLY_CLAUSE);
                }
                KtTask::Block => self.step_block(),
                KtTask::FinishBlock(state) => self.step_finish_block(*state),
                KtTask::Statements { had_content } => self.step_statements(had_content),
                KtTask::StatementsAfterStmt => {
                    super::statements::recover_missing_separator(self.p);
                    self.tasks.push(KtTask::Statements { had_content: true });
                }
                KtTask::Stmt => self.step_stmt(),
                KtTask::ControlBody => self.step_control_body(),
                KtTask::ControlStructureBody => self.step_control_structure_body(),
                KtTask::WhileStmt => self.step_while_stmt(),
                KtTask::WhileAfterCond { m, saved_ctx } => {
                    self.step_while_after_cond(m, saved_ctx);
                }
                KtTask::WhileFinish {
                    m,
                    saved_ctx,
                    body_saved,
                } => {
                    self.p.context_error_code = body_saved;
                    let cm = m.complete(self.p, SyntaxKind::KT_WHILE_STMT);
                    self.p.context_error_code = saved_ctx;
                    self.last_expr = Some(cm);
                }
                KtTask::DoWhileStmt => self.step_do_while_stmt(),
                KtTask::DoWhileAfterBody {
                    m,
                    saved_ctx,
                    body_saved,
                } => self.step_do_while_after_body(m, saved_ctx, body_saved),
                KtTask::DoWhileFinish { m, saved_ctx } => {
                    self.p
                        .kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
                    let cm = m.complete(self.p, SyntaxKind::KT_DO_WHILE_STMT);
                    self.p.context_error_code = saved_ctx;
                    self.last_expr = Some(cm);
                }
                KtTask::ForStmt => self.step_for_stmt(),
                KtTask::ForAfterIterable { m, saved_ctx } => {
                    self.step_for_after_iterable(m, saved_ctx);
                }
                KtTask::ForFinish {
                    m,
                    saved_ctx,
                    body_saved,
                } => {
                    self.p.context_error_code = body_saved;
                    let cm = m.complete(self.p, SyntaxKind::KT_FOR_STMT);
                    self.p.context_error_code = saved_ctx;
                    self.last_expr = Some(cm);
                }
                KtTask::Type(task) => self.step_type(*task),
                KtTask::Decl(task) => self.step_decl(*task),
                KtTask::CompleteWrapper { m, kind } => {
                    m.complete(self.p, kind);
                }
                KtTask::RestoreCtx(saved) => {
                    self.p.context_error_code = saved;
                }
                KtTask::DropDepth(_depth) => {}
            }
        }
    }
}

// === Entry points ===

pub(crate) fn run_parse_expr(p: &mut Parser) -> Option<CompletedMarker> {
    let mut d = KtDriver::new(p);
    d.tasks.push(KtTask::FullExpr);
    d.run();
    d.last_expr
}

pub(crate) fn run_parse_required_expr(p: &mut Parser) -> Option<CompletedMarker> {
    let mut d = KtDriver::new(p);
    d.tasks.push(KtTask::RequiredExpr);
    d.run();
    d.last_expr
}

pub(crate) fn run_parse_block(p: &mut Parser) {
    let mut d = KtDriver::new(p);
    d.tasks.push(KtTask::Block);
    d.run();
}

pub(crate) fn run_parse_statements(p: &mut Parser) -> bool {
    let mut d = KtDriver::new(p);
    d.tasks.push(KtTask::Statements { had_content: false });
    d.run();
    d.last_had_content
}

pub(crate) fn run_parse_value_arg_list(p: &mut Parser) {
    let mut d = KtDriver::new(p);
    d.tasks.push(KtTask::ValueArgList);
    d.run();
}

pub(crate) fn run_parse_type(p: &mut Parser, expect: bool) -> Option<CompletedMarker> {
    let mut d = KtDriver::new(p);
    d.push_type(KtTypeTask::ParseType { expect });
    d.run();
    d.last_type
}

pub(crate) fn run_parse_type_arg_list(p: &mut Parser) -> CompletedMarker {
    let mut d = KtDriver::new(p);
    d.push_type(KtTypeTask::TypeArgList);
    d.run();
    d.last_type
        .expect("invariant: TypeArgList always completes KT_TYPE_ARG_LIST")
}

pub(crate) fn run_parse_paren_type(p: &mut Parser) -> CompletedMarker {
    let mut d = KtDriver::new(p);
    d.push_type(KtTypeTask::ParenType);
    d.run();
    d.last_type
        .expect("invariant: ParenType always completes KT_PAREN_TYPE")
}

pub(crate) fn run_parse_annotation(p: &mut Parser) {
    let mut d = KtDriver::new(p);
    d.push_decl(KtDeclTask::Annotation);
    d.run();
}

pub(crate) fn run_parse_modifiers(p: &mut Parser) -> ConsumedModifiers {
    let mut d = KtDriver::new(p);
    d.push_decl(KtDeclTask::Modifiers);
    d.run();
    d.last_modifiers
}

pub(crate) fn run_parse_declaration(p: &mut Parser) -> bool {
    let mut d = KtDriver::new(p);
    d.push_decl(KtDeclTask::Declaration);
    d.run();
    d.last_decl_matched
}

pub(crate) fn run_parse_class_body(p: &mut Parser, is_enum: bool) {
    let mut d = KtDriver::new(p);
    d.push_decl(KtDeclTask::ClassBody { is_enum });
    d.run();
}
