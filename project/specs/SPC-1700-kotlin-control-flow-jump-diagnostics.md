---
id: SPC-1700
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-6501,
    REQ-6502,
    REQ-6503,
    REQ-6504,
    REQ-6505,
    REQ-6506,
    REQ-6507,
    REQ-6509,
    REQ-6510,
    REQ-6511,
    REQ-6548,
  ]
---

# Kotlin control-flow jump diagnostics (K19)

## Status

| Metric            | Value                                                                                                                                              |
| ----------------- | -------------------------------------------------------------------------------------------------------------------------------------------------- |
| Theme             | `19` (`control-flow-jumps`, compiler rule)                                                                                                         |
| Implemented codes | `11` (`K19001`–`K19011`; severity: `10` errors, `1` warning)                                                                                       |
| Reserved codes    | `0` pending-marker (`K19NNN`) cards                                                                                                                |
| Counterparts      | `11` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                                                                                  |
| Gold fixtures     | `53` (`K19001`–`K19005`, `K19010`: 3 each; `K19011`: 4; `K19006`: 4; `K19007`: 1; `K19008`: 2; `K19009`: 11; 13 clean fixtures with no diagnostic) |
| Emitting crates   | `vlie-parser` (`analysis/kotlin/{control_flow,label,syntax_shape}.rs`), `vlie-cfg` (`src/kotlin_jumps.rs`)                                         |

## Scope

Theme `19` covers Kotlin `break`, `continue`, and `return` jumps that
cannot legally reach a target: jumps with no enclosing loop or function,
malformed or misdirected labels, duplicate nested labels, and non-local
jumps crossing non-inline lambdas. It defines ten error codes
(`K19001`–`K19007`, `K19009`–`K19011`) and one configurable warning
(`K19008`).

## Boundary

- Structural jump and label rules (`K19001`–`K19008`) run in syntax
  analysis (`crates/vlie-parser/src/analysis/kotlin/`):
  `ControlFlowCheck`, `LoopLabelTarget`, `ReturnLabelTarget`,
  `MultipleLabelsForbidden`, and `DuplicateLabel`.
- Non-local jump rules (`K19009`–`K19011`) run in flow analysis
  (`crates/vlie-cfg/src/kotlin_jumps.rs`) as a Kotlin-only built-in
  pass, walking each HIR body alongside `InferenceResult` using a task
  worklist and an explicit frame stack of loops, local/anonymous
  functions, and lambdas (SPC-0620). The pass lives in `vlie-cfg` rather
  than in `vlie-parser` syntax analysis (determining lambda transparency
  requires resolved callee `inline`, `noinline`, and `crossinline`
  modifiers, which would break the CST-only contract of syntax
  analysis), in `vlie-infer` (keeping call typing separate from
  control-flow frame tracking), or in a separate crate (a single
  flow-stage check does not justify a dedicated crate). Java is gated
  off because Java's structural syntax check treats every lambda body as
  an opaque scope.
- When two stages can detect the same Kotlin condition, one canonical
  diagnostic (by default the earlier structural syntax-analysis check)
  owns it and later stages stay silent so one root cause produces one
  diagnostic, with no redundant later-stage twin diagnostics. In this
  theme, `ControlFlowCheck` keeps `loop_depth` across `KT_LAMBDA_EXPR`
  boundaries so a loop jump inside a lambda within a loop falls to flow
  analysis (`K19010`/`K19011`), while `check_jump` in `kotlin_jumps.rs`
  skips jumps with no enclosing loop so syntax analysis owns
  `K19001`/`K19002`. Ownership moves to a later stage only if a
  condition proves soundly detectable only at a later stage for some
  shapes (leaving the structural check missing real cases) or if
  cross-stage suppression cannot be kept consistent without one root
  cause firing two codes.
