// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Task enum and continuation state structs for [`super::JavaDriver`].

use vlie_runtime::depth::DepthGuard;
use vlie_syntax_kind::SyntaxKind;

use super::Missing;
use super::annotation::AnnTask;
use super::decl::JavaDeclTask;
use super::pattern::JavaPatternTask;
use super::types::JavaTypeTask;
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::parser::marker::{CompletedMarker, Marker};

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
    pub(super) declaration_initializer: bool,
}

/// Where an expression that must be a statement expression starts, and the
/// kind of its first token.
#[derive(Clone, Copy)]
pub(super) struct StatementExprStart {
    pub(super) start: u32,
    pub(super) first: SyntaxKind,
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

/// Continuation state for an expression statement or a switch rule.
pub(super) struct ExprStmtState {
    pub(super) m: Marker,
    pub(super) kind: SyntaxKind,
    pub(super) expr: StatementExprStart,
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
    /// Resume postfix/infix Pratt loop on `self.last_expr`.
    PostfixInfixLoop {
        start: usize,
        min_bp: u8,
        _depth: DepthGuard,
    },
    /// Complete malformed ternary `@Ann` error and proceed to `TernaryAfterThen`.
    TernaryBadThenAnn {
        em: Marker,
        err_start: u32,
        lhs: CompletedMarker,
        state: Box<TernaryState>,
    },
    /// Complete malformed ternary else `@Ann` error and resume loop.
    TernaryBadElseAnn {
        em: Marker,
        err_start: u32,
        state: Box<TernaryState>,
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
    /// Finish `NEW_EXPR` after optional anonymous class body and resume infix loop.
    AfterNewAfterDotBody {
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
    Operand { min_bp: u8, missing: Missing },
    /// Check missing operand after `Expr`.
    AfterOperand(Missing),
    /// Parse variable initializer (`{...}` or expr).
    VarInit,
    /// Continue annotations before a value that is no type.
    AnnotatedOperandAnnotations {
        m: Marker,
        annotations: Marker,
        start: u32,
    },
    /// Complete a recovered annotated operand.
    FinishAnnotatedOperand { m: Marker, start: u32, end: u32 },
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
    /// After `new Type` base type; dispatch array dims, arg list, or anonymous body.
    AfterNewBaseType { m: Marker, is_primitive: bool },
    /// After `(...)` malformed `@Ann` in primary paren expression.
    ParenAfterBadAnn { em: Marker, start: u32 },
    /// After malformed `@Ann` in `ArgList`.
    ArgListAfterBadAnn {
        em: Marker,
        start: u32,
        state: Box<ArgListState>,
    },
    /// After `instanceof Pattern` completes, resume infix loop.
    AfterInstanceof {
        m: Marker,
        start: usize,
        min_bp: u8,
        _depth: DepthGuard,
    },
    /// After `switch` expression `case` labels, check `when` guard and body.
    SwitchExprAfterCaseLabels { m: Marker },
    /// After `switch` statement `case` labels, validate separator, check `when` guard and body.
    SwitchStmtAfterCaseLabels { m: Marker },
    /// After bad `@Ann` inside `switch` statement body.
    SwitchStmtBadAnn { em: Marker },
    /// Whole-group recovery for orphaned `case`/`default` groups inside a block (`J01076`).
    OrphanedSwitchGroups { err_m: Marker },
    /// After `when <guard>` in standalone `push_orphaned_clause`.
    OrphanedSwitchAfterGuard { saved_guard: bool },
    /// After `case <labels>` in standalone `push_orphaned_clause`.
    OrphanedClauseAfterLabels { m: Marker },
    /// After dangling `@Ann` in `BodyStmt`.
    BodyStmtAfterBadAnn {
        em: Marker,
        start: u32,
        diag: DiagnosticKind,
    },
    /// Continue `LocalVarDecl` after `MODIFIER_LIST` / `Type`.
    LocalVarAfterMods { m: Marker, expect_semi: bool },
    /// Continue `LocalVarDecl` after parsing its `Type`.
    LocalVarAfterType { m: Marker, expect_semi: bool },
    /// Continue resource var decl after `MODIFIER_LIST`.
    ResourceVarAfterMods { m: Marker },
    /// Continue resource var decl after parsing its `Type`.
    ResourceVarAfterType { m: Marker },
    /// Annotation/modifier task step.
    Annotation(Box<AnnTask>),
    /// Type/type-arg/type-list task step.
    Type(Box<JavaTypeTask>),
    /// Pattern/case-label task step.
    Pattern(Box<JavaPatternTask>),
    /// Type-declaration and class/record/enum-body task step.
    Decl(Box<JavaDeclTask>),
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
    /// Continue statement loop inside a block without resyncing.
    BlockLoop { m: Marker, recovering: bool },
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
    ForInitExprLoop {
        state: Box<ForState>,
        operand: StatementExprStart,
    },
    /// Traditional `for` after `;` before condition.
    ForCond(Box<ForState>),
    /// Traditional `for` after condition expression.
    ForAfterCond(Box<ForState>),
    /// Traditional `for` update expression list loop.
    ForUpdateLoop {
        state: Box<ForState>,
        operand: StatementExprStart,
    },
    /// Parse `switch (expr) { ... }` statement.
    SwitchStmt,
    /// After `switch` statement selector.
    SwitchStmtAfterSelector { m: Marker },
    /// Loop over `SWITCH_BODY` cases of a switch statement.
    SwitchStmtBodyLoop { switch_m: Marker, body_m: Marker },
    /// After `when <guard>` in switch statement case.
    SwitchStmtCaseAfterGuard { m: Marker, saved_guard: bool },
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
