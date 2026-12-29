// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Task enum and continuation state structs for [`super::KtDriver`].

use vlie_common::SyntaxKind;
use vlie_common::depth::DepthGuard;

use super::decl::KtDeclTask;
use super::types::KtTypeTask;
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::marker::{CompletedMarker, Marker};

/// Continuation state for an `if` expression (`if (cond) then [else body]`).
pub(super) struct IfState {
    pub(super) m: Marker,
    pub(super) saved_no_trailing: bool,
    pub(super) had_lparen: bool,
}

/// Continuation state for a `when` expression body.
pub(super) struct WhenState {
    pub(super) m: Marker,
    pub(super) saved_ctx: Option<DiagnosticKind>,
    pub(super) saved_newlines: u32,
    pub(super) entry_default_code: DiagnosticKind,
}

/// Continuation state for one `when` entry's condition list.
pub(super) struct WhenEntryState {
    pub(super) m: Marker,
    pub(super) before: usize,
    pub(super) cond_start: usize,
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
    pub(super) in_argument_place: bool,
    pub(super) before: usize,
}

/// Continuation state for an index expression `a[i, j]`.
pub(super) struct IndexState {
    pub(super) m: Marker,
    pub(super) saved_ctx: Option<DiagnosticKind>,
    pub(super) saved_no_trailing: bool,
    pub(super) first: bool,
}

/// Continuation state for a collection literal `[a, b]`.
pub(super) struct CollectionState {
    pub(super) m: Marker,
    pub(super) saved_ctx: Option<DiagnosticKind>,
    pub(super) saved_no_trailing: bool,
    pub(super) first: bool,
}

/// Continuation state for a `KT_BLOCK`.
pub(super) struct BlockState {
    pub(super) m: Marker,
    pub(super) saved_ctx: Option<DiagnosticKind>,
    pub(super) saved_local_body: bool,
    pub(super) saved_newlines: u32,
}

/// Continuation state for a `KT_LAMBDA_EXPR`.
pub(super) struct LambdaState {
    pub(super) m: Marker,
    pub(super) bm: Marker,
    pub(super) saved_ctx: Option<DiagnosticKind>,
    pub(super) saved_no_trailing: bool,
    pub(super) saved_local_body: bool,
    pub(super) saved_newlines: u32,
}

/// One step of the Kotlin parser worklist.
pub(super) enum KtTask {
    /// Top-level `parse_expr`: `expr_bp(0)` followed by optional assignment.
    FullExpr,
    /// Continuation after `expr_bp(0)` inside `FullExpr`.
    FullExprAfterLhs,
    /// Finish `KT_ASSIGNMENT_STMT`.
    FinishAssign { m: Marker },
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
    /// Finish `label@ ...`.
    FinishLabeled { m: Marker, start: usize },
    /// Loop over leading `@Ann`s on a prefix expression/fun/loop.
    AnnotatedPrefixLoop {
        m: Marker,
        mod_m: Marker,
        start: usize,
    },
    /// Finish `@Ann ...`.
    FinishAnnotated {
        m: Marker,
        start: usize,
        check_found: bool,
    },
    /// Finish `(expr)`.
    FinishParen { m: Marker, saved_no_trailing: bool },
    /// Collection literal item loop.
    CollectionItem(Box<CollectionState>),
    /// Post-child check for a collection literal item.
    CollectionAfterItem(Box<CollectionState>),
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
    PostfixTrailingLambdas { m: Marker, first_done: bool },
    /// Index expression `[expr, ...]` loop.
    IndexItem(Box<IndexState>),
    /// Post-child check for index expression item.
    IndexAfterItem(Box<IndexState>),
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
        inner_saved_ctx: Option<DiagnosticKind>,
    },
    /// After `${ expr }` inside string template.
    StringTemplateAfterInterp {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        inner_saved_ctx: Option<DiagnosticKind>,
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
    IfAfterCond(Box<IfState>),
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
    /// `when` entry body.
    WhenEntryBody,
    /// After `when` entry body expression (adds empty ERROR if None).
    WhenEntryBodyAfterExpr,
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
    /// Parse control body (for `while`, `do`, `for`).
    ControlBody,
    /// Parse control structure body (for `if`).
    ControlStructureBody,
    /// `while (cond) body`.
    WhileStmt,
    /// After `while` condition.
    WhileAfterCond {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
    },
    /// Finish `KT_WHILE_STMT`.
    WhileFinish {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        body_saved: Option<DiagnosticKind>,
    },
    /// `do body while (cond)`.
    DoWhileStmt,
    /// After `do` body.
    DoWhileAfterBody {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        body_saved: Option<DiagnosticKind>,
    },
    /// After `do ... while (cond)` condition.
    DoWhileFinish {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
    },
    /// `for (param in expr) body`.
    ForStmt,
    /// After `for` iterable expression.
    ForAfterIterable {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
    },
    /// Finish `KT_FOR_STMT`.
    ForFinish {
        m: Marker,
        saved_ctx: Option<DiagnosticKind>,
        body_saved: Option<DiagnosticKind>,
    },
    /// Type parsing step.
    Type(Box<KtTypeTask>),
    /// Declaration/annotation/class-body parsing step.
    Decl(Box<KtDeclTask>),
    /// Complete a non-expression wrapper marker (`KT_LABELED_EXPR` / `KT_ANNOTATED_EXPR` in control body).
    CompleteWrapper { m: Marker, kind: SyntaxKind },
    /// Restore `context_error_code`.
    RestoreCtx(Option<DiagnosticKind>),
    /// Release a statement-level `DepthGuard` when its task completes.
    DropDepth(DepthGuard),
}

const _: () = assert!(size_of::<KtTask>() <= 48);