- One function, `return_target`
  (`crates/vlie-parser/src/ast/kotlin/labels.rs`), decides what a
  `return@label` leaves. A label that names nothing is `K06002`
  UnresolvedLabel (theme `06`), one on an expression that is no function
  is `K19006`, and one that names a function outside another function or
  class is `K19009`, reported by semantic analysis. A label that names
  the function around the `return` lowers to a plain `return`, which the
  flow analysis checks. Nested same-name labels report only the warning
  `K19008` at the shadowing inner definition in this theme and never
  emit an error at label reference sites, because Kotlin accepts nested
  same-name labels and binds every reference deterministically to the
  innermost enclosing construct.

## Behaviour

All ten error codes have default severity `Error` and `K19008` has
default severity `Warning` (configurable). Every code has no lint
category and `Counterpart::Kotlinc` in
`crates/vlie-common/src/diagnostics/kind.rs`.

| Code     | Variant                              | Level   | Lint | Counterpart (`kind.rs`)                                         | Stage           |
| -------- | ------------------------------------ | ------- | ---- | --------------------------------------------------------------- | --------------- |
| `K19001` | `KBreakOutsideLoop`                  | Error   | none | `kotlinc["BREAK_OR_CONTINUE_OUTSIDE_A_LOOP"]`                   | syntax analysis |
| `K19002` | `KContinueOutsideLoop`               | Error   | none | `kotlinc["BREAK_OR_CONTINUE_OUTSIDE_A_LOOP"]`                   | syntax analysis |
| `K19003` | `KReturnOutsideFunction`             | Error   | none | `kotlinc["RETURN_NOT_ALLOWED"]`                                 | syntax analysis |
| `K19004` | `KUndefinedLabel`                    | Error   | none | `kotlinc["UNRESOLVED_LABEL"]`                                   | syntax analysis |
| `K19005` | `KNotALoopLabel`                     | Error   | none | `kotlinc["NOT_A_LOOP_LABEL"]`                                   | syntax analysis |
| `K19006` | `KNotAFunctionLabel`                 | Error   | none | `kotlinc["NOT_A_FUNCTION_LABEL"]`                               | syntax analysis |
| `K19007` | `KMultipleLabelsForbidden`           | Error   | none | `kotlinc["MULTIPLE_LABELS_ARE_FORBIDDEN"]`                      | syntax analysis |
| `K19008` | `KDuplicateLabel`                    | Warning | none | `kotlinc["LABEL_NAME_CLASH"]`                                   | syntax analysis |
| `K19009` | `KReturnNotAllowed`                  | Error   | none | `kotlinc["RETURN_NOT_ALLOWED", "NON_LOCAL_RETURN_NOT_ALLOWED"]` | flow analysis   |
| `K19010` | `KNonLocalBreakInNonInlineLambda`    | Error   | none | `kotlinc["BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY"]`   | flow analysis   |
| `K19011` | `KNonLocalContinueInNonInlineLambda` | Error   | none | `kotlinc["BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY"]`   | flow analysis   |

### Loop jumps outside loops

#### K19001 BreakOutsideLoop

- **Trigger**: `ControlFlowCheck`
  (`crates/vlie-parser/src/analysis/kotlin/control_flow.rs`) visits an
  unlabeled `break` (`KT_JUMP_EXPR` with `KT_BREAK_KW` and no
  `KT_LABEL`) while `SyntaxContext::kotlin_has_loop` is false
  (`loop_depth == 0`, incremented by `KT_FOR_STMT`, `KT_WHILE_STMT`, and
  `KT_DO_WHILE_STMT`, and reset across function, accessor,
  secondary-constructor, class, object, and object-literal frames, not
  across `KT_LAMBDA_EXPR`). (REQ-6501)
- **Stage and range**: syntax analysis; anchored on the `KT_JUMP_EXPR`
  node.
- **Message template**:
  `"A 'break' can only appear inside a 'for', 'while', or 'do-while' loop. Remove it, or move it inside a loop."`
- **Counterpart**: `kotlinc["BREAK_OR_CONTINUE_OUTSIDE_A_LOOP"]` in
  `kind.rs`.
- **Gold fixtures**:
  `tests/diagnostics/kotlin/19-control-flow-jumps/BreakOutsideLoopIsFlagged.kt`
  (no loop), `BreakInLocalFunctionInsideLoopIsFlagged.kt` and
  `BreakInLocalClassInsideLoopIsFlagged.kt` (a function or class frame
  resets the loop depth). The local-function fixture also checks that
  the enclosing loop is restored after the function exits.

