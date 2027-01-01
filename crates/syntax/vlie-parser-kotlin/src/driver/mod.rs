// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit heap-backed parser stack for the Kotlin grammar (`REQ-9889`).
//!
//! The mutually recursive rules of expressions, statements, blocks, types,
//! annotations and declarations execute in one loop over `Vec<KtTask>` instead
//! of growing the native call stack. Each nesting level stores its
//! [`vlie_runtime::depth::DepthGuard`] on the heap frame so `MAX_DEPTH` still
//! bounds CST depth deterministically and `rowan::GreenNode` drop depth stays
//! bounded on a 2 MiB stack. Parameters, receivers and clauses are native code
//! that starts a driver of its own, on the native budget.

mod decl;
mod decl_members;
mod expr;
mod expr_infix;
mod stmt;
mod task;
mod types;
mod types_fn;

use vlie_diagnostics::DiagnosticKind;
use vlie_syntax_kind::SyntaxKind;

use self::decl::KtDeclTask;
use self::task::{
    BlockState, BracketState, KtTask, LambdaState, TryState, ValueArgListState, WhenEntryState,
    WhenState,
};
use self::types::KtTypeTask;
use crate::declarations::{AnnotationKind, ConsumedModifiers};
use vlie_syntax::parser::core::Parser;
use vlie_syntax::parser::marker::CompletedMarker;

struct KtDriver<'a, 't> {
    pub(super) p: &'a mut Parser<'t>,
    pub(super) tasks: Vec<KtTask>,
    pub(super) last_expr: Option<CompletedMarker>,
    pub(super) last_type: Option<CompletedMarker>,
    pub(super) last_modifiers: ConsumedModifiers,
    pub(super) last_decl_matched: bool,
    pub(super) last_had_content: bool,
    pub(super) last_value_args_complete: bool,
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
            last_value_args_complete: false,
        }
    }

    fn run(&mut self) {
        while let Some(task) = self.tasks.pop() {
            match task {
                KtTask::FullExpr => self.step_full_expr(),
                KtTask::FullExprAfterLhs => self.step_full_expr_after_lhs(),
                KtTask::FinishAssign { m, _depth } => {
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
                        self.missing_expr(DiagnosticKind::KUnexpectedInExpression);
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
                KtTask::AnnotatedPrefixLoop {
                    m,
                    mod_m,
                    start,
                    _depth,
                } => self.step_annotated_prefix_loop(m, mod_m, start, _depth),
                KtTask::FinishPrefixed {
                    m,
                    start,
                    kind,
                    expects_expr,
                    _depth,
                } => {
                    if expects_expr && self.last_expr.is_none() {
                        self.missing_expr(DiagnosticKind::KUnexpectedInPrimaryExpression);
                    }
                    if self.p.current_pos() > start {
                        self.p.refuel();
                    }
                    self.last_expr = Some(m.complete(self.p, kind));
                }
                KtTask::FinishParen {
                    m,
                    saved_no_trailing,
                } => self.step_finish_paren(m, saved_no_trailing),
                KtTask::BracketAfterItem(state) => self.step_bracket_after_item(state),
                KtTask::FinishJump { m, require_expr } => {
                    if require_expr && self.last_expr.is_none() {
                        self.missing_expr(DiagnosticKind::KThrowRequiresExpression);
                    }
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_JUMP_EXPR));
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
                KtTask::PostfixTrailingLambdas { m } => self.step_postfix_trailing_lambdas(m),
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
                KtTask::StringTemplate { m, saved_ctx } => {
                    self.step_string_template(m, saved_ctx);
                }
                KtTask::StringTemplateAfterInterp { m, saved_ctx } => {
                    self.step_string_template_after_interp(m, saved_ctx);
                }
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
                KtTask::IfAfterCond {
                    m,
                    saved_no_trailing,
                } => {
                    let has_body = self.close_condition(saved_no_trailing);
                    self.step_if_after_cond(m, has_body);
                }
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
                KtTask::WhenCondFinish { m, missing } => {
                    if self.last_expr.is_none() {
                        self.missing_expr(missing);
                    }
                    m.complete(self.p, SyntaxKind::KT_WHEN_CONDITION);
                }
                KtTask::WhenGuardFinish { m } => {
                    if self.last_expr.is_none() {
                        self.missing_expr(DiagnosticKind::KUnexpectedInWhenCondition);
                    }
                    m.complete(self.p, SyntaxKind::KT_WHEN_GUARD);
                }
                KtTask::WhenAfterGuard { state, is_else } => {
                    self.step_when_after_guard(state, is_else);
                }
                KtTask::WhenEntryFinish(state) => self.step_when_entry_finish(*state),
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
                KtTask::Body { kind } => self.step_body(kind),
                KtTask::BodyAfterExpr { kind } => {
                    if self.last_expr.is_none() {
                        self.missing_expr(kind);
                    }
                }
                KtTask::WhileStmt => self.step_while_stmt(),
                KtTask::WhileAfterCond {
                    m,
                    saved_no_trailing,
                } => {
                    let has_body = self.close_condition(saved_no_trailing);
                    self.push_while_body(m, has_body);
                }
                KtTask::LoopFinish { m, saved_ctx, kind } => {
                    self.p.context_error_code = saved_ctx;
                    self.last_expr = Some(m.complete(self.p, kind));
                }
                KtTask::DoWhileStmt => self.step_do_while_stmt(),
                KtTask::DoWhileAfterBody { m, saved_ctx } => {
                    self.p.context_error_code = saved_ctx;
                    self.step_do_while_condition(m);
                }
                KtTask::DoWhileFinish {
                    m,
                    saved_no_trailing,
                } => {
                    self.close_condition(saved_no_trailing);
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::KT_DO_WHILE_STMT));
                }
                KtTask::ForStmt => self.step_for_stmt(),
                KtTask::ForAfterIterable {
                    m,
                    saved_no_trailing,
                } => {
                    if self.last_expr.is_none() {
                        self.missing_expr(DiagnosticKind::KUnexpectedInForHeader);
                    }
                    let has_body = self.close_header(saved_no_trailing);
                    self.push_for_body(m, has_body);
                }
                KtTask::CompleteWrapper { m, kind } => {
                    m.complete(self.p, kind);
                }
                KtTask::Type(task) => self.step_type(*task),
                KtTask::Decl(task) => self.step_decl(*task),
                KtTask::RestoreCtx(saved) => self.p.context_error_code = saved,
                KtTask::DropDepth(_depth) => {}
            }
        }
    }
}

