// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit heap-backed parser stack for Java expressions, statements, and
//! blocks (`REQ-9889`).
//!
//! All mutually recursive Java expression, statement, block, loop, `if`,
//! `switch`, `try`, lambda, array-initializer, and call-argument rules run in
//! one loop over `Vec<JavaTask>`. Each expression, statement, and array
//! initializer stores its [`vlie_common::depth::DepthGuard`] on the heap frame
//! so `MAX_DEPTH` bounds CST depth deterministically on a 2 MiB stack.

mod annotation;
mod decl;
mod decl_types;
mod expr;
mod expr_infix;
mod pattern;
mod stmt;
mod stmt_rest;
mod task;
mod types;

use vlie_common::SyntaxKind;

use self::annotation::AnnTask;
use self::decl::JavaDeclTask;
use self::pattern::PatternShape;
use self::task::{
    ArgListState, ArrayInitState, ExprStmtState, ForState, JavaTask, LocalVarState, NewArrayState,
    TernaryState, TryState,
};
use self::types::JavaTypeTask;
use crate::parser::core::Parser;
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::java::declarations::BodyOwner;
use crate::parser::java::{expressions, recovery};
use crate::parser::marker::CompletedMarker;

struct JavaDriver<'a, 't> {
    pub(super) p: &'a mut Parser<'t>,
    pub(super) tasks: Vec<JavaTask>,
    pub(super) last_expr: Option<CompletedMarker>,
    pub(super) last_type: Option<CompletedMarker>,
    pub(super) last_modifiers: Option<CompletedMarker>,
    pub(super) last_pattern: Option<(CompletedMarker, bool, PatternShape)>,
}

impl<'a, 't> JavaDriver<'a, 't> {
    fn new(p: &'a mut Parser<'t>) -> Self {
        Self {
            p,
            tasks: Vec::with_capacity(16),
            last_expr: None,
            last_type: None,
            last_modifiers: None,
            last_pattern: None,
        }
    }