#### K19002 ContinueOutsideLoop

- **Trigger**: `ControlFlowCheck` visits an unlabeled `continue`
  (`KT_JUMP_EXPR` with `KT_CONTINUE_KW` and no `KT_LABEL`) while
  `SyntaxContext::kotlin_has_loop` is false. (REQ-6502)
- **Stage and range**: syntax analysis; anchored on the `KT_JUMP_EXPR`
  node.
- **Message template**:
  `"A 'continue' can only appear inside a 'for', 'while', or 'do-while' loop. Remove it, or move it inside a loop."`
- **Counterpart**: `kotlinc["BREAK_OR_CONTINUE_OUTSIDE_A_LOOP"]` in
  `kind.rs`.
- **Gold fixtures**:
  `tests/diagnostics/kotlin/19-control-flow-jumps/ContinueOutsideLoopIsFlagged.kt`
  (no loop), `ContinueInLocalFunctionInsideLoopIsFlagged.kt` and
  `ContinueInObjectLiteralInsideLoopIsFlagged.kt` (a function or object
  literal frame resets the loop depth).

### Returns

#### K19003 ReturnOutsideFunction

- **Trigger**: `ControlFlowCheck` visits an unlabeled `return`
  (`KT_JUMP_EXPR` with `KT_RETURN_KW` and no `KT_LABEL`) while
  `SyntaxContext::kotlin_return_allowed` is false; `SyntaxContext`
  enables returns inside `KT_FUN_DECL`, `KT_ANONYMOUS_FUN_EXPR`,
  `KT_GETTER`, `KT_SETTER`, and `KT_SECONDARY_CONSTRUCTOR`, and disables
  them inside `KT_CLASS_DECL`, `KT_OBJECT_DECL`, and `KT_OBJECT_LITERAL`
  bodies. (REQ-6503)
- **Stage and range**: syntax analysis; anchored on the `KT_JUMP_EXPR`
  node.
- **Message template**:
  `"A 'return' must be inside a function, property accessor, or anonymous function. Remove it, or wrap the code in a function."`
- **Counterpart**: `kotlinc["RETURN_NOT_ALLOWED"]` in `kind.rs`.
- **Gold fixtures**:
  `tests/diagnostics/kotlin/19-control-flow-jumps/ReturnOutsideFunctionIsFlagged.kt`
  (class body), `ReturnInObjectDeclarationIsFlagged.kt` (object
  declaration body) and `ReturnInObjectLiteralIsFlagged.kt` (object
  literal body).

#### K19009 ReturnNotAllowed

- **Trigger**: `Walker::check_return` in
  `crates/vlie-cfg/src/kotlin_jumps.rs` inspects every unlabeled
  `Expr::Return`, a `return@f` to the function `f` around it included
  (excluding labeled returns and entries in
  `source_map.unresolved_jump_labels`) by walking the active frame stack
  from innermost outward:
- `Frame::LocalFunction` (anonymous `fun { ... }` or local `fun`) stops
  the walk as a legal local target.
- `Frame::Lambda { transparent: true }` continues outward.
- `Frame::Lambda { transparent: false }` emits `K19009`.
- Reaching the bottom of the stack through transparent frames is a legal
  non-local return to the enclosing function.
