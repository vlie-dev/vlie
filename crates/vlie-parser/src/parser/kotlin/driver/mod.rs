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

mod expr;
mod expr_infix;
mod stmt;

use vlie_common::SyntaxKind;
use vlie_common::depth::DepthGuard;

use crate::parser::core::{NewlineState, Parser};
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::marker::{CompletedMarker, Marker};

/// Continuation state for a `when` expression body.
pub(super) struct WhenState {
    pub(super) m: Marker,
    pub(super) saved_ctx: Option<DiagnosticKind>,
    pub(super) saved_newlines: NewlineState,
    pub(super) entry_default_code: DiagnosticKind,
}

/// Continuation state for one `when` entry's condition list.
pub(super) struct WhenEntryState {
    pub(super) m: Marker,
    pub(super) before: usize,
    pub(super) when_state: Box<WhenState>,
}

/// Continuation state for a `try` expression.
pub(super) struct TryState {
    pub(super) m: Marker,
    pub(super) has_clause: bool,
}

/// Continuation state for a `KT_VALUE_ARG_LIST`.
pub(super) struct ValueArgListState {
    pub(super) m: Marker,
    pub(super) saved_ctx: Option<DiagnosticKind>,
    pub(super) saved_no_trailing: bool,
    /// Whether an argument has to follow, after `(` or a comma.
    pub(super) in_argument_place: bool,
}

/// Continuation state for a bracketed list: an index expression `a[i, j]` or
/// a collection literal `[a, b]`.
pub(super) struct BracketState {
    pub(super) m: Marker,
    pub(super) saved_ctx: Option<DiagnosticKind>,
    pub(super) saved_no_trailing: bool,
    /// Whether the list indexes the expression before it.
    pub(super) is_index: bool,
}

/// Continuation state for a `KT_BLOCK`.
pub(super) struct BlockState {
    pub(super) m: Marker,
    pub(super) saved_ctx: Option<DiagnosticKind>,
    pub(super) saved_local_body: bool,
    pub(super) saved_newlines: NewlineState,
}

/// Continuation state for a `KT_LAMBDA_EXPR`.
pub(super) struct LambdaState {
    pub(super) m: Marker,
    pub(super) bm: Marker,
    pub(super) saved_ctx: Option<DiagnosticKind>,
    pub(super) saved_local_body: bool,
    pub(super) saved_newlines: NewlineState,
}

