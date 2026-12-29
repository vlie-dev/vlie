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

mod expr;
mod expr_infix;
mod stmt;
mod stmt_rest;

use vlie_common::SyntaxKind;
use vlie_common::depth::DepthGuard;

use crate::parser::core::Parser;
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::java::recovery;
use crate::parser::marker::{CompletedMarker, Marker};

/// Continuation state for a ternary expression `cond ? then : else`.
pub(super) struct TernaryState {
    pub(super) m: Marker,
    pub(super) start: usize,
    pub(super) min_bp: u8,
    pub(super) r_bp: u8,
    pub(super) _depth: DepthGuard,
}

/// Continuation state for a `CALL_EXPR` / `NEW_EXPR` argument list.
pub(super) struct ArgListState {
    pub(super) m: Marker,
    pub(super) saved_guard: bool,
    pub(super) first: bool,
}

/// Continuation state for an array initializer `{ elem, elem, ... }`.
pub(super) struct ArrayInitState {
    pub(super) m: Marker,
    pub(super) saved_guard: bool,
    pub(super) missing_comma: bool,
    pub(super) first: bool,
    pub(super) _depth: DepthGuard,
}

/// Continuation state for `new Type[dim1][dim2]... { init }`.
pub(super) struct NewArrayState {
    pub(super) m: Marker,
}

/// Continuation state for a `for` loop header (traditional `for (init; cond; update)`).
pub(super) struct ForState {
    pub(super) m: Marker,
}

/// Continuation state for a `try` statement.
pub(super) struct TryState {
    pub(super) m: Marker,
}

/// Continuation state for a `LOCAL_VAR_DECL` declarator list.
pub(super) struct LocalVarState {
    pub(super) m: Marker,
    pub(super) expect_semi: bool,
    pub(super) more_declarators: bool,
}

/// Continuation state for an `EXPR_STMT`.
pub(super) struct ExprStmtState {
    pub(super) m: Marker,
    pub(super) start: u32,
    pub(super) first: SyntaxKind,
}