- A lambda not in call-argument position is always opaque; for a
  call-argument lambda, `lambda_frame` queries
  `vlie_infer::inline_argument_kind` (which
  `inline_argument_is_transparent` delegates to), passing
  `InlineCallee::Function` from `infer.call_resolutions` or
  `InlineCallee::Constructor` from `infer.constructor_resolution`. It
  maps the argument index to its 0-based Kotlin value parameter through
  `vlie_def::map_kotlin_call_args`, recognizes Kotlin's 2-parameter
  array-initializer constructors (`kotlin.Array` and the primitive array
  classes) as `InlineParamKind::Inline` for their initializer parameter,
  classifies bytecode callees via
  `DeclProvider::member_inline_param_kind` on the caller's
  compilation-view declaration (`vlie_def::type_decl_from`, decoded from
  `@kotlin.Metadata` `is_inline` and parameter `noinline`/`crossinline`
  flags) and source callees via `ItemTree`
  (`vlie_def::inline_param_kind`, including top-level source functions
  via `SourceFacadeDecl`) into `InlineParamKind` (`NonInline`,
  `Noinline`, `Crossinline`, `Inline`), and demotes
  `Inline`/`Crossinline` to `NonInline` when the resolved declared
  parameter type is not a non-nullable Kotlin functional type
  (`vlie_infer::is_kotlin_function_type`, covering function types and
  explicit `kotlin.FunctionN`/`SuspendFunctionN` classes), falling back
  to explicit-receiver source top-level class method lookup when neither
  resolution table has an entry, and defaulting `None` to opaque.
- `Walker::check_call` also checks every call inside a clean body that
  references an enclosing `inline` function's or `inline` property
  setter's inlinable non-`crossinline`, non-nullable functional
  parameter (classified by `vlie_infer::is_kotlin_function_type` and
  collected from `func` and any enclosing `inline` ancestor across
  object-literal or local-class boundaries via `FunctionLoc::parent`):
  - Invoking the parameter implicitly (`block(...)` or `a block b`,
    resolved via `infer.value_callee`, anchored on the `ValueCall`
    convention site), explicitly (`block.invoke(...)`, anchored on the
    receiver), or via infix `invoke` (`block invoke ...`, anchored on
    the receiver) emits `K19009` when non-local returns to the
    parameter's owning `inline` function or setter are not allowed at
    the call site (across a class/object boundary, local or anonymous
    function, or non-transparent lambda).
  - Forwarding the parameter as an argument to another `inline` function
    emits `K19009` on the argument when the callee's parameter is
    `InlineParamKind::Crossinline`, or when it is
    `InlineParamKind::Inline` and non-local returns to the owning
    `inline` function or setter are not allowed at the call site.
  - The fixtures `InlineParamInvokeInNonInlineContextIsFlagged.kt`,
    `InlineParamCaptureSiblingsIsFlagged.kt`, and
    `InlineParamInvokeInInlineContextIsClean.kt` cover these shapes and
    their direct, inline-lambda, array-constructor, named-argument,
    `noinline`, and `crossinline` counterparts. (REQ-6509)
- Inline standard-library extension calls permit a non-local return from
  their inline lambda parameter in block-bodied and expression-bodied
  functions. The compiler-verdict fixtures
  `tests/diagnostics/kotlin/19-control-flow-jumps/ReturnInInlineMapValuesIsClean.kt`
  and `ReturnInInlineGetOrElseIsClean.kt` cover a destructured lambda
  parameter, a chained call, and a trailing lambda after a value
  argument. `ReturnInExpressionBodyCallbacks.kt` covers the inline
  `List.getOrElse` overload and rejects non-local returns from
  non-inline and crossinline callbacks in expression-bodied functions.
- A `return@f` that would leave the function or class it stands in to
  reach `f` is reported by `KotlinUnresolvedLabelCheck`
  (`crates/vlie-analysis/src/semantic/kotlin/resolution_labels.rs`).
- **Stage and range**: flow analysis
  (`crates/vlie-cfg/src/kotlin_jumps.rs`) and semantic analysis;
  anchored on the return expression for disallowed `return` statements,
  on the `ValueCall` convention-site identifier for implicit or infix
  value invocations of an inlinable parameter, on the receiver
  expression for explicit or infix `invoke` calls, and on the argument
  expression for disallowed inline-parameter forwarding. No quick fix is
  offered.
- **Message template**:
  `"'return' is not allowed here. Use a labeled return ('return@run'), or remove it."`
- **Counterpart**:
  `kotlinc["RETURN_NOT_ALLOWED", "NON_LOCAL_RETURN_NOT_ALLOWED"]` in
  `kind.rs`.

### Labels

#### K19004 UndefinedLabel