    fn run(&mut self) {
        while let Some(task) = self.tasks.pop() {
            match task {
                JavaTask::Expr { min_bp } => self.step_expr(min_bp),
                JavaTask::ExprAfterPrefix {
                    start,
                    min_bp,
                    _depth,
                } => {
                    if self.last_expr.is_some() {
                        self.step_postfix_infix_loop(start, min_bp, _depth);
                    }
                }
                JavaTask::PostfixInfixLoop {
                    start,
                    min_bp,
                    _depth,
                } => {
                    self.step_postfix_infix_loop(start, min_bp, _depth);
                }
                JavaTask::TernaryBadThenAnn {
                    em,
                    err_start,
                    lhs,
                    state,
                } => {
                    self.p.error_before_current(
                        DiagnosticKind::JUnexpectedInTernaryExpression,
                        err_start,
                    );
                    em.complete(self.p, SyntaxKind::ERROR);
                    self.last_expr = Some(lhs);
                    self.tasks.push(JavaTask::TernaryAfterThen(state));
                }
                JavaTask::TernaryBadElseAnn {
                    em,
                    err_start,
                    state,
                } => {
                    self.p.error_before_current(
                        DiagnosticKind::JUnexpectedInTernaryExpression,
                        err_start,
                    );
                    em.complete(self.p, SyntaxKind::ERROR);
                    let cm = state.m.complete(self.p, SyntaxKind::TERNARY_EXPR);
                    self.last_expr = Some(cm);
                    self.tasks.push(JavaTask::PostfixInfixLoop {
                        start: state.start,
                        min_bp: state.min_bp,
                        _depth: state._depth,
                    });
                }
                JavaTask::CompleteAndResumeLoop {
                    m,
                    kind,
                    start,
                    min_bp,
                    _depth,
                } => {
                    self.last_expr = Some(m.complete(self.p, kind));
                    self.step_postfix_infix_loop(start, min_bp, _depth);
                }
                JavaTask::AfterDotFieldCall {
                    m,
                    start,
                    min_bp,
                    _depth,
                } => {
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::CALL_EXPR));
                    self.step_postfix_infix_loop(start, min_bp, _depth);
                }
                JavaTask::AfterArrayIndex {
                    m,
                    start,
                    min_bp,
                    _depth,
                } => {
                    self.p.expect_diagnostic(
                        SyntaxKind::R_BRACKET,
                        DiagnosticKind::JExpectedRBracket,
                    );
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::ARRAY_ACCESS_EXPR));
                    self.step_postfix_infix_loop(start, min_bp, _depth);
                }
                JavaTask::AfterNewAfterDot {
                    m,
                    start,
                    min_bp,
                    _depth,
                } => {
                    if self.p.at(SyntaxKind::L_BRACE) {
                        self.tasks.push(JavaTask::AfterNewAfterDotBody {
                            m,
                            start,
                            min_bp,
                            _depth,
                        });
                        self.push_decl(JavaDeclTask::ClassBody {
                            owner: BodyOwner::Other,
                            reset_guard: true,
                        });
                    } else {
                        self.last_expr = Some(m.complete(self.p, SyntaxKind::NEW_EXPR));
                        self.tasks.push(JavaTask::PostfixInfixLoop {
                            start,
                            min_bp,
                            _depth,
                        });
                    }
                }
                JavaTask::AfterNewAfterDotBody {
                    m,
                    start,
                    min_bp,
                    _depth,
                } => {
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::NEW_EXPR));
                    self.tasks.push(JavaTask::PostfixInfixLoop {
                        start,
                        min_bp,
                        _depth,
                    });
                }
                JavaTask::TernaryAfterThen(state) => self.step_ternary_after_then(state),
                JavaTask::TernaryAfterElse(state) => {
                    if self.last_expr.is_none() && !self.p.at_end() {
                        expressions::missing_expr(
                            self.p,
                            DiagnosticKind::JUnexpectedInTernaryExpression,
                        );
                    }
                    let cm = state.m.complete(self.p, SyntaxKind::TERNARY_EXPR);
                    self.last_expr = Some(cm);
                    self.step_postfix_infix_loop(state.start, state.min_bp, state._depth);
                }
                JavaTask::Operand { min_bp } => {
                    self.tasks.push(JavaTask::AfterOperand);
                    self.tasks.push(JavaTask::Expr { min_bp });
                }
                JavaTask::AfterOperand => self.step_after_operand(),
                JavaTask::VarInit => self.step_var_init(),
                JavaTask::AfterVarInitExpr => self.step_after_var_init_expr(),
                JavaTask::CompleteStrayOp { m } => {
                    m.complete(self.p, SyntaxKind::ERROR);
                }
                JavaTask::FinishUnary { m } => {
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::UNARY_EXPR));
                }
                JavaTask::FinishParen { m, recovered_inner } => {
                    if self.last_expr.is_none() && !recovered_inner && !self.p.at_end() {
                        expressions::missing_expr(
                            self.p,
                            DiagnosticKind::JUnexpectedInPrimaryExpression,
                        );
                    }
                    self.p
                        .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::PAREN_EXPR));
                }
                JavaTask::FinishCast { m } => {
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::CAST_EXPR));
                }
                JavaTask::FinishLambda { m, saved_guard } => {
                    self.p.swap_no_inferred_lambda(saved_guard);
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::LAMBDA_EXPR));
                }
                JavaTask::FinishParamTypeRecovery { error_m } => {
                    self.p.eat(SyntaxKind::R_BRACKET);
                    let qualifier = error_m.complete(self.p, SyntaxKind::ERROR);
                    let receiver = qualifier.precede(self.p);
                    self.last_expr = Some(receiver.complete(self.p, SyntaxKind::NAME_EXPR));
                }
                JavaTask::FinishNewExpr { m } => {
                    if self.p.at(SyntaxKind::L_BRACE) {
                        self.tasks.push(JavaTask::CompleteExpr {
                            m,
                            kind: SyntaxKind::NEW_EXPR,
                        });
                        self.push_decl(JavaDeclTask::ClassBody {
                            owner: BodyOwner::Other,
                            reset_guard: true,
                        });
                    } else {
                        self.last_expr = Some(m.complete(self.p, SyntaxKind::NEW_EXPR));
                    }
                }
                JavaTask::AfterNewBaseType { m, is_primitive } => {
                    self.step_after_new_base_type(m, is_primitive);
                }
                JavaTask::ParenAfterBadAnn { em, start } => {
                    self.p.error_before_current(
                        DiagnosticKind::JUnexpectedInPrimaryExpression,
                        start,
                    );
                    em.complete(self.p, SyntaxKind::ERROR);
                }
                JavaTask::ArgListAfterBadAnn { em, start, state } => {
                    self.p.error_before_current(
                        DiagnosticKind::JUnexpectedInPrimaryExpression,
                        start,
                    );
                    em.complete(self.p, SyntaxKind::ERROR);
                    self.finish_arg_list(*state);
                }
                JavaTask::AfterInstanceof {
                    m,
                    start,
                    min_bp,
                    _depth,
                } => {
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::INSTANCEOF_EXPR));
                    self.tasks.push(JavaTask::PostfixInfixLoop {
                        start,
                        min_bp,
                        _depth,
                    });
                }
                JavaTask::SwitchExprAfterCaseLabels { m } => {
                    self.step_switch_expr_after_case_labels(m);
                }
                JavaTask::SwitchStmtAfterCaseLabels { m } => {
                    self.step_switch_stmt_after_case_labels(m);
                }
                JavaTask::SwitchStmtBadAnn { em } => {
                    em.complete(self.p, SyntaxKind::ERROR);
                }
                JavaTask::OrphanedSwitchGroups { err_m } => {
                    self.step_orphaned_switch_groups(err_m);
                }
                JavaTask::OrphanedSwitchAfterGuard { saved_guard } => {
                    self.p.swap_no_inferred_lambda(saved_guard);
                    if !self.p.eat(SyntaxKind::COLON) {
                        self.p.eat(SyntaxKind::ARROW);
                    }
                }
                JavaTask::OrphanedClauseAfterLabels { m } => {
                    self.step_orphaned_clause_after_labels(m);
                }
                JavaTask::BodyStmtAfterBadAnn { em, start, diag } => {
                    self.p.error_before_current(diag, start);
                    em.complete(self.p, SyntaxKind::ERROR);
                }
                JavaTask::LocalVarAfterMods { m, expect_semi } => {
                    self.step_local_var_after_mods(m, expect_semi);
                }
                JavaTask::LocalVarAfterType { m, expect_semi } => {
                    self.step_local_var_after_type(m, expect_semi);
                }
                JavaTask::ResourceVarAfterMods { m } => {
                    self.step_resource_var_after_mods(m);
                }
                JavaTask::ResourceVarAfterType { m } => {
                    self.step_resource_var_after_type(m);
                }
                JavaTask::Annotation(task) => self.step_ann(*task),
                JavaTask::Type(task) => self.step_type(*task),
                JavaTask::Pattern(task) => self.step_pat(*task),
                JavaTask::Decl(task) => self.step_decl(*task),
                JavaTask::NewArrayDims(state) => self.step_new_array_dims(state),
                JavaTask::NewArrayAfterDim(state) => {
                    self.p.expect_diagnostic(
                        SyntaxKind::R_BRACKET,
                        DiagnosticKind::JExpectedRBracket,
                    );
                    self.step_new_array_dims(state);
                }
                JavaTask::NewArrayFinish(state) => {
                    self.last_expr = Some(state.m.complete(self.p, SyntaxKind::NEW_ARRAY_EXPR));
                }
                JavaTask::ArrayInit => self.step_array_init(),
                JavaTask::ArrayInitLoop(state) => self.step_array_init_loop(state),
                JavaTask::ArgList => self.step_arg_list(),
                JavaTask::ArgListLoop(state) => self.step_arg_list_loop(state),
                JavaTask::SwitchExpr => self.step_switch_expr(),
                JavaTask::SwitchExprAfterSelector { m } => {
                    self.step_switch_expr_after_selector(m);
                }
                JavaTask::SwitchExprBodyLoop {
                    switch_m,
                    body_m,
                    saved_guard,
                } => self.step_switch_expr_body_loop(switch_m, body_m, saved_guard),
                JavaTask::SwitchExprCaseAfterGuard { m, saved_guard } => {
                    self.step_switch_expr_case_after_guard(m, saved_guard);
                }
                JavaTask::SwitchExprRuleAfterExpr { m } => {
                    self.p.eat(SyntaxKind::SEMICOLON);
                    m.complete(self.p, SyntaxKind::SWITCH_RULE);
                }
                JavaTask::SwitchExprColonStmts { m } => {
                    self.step_switch_expr_colon_stmts(m);
                }
                JavaTask::Block { recovering } => self.step_block(recovering),
                JavaTask::BlockLoop { m, recovering } => self.step_block_loop(m, recovering),
                JavaTask::BlockAfterStmt { m, recovering } => {
                    recovery::resync_after_fault(self.p, recovery::ResyncStops::STATEMENTS);
                    self.step_block_loop(m, recovering);
                }
                JavaTask::Stmt => self.step_stmt(),
                JavaTask::BodyStmt { diag } => self.step_body_stmt(diag),
                JavaTask::IfStmt => self.step_if_stmt(),
                JavaTask::IfAfterCond { m } => self.step_if_after_cond(m),
                JavaTask::IfAfterThen { m } => self.step_if_after_then(m),
                JavaTask::WhileStmt => self.step_while_stmt(),
                JavaTask::WhileAfterCond { m } => self.step_while_after_cond(m),
                JavaTask::DoWhileStmt => self.step_do_while_stmt(),
                JavaTask::DoWhileAfterBody { m } => self.step_do_while_after_body(m),
                JavaTask::DoWhileFinish { m } => {
                    self.p
                        .expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
                    self.p.expect_diagnostic(
                        SyntaxKind::SEMICOLON,
                        DiagnosticKind::JExpectedSemicolon,
                    );
                    m.complete(self.p, SyntaxKind::DO_WHILE_STMT);
                }
                JavaTask::ForStmt => self.step_for_stmt(),
                JavaTask::ForEachAfterIterable { m } => self.step_for_each_after_iterable(m),
                JavaTask::ForInitExprLoop(state) => self.step_for_init_expr_loop(state),
                JavaTask::ForCond(state) => self.step_for_cond(state),
                JavaTask::ForAfterCond(state) => self.step_for_after_cond(state),
                JavaTask::ForUpdateLoop { state, first } => {
                    self.step_for_update_loop(state, first);
                }
                JavaTask::SwitchStmt => self.step_switch_stmt(),
                JavaTask::SwitchStmtAfterSelector { m } => {
                    self.step_switch_stmt_after_selector(m);
                }
                JavaTask::SwitchStmtBodyLoop { switch_m, body_m } => {
                    self.step_switch_stmt_body_loop(switch_m, body_m);
                }
                JavaTask::SwitchStmtCaseAfterGuard { m, saved_guard } => {
                    self.step_switch_stmt_case_after_guard(m, saved_guard);
                }
                JavaTask::SwitchStmtRuleAfterExpr { m } => {
                    self.p.eat(SyntaxKind::SEMICOLON);
                    m.complete(self.p, SyntaxKind::SWITCH_RULE);
                }
                JavaTask::SwitchStmtColonStmts { m } => {
                    self.step_switch_stmt_colon_stmts(m);
                }
                JavaTask::TryStmt => self.step_try_stmt(),
                JavaTask::TryResourceLoop {
                    list_m,
                    try_state,
                    first,
                } => self.step_try_resource_loop(list_m, try_state, first),
                JavaTask::TryBodyLoop { block_m, try_state } => {
                    self.step_try_body_loop(block_m, try_state);
                }
                JavaTask::TryClauses(state) => self.step_try_clauses(state),
                JavaTask::ReturnStmt => self.step_return_stmt(),
                JavaTask::ThrowStmt => self.step_throw_stmt(),
                JavaTask::AssertStmt => self.step_assert_stmt(),
                JavaTask::AssertAfterCond { m } => self.step_assert_after_cond(m),
                JavaTask::SyncStmt => self.step_sync_stmt(),
                JavaTask::SyncAfterExpr { m } => self.step_sync_after_expr(m),
                JavaTask::LabeledStmt => self.step_labeled_stmt(),
                JavaTask::YieldStmt => self.step_yield_stmt(),
                JavaTask::YieldFinish { m } => {
                    if self.last_expr.is_none() {
                        let em = self.p.start();
                        self.p.error_diagnostic(DiagnosticKind::JYieldMissingValue);
                        em.complete(self.p, SyntaxKind::ERROR);
                    }
                    self.p.expect_diagnostic(
                        SyntaxKind::SEMICOLON,
                        DiagnosticKind::JExpectedSemicolon,
                    );
                    m.complete(self.p, SyntaxKind::YIELD_STMT);
                }
                JavaTask::ExprStmt => self.step_expr_stmt(),
                JavaTask::ExprStmtFinish(state) => self.step_expr_stmt_finish(*state),
                JavaTask::LocalVarDecl { expect_semi } => self.step_local_var_decl(expect_semi),
                JavaTask::LocalVarNextDeclarator {
                    decl_m,
                    decl_start,
                    state,
                } => self.step_local_var_next_declarator(decl_m, decl_start, state),
                JavaTask::ResourceVarFinish {
                    m,
                    decl_m,
                    decl_start,
                } => {
                    decl_m.complete_unless_empty(self.p, decl_start, SyntaxKind::DECLARATOR);
                    m.complete(self.p, SyntaxKind::LOCAL_VAR_DECL);
                }
                JavaTask::CompleteStmt {
                    m,
                    kind,
                    expect_semi,
                } => {
                    if expect_semi {
                        self.p.expect_diagnostic(
                            SyntaxKind::SEMICOLON,
                            DiagnosticKind::JExpectedSemicolon,
                        );
                    }
                    m.complete(self.p, kind);
                }
                JavaTask::CompleteExpr { m, kind } => {
                    self.last_expr = Some(m.complete(self.p, kind));
                }
                JavaTask::CompleteNode { m, kind } => {
                    m.complete(self.p, kind);
                }
                JavaTask::DropDepth(_depth) => {}
            }
        }
    }
}