// === Entry points ===
//
// Parameters, receivers and clauses call these from native code, so each takes
// a level of the native budget.

/// Run a driver on `task`, or, past the native budget, skip the construct and
/// return `None`.
fn run<T>(p: &mut Parser, task: KtTask, result: impl FnOnce(&KtDriver) -> T) -> Option<T> {
    let _native = p.enter_native(DiagnosticKind::KInternalLimit).ok()?;
    let mut d = KtDriver::new(p);
    d.tasks.push(task);
    d.run();
    Some(result(&d))
}

pub(crate) fn run_parse_expr(p: &mut Parser) -> Option<CompletedMarker> {
    run(p, KtTask::FullExpr, |d| d.last_expr)?
}

pub(crate) fn run_parse_required_expr(p: &mut Parser) -> Option<CompletedMarker> {
    run(p, KtTask::RequiredExpr, |d| d.last_expr)?
}

pub(crate) fn run_parse_block(p: &mut Parser) {
    run(p, KtTask::Block, |_| ());
}

pub(crate) fn run_parse_statements(p: &mut Parser) -> bool {
    let task = KtTask::Statements { had_content: false };
    run(p, task, |d| d.last_had_content).unwrap_or(true)
}

/// Parse a type, or, past the native budget, return the `ERROR` node of the
/// construct it skipped.
fn run_type(p: &mut Parser, task: KtTypeTask) -> Option<CompletedMarker> {
    let _native = match p.enter_native(DiagnosticKind::KInternalLimit) {
        Ok(level) => level,
        Err(skipped) => return Some(skipped),
    };
    let mut d = KtDriver::new(p);
    d.push_type(task);
    d.run();
    d.last_type
}

pub(crate) fn run_parse_type(
    p: &mut Parser,
    missing: Option<DiagnosticKind>,
) -> Option<CompletedMarker> {
    run_type(p, KtTypeTask::ParseType { missing })
}

pub(crate) fn run_parse_type_arg_list(p: &mut Parser) -> CompletedMarker {
    run_type(p, KtTypeTask::TypeArgList)
        .expect("invariant: TypeArgList always completes KT_TYPE_ARG_LIST")
}

pub(crate) fn run_parse_paren_type(p: &mut Parser) -> CompletedMarker {
    run_type(p, KtTypeTask::ParenType).expect("invariant: ParenType always completes KT_PAREN_TYPE")
}

pub(crate) fn run_parse_annotation(p: &mut Parser) {
    let task = KtDeclTask::Annotation(AnnotationKind::Declaration);
    run(p, KtTask::Decl(Box::new(task)), |_| ());
}

pub(crate) fn run_parse_modifiers(p: &mut Parser) -> ConsumedModifiers {
    let task = KtTask::Decl(Box::new(KtDeclTask::Modifiers));
    run(p, task, |d| d.last_modifiers).unwrap_or_default()
}

/// Parse a file or member declaration, and return whether one was found. A
/// block with no declaration and what the native budget cuts off count as one.
pub(crate) fn run_parse_top_level_or_member_declaration(p: &mut Parser) -> bool {
    let task = KtTask::Decl(Box::new(KtDeclTask::DeclarationOnly));
    run(p, task, |d| d.last_decl_matched).unwrap_or(true)
}