- **Trigger**: `LoopLabelTarget`
  (`crates/vlie-parser/src/analysis/kotlin/label.rs`) walks the
  ancestors of a labeled `break@name` or `continue@name` up to the
  enclosing `KT_FUN_DECL` or `KT_ANONYMOUS_FUN_EXPR` boundary and finds
  no `KT_LABELED_EXPR` defining `name`. Restricted to
  `break`/`continue`, which never bind to implicit lambda labels.
  (REQ-6504)
- **Stage and range**: syntax analysis; anchored on the `KT_LABEL` node.
- **Message template**:
  `"The label is not defined in any enclosing scope. Add a matching 'label@' before the enclosing loop, or remove the label from the jump."`
- **Counterpart**: `kotlinc["UNRESOLVED_LABEL"]` in `kind.rs`.

#### K19005 NotALoopLabel

- **Trigger**: `LoopLabelTarget` resolves a `break@name` or
  `continue@name` to the nearest enclosing `KT_LABELED_EXPR` defining
  `name`, and that labeled expression's target child is none of
  `KT_FOR_STMT`, `KT_WHILE_STMT`, or `KT_DO_WHILE_STMT`. (REQ-6505)
- **Stage and range**: syntax analysis; anchored on the `KT_LABEL` node.
- **Message template**:
  `"This label does not name a loop. Label the loop you intend to break or continue, or remove the label."`
- **Counterpart**: `kotlinc["NOT_A_LOOP_LABEL"]` in `kind.rs`.

#### K19006 NotAFunctionLabel

- **Trigger**: `ReturnLabelTarget`
  (`crates/vlie-parser/src/analysis/kotlin/label.rs`) reports a
  `return@name` for which `return_target` gives
  `ReturnTarget::NotAFunction`: the nearest explicit `name@` is on a
  loop, a call or any other expression that isn't a function literal or
  an anonymous function. (REQ-6506)
- **Stage and range**: syntax analysis; anchored on the `KT_LABEL` node.
- **Message template**:
  `"This label does not name a function, so it cannot be a 'return' target. Use a plain 'return', or label a function literal instead."`
- **Counterpart**: `kotlinc["NOT_A_FUNCTION_LABEL"]` in `kind.rs`.

#### K19007 MultipleLabelsForbidden

- **Trigger**: `MultipleLabelsForbidden`
  (`crates/vlie-parser/src/analysis/kotlin/syntax_shape.rs`) visits an
  outermost `KT_LABELED_EXPR` (whose parent is not `KT_LABELED_EXPR`)
  that directly contains another `KT_LABELED_EXPR` child
  (`a@ b@ while (...) {}`), reporting once per over-labeled statement.
  (REQ-6507)
- **Stage and range**: syntax analysis; anchored on the inner
  `KT_LABELED_EXPR`'s `KT_NAME` child (or the inner `KT_LABELED_EXPR`
  range if absent).
- **Message template**:
  `"Multiple labels on a single statement are forbidden. Keep at most one label."`
- **Counterpart**: `kotlinc["MULTIPLE_LABELS_ARE_FORBIDDEN"]` in
  `kind.rs`.
- **Gold fixtures**:
  `tests/diagnostics/kotlin/19-control-flow-jumps/MultipleLabelsIsFlagged.kt`.

#### K19008 DuplicateLabel

- **Trigger**: `DuplicateLabel`
  (`crates/vlie-parser/src/analysis/kotlin/label.rs`, configurable
  warning gated by `KDuplicateLabel`) walks each `KT_FUN_DECL` and
  `KT_ANONYMOUS_FUN_EXPR` iteratively, counting active `KT_LABELED_EXPR`
  names and skipping subtrees at nested `KT_FUN_DECL`,
  `KT_ANONYMOUS_FUN_EXPR`, `KT_LAMBDA_EXPR`, and labeled lambdas
  (`f@{ ... }`). When an inner non-lambda `KT_LABELED_EXPR` reuses a
  name already active in an enclosing scope, it reports `K19008` and
  continues descending. Sequential same-name labels do not conflict.
  Because entry scanning covers only `KT_FUN_DECL` and
  `KT_ANONYMOUS_FUN_EXPR`, nested duplicate labels inside lambdas,
  `init` blocks, secondary constructors, and property accessors are not
  scanned. (REQ-6548)