/// One step of the Java parser worklist.
pub(super) enum JavaTask {
    /// Pratt expression `expr_bp(min_bp)`.
    Expr { min_bp: u8 },
    /// Continuation after `Prefix` inside `Expr`.
    ExprAfterPrefix {
        start: usize,
        min_bp: u8,
        _depth: DepthGuard,
    },
    /// Continuation after a postfix/infix child that completes `m` as `kind` and resumes loop.
    CompleteAndResumeLoop {
        m: Marker,
        kind: SyntaxKind,
        start: usize,
        min_bp: u8,
        _depth: DepthGuard,
    },
    /// Continuation after `obj.method(...)` arg list (when `!had_type_args`).
    AfterDotFieldCall {
        m: Marker,
        start: usize,
        min_bp: u8,
        _depth: DepthGuard,
    },
    /// Continuation after `arr[idx]` index expression.
    AfterArrayIndex {
        m: Marker,
        start: usize,
        min_bp: u8,
        _depth: DepthGuard,
    },
    /// Continuation after `outer.new Inner(args)` arg list.
    AfterNewAfterDot {
        m: Marker,
        start: usize,
        min_bp: u8,
        _depth: DepthGuard,
    },
    /// Continuation after ternary then-branch.
    TernaryAfterThen(Box<TernaryState>),
    /// Continuation after ternary else-branch.
    TernaryAfterElse(Box<TernaryState>),
    /// Parse required operator operand (`parse_operand`).
    Operand { min_bp: u8 },
    /// Check missing operand after `Expr`.
    AfterOperand,
    /// Parse variable initializer (`{...}` or expr).
    VarInit,
    /// Check missing/stray operator after `VarInit` expr.
    AfterVarInitExpr,
    /// Complete stray operator `ERROR` node.
    CompleteStrayOp { m: Marker },
    /// Finish unary prefix expression.
    FinishUnary { m: Marker },
    /// Finish parenthesized expression.
    FinishParen { m: Marker, recovered_inner: bool },
    /// Finish cast expression.
    FinishCast { m: Marker },
    /// Finish lambda expression (restoring guard level).
    FinishLambda { m: Marker, saved_guard: bool },
    /// Finish parameterized type operand recovery (`Name<T>[expr]`).
    FinishParamTypeRecovery { error_m: Marker },
    /// Finish `NEW_EXPR` (with optional anonymous class body).
    FinishNewExpr { m: Marker },
    /// Parse `[dim][dim]...` array dimensions, then optional `{ init }`, then complete `NEW_ARRAY_EXPR`.
    NewArrayDims(Box<NewArrayState>),
    /// After one `[expr]` dimension inside `NewArrayDims`.
    NewArrayAfterDim(Box<NewArrayState>),
    /// After optional `{ init }` inside `NewArrayDims`.
    NewArrayFinish(Box<NewArrayState>),
    /// Parse array initializer `{ ... }`.
    ArrayInit,
    /// Loop over array initializer elements.
    ArrayInitLoop(Box<ArrayInitState>),
    /// Parse argument list `(expr, ...)`.
    ArgList,
    /// Loop over argument list items.
    ArgListLoop(Box<ArgListState>),
    /// Parse `switch (expr) { ... }` expression.
    SwitchExpr,
    /// After `switch` expression selector.
    SwitchExprAfterSelector { m: Marker },
    /// Loop over `SWITCH_BODY` cases of a switch expression.
    SwitchExprBodyLoop {
        switch_m: Marker,
        body_m: Marker,
        saved_guard: bool,
    },
    /// After `when <guard>` in switch expression case.
    SwitchExprCaseAfterGuard { m: Marker, saved_guard: bool },
    /// After arrow-arm expr in switch expression case.
    SwitchExprRuleAfterExpr { m: Marker },
    /// Loop over colon-case statements in switch expression.
    SwitchExprColonStmts { m: Marker },
    /// Parse a block `{ stmt* }`.
    Block { recovering: bool },
    /// Resync after a statement inside a block, then continue loop.
    BlockAfterStmt { m: Marker, recovering: bool },
    /// Parse one statement (takes `DepthGuard`).
    Stmt,
    /// Parse a body statement (for `if`/`while`/`for`).
    BodyStmt { diag: DiagnosticKind },
    /// Parse `if (cond) then [else else_body]`.
    IfStmt,
    /// After `if` condition.
    IfAfterCond { m: Marker },
    /// After `if` then-branch.
    IfAfterThen { m: Marker },
    /// Parse `while (cond) body`.
    WhileStmt,
    /// After `while` condition.
    WhileAfterCond { m: Marker },
    /// Parse `do stmt while (cond);`.
    DoWhileStmt,
    /// After `do` body.
    DoWhileAfterBody { m: Marker },
    /// After `do ... while (cond)` condition.
    DoWhileFinish { m: Marker },
    /// Parse `for (...) body`.
    ForStmt,
    /// After for-each iterable expression.
    ForEachAfterIterable { m: Marker },
    /// Traditional `for` init expression list loop.
    ForInitExprLoop(Box<ForState>),
    /// Traditional `for` after `;` before condition.
    ForCond(Box<ForState>),
    /// Traditional `for` after condition expression.
    ForAfterCond(Box<ForState>),
    /// Traditional `for` update expression list loop.
    ForUpdateLoop { state: Box<ForState>, first: bool },
    /// Parse `switch (expr) { ... }` statement.
    SwitchStmt,
    /// After `switch` statement selector.
    SwitchStmtAfterSelector { m: Marker },
    /// Loop over `SWITCH_BODY` cases of a switch statement.
    SwitchStmtBodyLoop { switch_m: Marker, body_m: Marker },
    /// After `when <guard>` in switch statement case.
    SwitchStmtCaseAfterGuard { m: Marker, saved_guard: bool },
    /// After arrow-arm expr in switch statement case.
    SwitchStmtRuleAfterExpr { m: Marker },
    /// Loop over colon-case statements in switch statement.
    SwitchStmtColonStmts { m: Marker },
    /// Parse `try [(resources)] { ... } catch... finally...`.
    TryStmt,
    /// Resource list loop inside `try (...)`.
    TryResourceLoop {
        list_m: Marker,
        try_state: Box<TryState>,
        first: bool,
    },
    /// Loop over statements inside try body block.
    TryBodyLoop {
        block_m: Marker,
        try_state: Box<TryState>,
    },
    /// Loop over `catch` and `finally` clauses.
    TryClauses(Box<TryState>),
    /// Parse `return [expr];`.
    ReturnStmt,
    /// Parse `throw expr;`.
    ThrowStmt,
    /// Parse `assert expr [: msg];`.
    AssertStmt,
    /// After `assert` condition.
    AssertAfterCond { m: Marker },
    /// Parse `synchronized (expr) block`.
    SyncStmt,
    /// After `synchronized` lock expression.
    SyncAfterExpr { m: Marker },
    /// Parse `label: stmt`.
    LabeledStmt,
    /// Parse `yield expr;`.
    YieldStmt,
    /// After `yield` expression.
    YieldFinish { m: Marker },
    /// Parse expression statement.
    ExprStmt,
    /// After `ExprStmt` expression.
    ExprStmtFinish(Box<ExprStmtState>),
    /// Parse local variable declaration.
    LocalVarDecl { expect_semi: bool },
    /// After first declarator's initializer; loop over `, name = init`.
    LocalVarNextDeclarator {
        decl_m: Marker,
        decl_start: usize,
        state: Box<LocalVarState>,
    },
    /// Finish a resource variable declaration (`LOCAL_VAR_DECL`).
    ResourceVarFinish {
        m: Marker,
        decl_m: Marker,
        decl_start: usize,
    },
    /// Complete a statement marker (optionally expecting `;` first).
    CompleteStmt {
        m: Marker,
        kind: SyntaxKind,
        expect_semi: bool,
    },
    /// Complete a node marker and store in `last_expr`.
    CompleteExpr { m: Marker, kind: SyntaxKind },
    /// Complete a node marker (ignoring return value).
    CompleteNode { m: Marker, kind: SyntaxKind },
    /// Release a `DepthGuard` when its statement completes.
    DropDepth(DepthGuard),
}