// === Entry points ===

pub(crate) fn run_expr_bp(p: &mut Parser, min_bp: u8) -> Option<CompletedMarker> {
    let mut d = JavaDriver::new(p);
    d.tasks.push(JavaTask::Expr { min_bp });
    d.run();
    d.last_expr
}

pub(crate) fn run_block(p: &mut Parser, recovering: bool) -> CompletedMarker {
    let mut d = JavaDriver::new(p);
    d.tasks.push(JavaTask::Block { recovering });
    d.run();
    d.last_expr
        .expect("invariant: Block always completes a BLOCK marker")
}

pub(crate) fn run_parse_type(p: &mut Parser, with_dims: bool) -> Option<CompletedMarker> {
    let mut d = JavaDriver::new(p);
    d.push_type(JavaTypeTask::ParseType { with_dims });
    d.run();
    d.last_type
}

pub(crate) fn run_parse_class_type(p: &mut Parser) -> CompletedMarker {
    let mut d = JavaDriver::new(p);
    let m = d.p.start();
    d.push_type(JavaTypeTask::ClassType { m });
    d.run();
    d.last_type
        .expect("invariant: ClassType always produces a CompletedMarker")
}

pub(crate) fn run_parse_type_arg_list(p: &mut Parser) {
    let mut d = JavaDriver::new(p);
    d.push_type(JavaTypeTask::TypeArgList);
    d.run();
}

pub(crate) fn run_annotation(p: &mut Parser) {
    let mut d = JavaDriver::new(p);
    d.push_ann(AnnTask::ParseAnnotation);
    d.run();
}

pub(crate) fn run_modifiers(p: &mut Parser) -> CompletedMarker {
    let mut d = JavaDriver::new(p);
    d.push_ann(AnnTask::Modifiers);
    d.run();
    d.last_modifiers
        .expect("invariant: Modifiers always produces MODIFIER_LIST")
}

pub(crate) fn run_type_declaration(p: &mut Parser) {
    let mut d = JavaDriver::new(p);
    d.push_decl(JavaDeclTask::TypeDecl);
    d.run();
}

pub(crate) fn run_class_body(p: &mut Parser, owner: BodyOwner, reset_guard: bool) {
    let mut d = JavaDriver::new(p);
    d.push_decl(JavaDeclTask::ClassBody { owner, reset_guard });
    d.run();
}

pub(crate) fn run_class_member(p: &mut Parser, owner: BodyOwner) {
    let mut d = JavaDriver::new(p);
    d.push_decl(JavaDeclTask::ClassMember { owner });
    d.run();
}