- **Stage and range**: syntax analysis; anchored on the inner label's
  `IDENT` token.
- **Severity and rationale**: Defaults to `Severity::Warning` (unlike
  Java's error `J05004`) at the shadowing inner label definition and
  never emits an `AMBIGUOUS_LABEL` error at label reference sites.
  Kotlin accepts nested same-name labels as well-formed code where every
  label reference deterministically binds to the innermost enclosing
  construct, and `kotlinc` reports only a `LABEL_NAME_CLASH` warning at
  the inner definition; reporting an error at either site would reject
  valid Kotlin code. `K19008` escalates to `Severity::Error` (or
  reference-site reporting is introduced) only if a `kotlinc` release
  begins rejecting nested same-name labels or reporting an error at the
  reference site, or if label binding in Vlie stops deterministically
  selecting the innermost enclosing construct so that a reference
  becomes genuinely ambiguous.
- **Message template**: `"duplicate label"`
- **Counterpart**: `kotlinc["LABEL_NAME_CLASH"]` in `kind.rs`.
- **Gold fixtures**:
  `tests/diagnostics/kotlin/19-control-flow-jumps/DuplicateLabelWarningDoesNotSuppressErrors.kt`
  and `NestedSameNameLabelWithBreakWarnsAtInnerDefinition.kt` (nested
  `loop@` labels with `break@loop` warn at the inner definition only).

### Non-local loop jumps

#### K19010 NonLocalBreakInNonInlineLambda

- **Trigger**: `Walker::check_jump`
  (`crates/vlie-cfg/src/kotlin_jumps.rs`) walks the active frame stack
  outward for a Kotlin `Expr::Break` (labeled or unlabeled), stopping at
  `Frame::LocalFunction` or the matching `Frame::Loop`, and emits
  `K19010` when it finds a matching enclosing loop after crossing at
  least one `Frame::Lambda { transparent: false }`. (REQ-6510)
- **Stage and range**: flow analysis; anchored on the break expression.
- **Message template**:
  `"'break' cannot jump across a function boundary out of a non-inline lambda. Restructure the loop, or make the called function 'inline'."`
- **Counterpart**:
  `kotlinc["BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY"]` in
  `kind.rs` (break form).

#### K19011 NonLocalContinueInNonInlineLambda

- **Trigger**: `Walker::check_jump` applies the same frame-stack check
  to a Kotlin `Expr::Continue` (labeled or unlabeled), emitting `K19011`
  when a matching enclosing loop is reached across at least one
  `Frame::Lambda { transparent: false }`. (REQ-6511)
- **Stage and range**: flow analysis; anchored on the continue
  expression.
- **Message template**:
  `"'continue' cannot jump across a function boundary out of a non-inline lambda. Restructure the loop, or make the called function 'inline'."`
- **Counterpart**:
  `kotlinc["BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY"]` in
  `kind.rs` (continue form).
- **Gold fixture**. `LoopAndLambdaFramesEndBeforeSiblings.kt` checks
  that the inner loop and the non-inline lambda each end before the
  walker checks the next jump.

## Failure paths

- Syntax-analysis checks (`K19001`–`K19008`) emit and continue with all
  jump and label nodes preserved in the tree. For `K19008`, inner nested
  duplicates continue to be checked and a label reference binds to the
  innermost enclosing label. None of them suppresses a flow, resolution
  or type diagnostic of the file (`SPC-0240`).
- The flow check of `K19009` is silent in a body that holds an
  `Expr::Missing`. A call that recovery changed can resolve to no
  callee, which makes the lambda it takes look like one a `return` can't
  leave (`SPC-0620`).
- Flow-analysis checks (`K19009`–`K19011`) emit without halting CFG or
  flow analysis of the remaining body. Jumps with no enclosing loop or
  with unresolved `return@label` targets stay silent in
  `flow_diagnostics` so no duplicate diagnostic is reported alongside
  syntax or semantic checks.