const _: () = assert!(size_of::<JavaTask>() <= 48);

pub(super) struct JavaDriver<'a, 't> {
    pub(super) p: &'a mut Parser<'t>,
    pub(super) tasks: Vec<JavaTask>,
    pub(super) last_expr: Option<CompletedMarker>,
}

impl<'a, 't> JavaDriver<'a, 't> {
    fn new(p: &'a mut Parser<'t>) -> Self {
        Self {
            p,
            tasks: Vec::with_capacity(16),
            last_expr: None,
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
                        crate::parser::java::declarations::parse_class_body(self.p);
                    }
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::NEW_EXPR));
                    self.step_postfix_infix_loop(start, min_bp, _depth);
                }
                JavaTask::TernaryAfterThen(state) => self.step_ternary_after_then(state),
                JavaTask::TernaryAfterElse(state) => {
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
                    if self.last_expr.is_none() && !recovered_inner {
                        let em = self.p.start();
                        self.p
                            .error_diagnostic(DiagnosticKind::JUnexpectedInPrimaryExpression);
                        em.complete(self.p, SyntaxKind::ERROR);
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
                        crate::parser::java::declarations::parse_class_body(self.p);
                    }
                    self.last_expr = Some(m.complete(self.p, SyntaxKind::NEW_EXPR));
                }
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
//
// Declarations, annotations and patterns call these from native code, so each
// takes a level of the native budget.

/// Run a driver on `task` and return its last expression, or, past the native
/// budget, skip the construct and return its `ERROR` node.
fn run(p: &mut Parser, task: JavaTask) -> Result<Option<CompletedMarker>, CompletedMarker> {
    let _native = p.enter_native(DiagnosticKind::JInternalLimit)?;
    let mut d = JavaDriver::new(p);
    d.tasks.push(task);
    d.run();
    Ok(d.last_expr)
}

pub(crate) fn run_expr_bp(p: &mut Parser, min_bp: u8) -> Option<CompletedMarker> {
    run(p, JavaTask::Expr { min_bp }).unwrap_or_else(Some)
}

pub(crate) fn run_var_init(p: &mut Parser) {
    let _ = run(p, JavaTask::VarInit);
}

pub(crate) fn run_arg_list(p: &mut Parser) {
    let _ = run(p, JavaTask::ArgList);
}

pub(crate) fn run_block(p: &mut Parser, recovering: bool) -> CompletedMarker {
    match run(p, JavaTask::Block { recovering }) {
        Ok(block) => block.expect("invariant: Block always completes a BLOCK marker"),
        Err(skipped) => skipped,
    }
}