/// One step of the Kotlin parser worklist.
pub(super) enum KtTask {
    /// Top-level `parse_expr`: `expr_bp(0)` followed by optional assignment.
    FullExpr,
    /// Continuation after `expr_bp(0)` inside `FullExpr`.
    FullExprAfterLhs,
    /// Finish `KT_ASSIGNMENT_STMT`.
    FinishAssign { m: Marker, _depth: DepthGuard },
    /// Required expression (after `=`, `by`, assignment op).
    RequiredExpr,
    /// Continuation after `FullExpr` inside `RequiredExpr`.
    FinishRequiredExpr { saved_ctx: Option<DiagnosticKind> },
    /// Expression inside `(...)` or `[...]` (checks unclosed declaration).
    EnclosedExpr,
    /// Pratt expression parser `expr_bp(min_bp)`.
    Expr { min_bp: u8 },
    /// Continuation after `Prefix` inside `Expr`.
    ExprAfterPrefix {
        start: usize,
        min_bp: u8,
        _depth: DepthGuard,
    },
    /// Prefix expression or primary.
    Prefix,
    /// Primary expression only (used after `.` / `?.` for `.(expr)` / `."..."`).
    Primary,
    /// Finish unary prefix (`+`, `-`, `!`, `!!`, `++`, `--`, `*`).
    FinishUnary { m: Marker, kind: SyntaxKind },
    /// Finish `label@ ...` or `@Ann ...`, whose operand is missing when it's an
    /// expression and none was found.
    FinishPrefixed {
        m: Marker,
        kind: SyntaxKind,
        expects_expr: bool,
        _depth: DepthGuard,
    },
    /// Finish `(expr)`.
    FinishParen { m: Marker, saved_no_trailing: bool },
    /// After one item of an index expression or a collection literal.
    BracketAfterItem(Box<BracketState>),
    /// Finish `return` / `throw`.
    FinishJump { m: Marker, require_expr: bool },
    /// Finish anonymous/named `fun` after body.
    FinishAnonFun { m: Marker, kind: SyntaxKind },
    /// Finish `context(...) { ... }` anonymous fun.
    CompleteExpr { m: Marker, kind: SyntaxKind },
    /// Run postfix suffixes on `last_expr` (if `Some`).
    PostfixOnly,
    /// Run postfix suffix loop on `lhs`.
    PostfixLoop { lhs: CompletedMarker },
    /// Continuation after `.{...}` / `.(...)` / `?.(...)` inside postfix loop.
    PostfixDotFinish { m: Marker, is_safe: bool },
    /// Continuation after `.m<T>(args)` value args.
    PostfixDotCallFinish { m_outer: Marker },
    /// Continuation after `foo(args)` value args; checks trailing lambdas.
    PostfixAfterCallArgs { m: Marker },
    /// Continuation after trailing lambdas on `foo(args) { } { }`.
    PostfixTrailingLambdas { m: Marker },
    /// Pratt infix loop after postfix suffixes complete.
    InfixLoop {
        start: usize,
        min_bp: u8,
        _depth: DepthGuard,
    },
    /// Continuation after infix right-hand operand.
    InfixAfterRhs {
        m: Marker,
        start: usize,
        min_bp: u8,
        node_kind: SyntaxKind,
        err_kind: DiagnosticKind,
        _depth: DepthGuard,
    },
    /// Value argument list `(a, b = c)`.
    ValueArgList,
    /// Value argument list loop.
    ValueArgLoop(Box<ValueArgListState>),
    /// Post-child check for one `KT_VALUE_ARG`.
    ValueArgFinish { m: Marker },
    /// String template body loop.
    StringTemplate {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
    },
    /// After `${ expr }` inside string template.
    StringTemplateAfterInterp {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
    },
    /// Lambda expression `{ [params ->] body }`.
    Lambda,
    /// Finish lambda expression after statements complete.
    FinishLambda(Box<LambdaState>),
    /// Finish labeled trailing lambda `label@{ ... }`.
    FinishTrailingLabeledLambda { m: Marker },
    /// Finish annotated trailing lambda `@Ann { ... }`.
    FinishAnnotatedTrailingLambda {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
    },
    /// `if (cond) then [else body]`.
    IfExpr,
    /// Continuation after `if` condition.
    IfAfterCond { m: Marker, saved_no_trailing: bool },
    /// Continuation after `if` then-branch.
    IfAfterThen {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
    },
    /// Continuation after `if` else-branch.
    IfFinish {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
    },
    /// `when [(subj)] { entries }`.
    WhenExpr,
    /// Continuation after `when` subject expression.
    WhenAfterSubject {
        m: Marker,
        subj: Marker,
        saved_no_trailing: bool,
    },
    /// Loop over entries of `when { ... }`.
    WhenEntryLoop(Box<WhenState>),
    /// After one `when` entry's condition list.
    WhenEntryCondLoop(Box<WhenEntryState>),
    /// After one `when` condition's expression.
    WhenCondFinish { m: Marker },
    /// After `when` guard expression.
    WhenGuardFinish { m: Marker },
    /// After `when` conditions/guard: expect arrow and parse body.
    WhenAfterGuard {
        state: Box<WhenEntryState>,
        is_else: bool,
    },
    /// Finish `KT_WHEN_ENTRY` and continue loop.
    WhenEntryFinish(Box<WhenEntryState>),
    /// `try { ... } catch (...) { ... } finally { ... }`.
    TryExpr,
    /// After `try` body block.
    TryAfterBody {
        state: Box<TryState>,
        saved_ctx: Option<DiagnosticKind>,
    },
    /// Loop over `catch` / `finally` clauses.
    TryClauses(Box<TryState>),
    /// Finish `KT_CATCH_CLAUSE`.
    TryCatchFinish {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
    },
    /// Finish `KT_FINALLY_CLAUSE`.
    TryFinallyFinish { m: Marker },
    /// `{ stmt* }` block.
    Block,
    /// Finish `KT_BLOCK` after statements loop.
    FinishBlock(Box<BlockState>),
    /// Parse statements until `}` or EOF.
    Statements { had_content: bool },
    /// Continuation after one statement in `Statements`.
    StatementsAfterStmt,
    /// Parse one statement.
    Stmt,
    /// Parse the body of a loop or of a branch of `if` or `when`. `kind`
    /// reports a missing one.
    Body { kind: DiagnosticKind },
    /// Continuation after a body that is no block.
    BodyAfterExpr { kind: DiagnosticKind },
    /// `while (cond) body`.
    WhileStmt,
    /// After `while` condition.
    WhileAfterCond { m: Marker, saved_no_trailing: bool },
    /// Finish a loop whose body stands last.
    LoopFinish {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        kind: SyntaxKind,
    },
    /// `do body while (cond)`.
    DoWhileStmt,
    /// After `do` body.
    DoWhileAfterBody {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
    },
    /// After `do ... while (cond)` condition.
    DoWhileFinish { m: Marker, saved_no_trailing: bool },
    /// `for (param in expr) body`.
    ForStmt,
    /// After `for` iterable expression.
    ForAfterIterable { m: Marker, saved_no_trailing: bool },
    /// Complete a non-expression wrapper marker (`KT_LABELED_EXPR` / `KT_ANNOTATED_EXPR` in control body).
    CompleteWrapper { m: Marker, kind: SyntaxKind },
    /// Release a statement-level `DepthGuard` when its task completes.
    DropDepth(DepthGuard),
}

const _: () = assert!(size_of::<KtTask>() <= 48);

pub(super) struct KtDriver<'a, 't> {
    pub(super) p: &'a mut Parser<'t>,
    pub(super) tasks: Vec<KtTask>,
    pub(super) last_expr: Option<CompletedMarker>,
    pub(super) last_had_content: bool,
}

impl<'a, 't> KtDriver<'a, 't> {
    fn new(p: &'a mut Parser<'t>) -> Self {
        Self {
            p,
            tasks: Vec::with_capacity(16),
            last_expr: None,
            last_had_content: false,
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
                KtTask::FinishPrefixed {
                    m,
                    kind,
                    expects_expr,
                    _depth,
                } => {
                    if expects_expr && self.last_expr.is_none() {
                        self.missing_expr(DiagnosticKind::KUnexpectedInPrimaryExpression);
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
                KtTask::WhenCondFinish { m } => {
                    if self.last_expr.is_none() {
                        self.missing_expr(DiagnosticKind::KUnexpectedInWhenCondition);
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
                    let has_body = self.close_condition(saved_no_trailing);
                    self.push_for_body(m, has_body);
                }
                KtTask::CompleteWrapper { m, kind } => {
                    m.complete(self.p, kind);
                }
                KtTask::DropDepth(_depth) => {}
            }
        }
    }
}

// === Entry points ===
//
// Declarations, annotations and parameters call these from native code, so
// each takes a level of the native budget.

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

pub(crate) fn run_parse_value_arg_list(p: &mut Parser) {
    run(p, KtTask::ValueArgList, |_| ());
}
