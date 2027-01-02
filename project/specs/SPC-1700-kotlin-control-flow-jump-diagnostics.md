---
id: SPC-1700
artifact: spec
status: live
revised: 2026-12-30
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

| Metric            | Value                                                                                                                     |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------- |
| Theme             | `19` (`control-flow-jumps`, compiler rule)                                                                                |
| Implemented codes | `11` (`K19001`–`K19011`; severity: `10` errors, `1` warning)                                                              |
| Reserved codes    | `0` pending-marker (`K19NNN`) cards                                                                                       |
| Counterparts      | `11` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                                                         |
| Gold fixtures     | one or more for each condition under Conditions                                                                           |
| Emitting crates   | `vlie-parse-queries` (`analysis/kotlin/{control_flow,label,syntax_shape}.rs`), `vlie-cfg-queries` (`src/kotlin_jumps.rs`) |

## Scope

Theme `19` covers Kotlin `break`, `continue`, and `return` jumps that
cannot legally reach a target: jumps with no enclosing loop or function,
malformed or misdirected labels, duplicate nested labels, and non-local
jumps crossing non-inline lambdas. It defines ten error codes
(`K19001`–`K19007`, `K19009`–`K19011`) and one configurable warning
(`K19008`).

## Boundary

- Structural jump and label rules (`K19001`–`K19008`, and `K19010` and
  `K19011` across a function or a class) run in syntax analysis
  (`crates/syntax/vlie-syntax-check-kotlin/src/`): `ControlFlowCheck`,
  `LoopJumpTarget`, `ReturnLabelTarget`, `MultipleLabelsForbidden`, and
  `DuplicateLabel`.
- Rules that need the callee of a lambda (`K19009`–`K19011`) run in flow
  analysis (`crates/analysis/vlie-cfg-queries/src/kotlin_jumps.rs`) as a
  Kotlin-only built-in pass, walking each HIR body alongside
  `InferenceResult` using a task worklist and an explicit frame stack of
  loops, local/anonymous functions, and lambdas (SPC-0620). The pass
  lives in `vlie-cfg-queries` rather than in `vlie-parse-queries` syntax
  analysis (determining lambda transparency requires resolved callee
  `inline`, `noinline`, and `crossinline` modifiers, which would break
  the CST-only contract of syntax analysis), in `vlie-inference-bodies`
  (keeping call typing separate from control-flow frame tracking), or in
  a separate crate (a single flow-stage check does not justify a
  dedicated crate). Java is gated off because Java's structural syntax
  check treats every lambda body as an opaque scope.
- When two stages can detect the same Kotlin condition, one canonical
  diagnostic (by default the earlier structural syntax-analysis check)
  owns it and later stages stay silent so one root cause produces one
  diagnostic. `LoopJumpTarget` decides which loop a `break` or
  `continue` binds to from every loop around it: it reports a jump with
  no loop, with a label no such loop has, or with a function or a class
  between it and its loop. `check_jump` in `kotlin_jumps.rs` stays
  silent on those and decides only whether a lambda between a jump and
  its loop lets it pass.
- One function, `return_target`
  (`crates/syntax/vlie-ast-kotlin/src/labels.rs`), decides what a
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
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`.

| Code     | Variant                              | Level   | Lint | Counterpart (`kind.rs`)                                         | Stage           |
| -------- | ------------------------------------ | ------- | ---- | --------------------------------------------------------------- | --------------- |
| `K19001` | `KBreakOutsideLoop`                  | Error   | none | `kotlinc["BREAK_OR_CONTINUE_OUTSIDE_A_LOOP"]`                   | syntax analysis |
| `K19002` | `KContinueOutsideLoop`               | Error   | none | `kotlinc["BREAK_OR_CONTINUE_OUTSIDE_A_LOOP"]`                   | syntax analysis |
| `K19003` | `KReturnOutsideFunction`             | Error   | none | `kotlinc["RETURN_NOT_ALLOWED"]`                                 | syntax analysis |
| `K19004` | `KUndefinedLabel`                    | Error   | none | `kotlinc["NOT_A_LOOP_LABEL"]`                                   | syntax analysis |
| `K19005` | `KNotALoopLabel`                     | Error   | none | `kotlinc["NOT_A_LOOP_LABEL"]`                                   | syntax analysis |
| `K19006` | `KNotAFunctionLabel`                 | Error   | none | `kotlinc["NOT_A_FUNCTION_LABEL"]`                               | syntax analysis |
| `K19007` | `KMultipleLabelsForbidden`           | Error   | none | `kotlinc["MULTIPLE_LABELS_ARE_FORBIDDEN"]`                      | syntax analysis |
| `K19008` | `KDuplicateLabel`                    | Warning | none | `kotlinc["LABEL_NAME_CLASH"]`                                   | syntax analysis |
| `K19009` | `KReturnNotAllowed`                  | Error   | none | `kotlinc["RETURN_NOT_ALLOWED", "NON_LOCAL_RETURN_NOT_ALLOWED"]` | flow analysis   |
| `K19010` | `KNonLocalBreakInNonInlineLambda`    | Error   | none | `kotlinc["BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY"]`   | syntax and flow |
| `K19011` | `KNonLocalContinueInNonInlineLambda` | Error   | none | `kotlinc["BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY"]`   | syntax and flow |

### Loop jumps outside loops

#### K19001 BreakOutsideLoop

- **Trigger**: `LoopJumpTarget`
  (`crates/syntax/vlie-syntax-check-kotlin/src/label.rs`) visits a
  `break`, labeled or not, with no loop around it. The body of a `for`,
  `while` or `do`-`while` loop and the condition of a `do`-`while` are
  in the loop; the condition of a `while` and the range of a `for` are
  not. Every loop around the jump counts, whatever functions, classes
  and lambdas are between them. (REQ-6501)
- **Stage and range**: syntax analysis; anchored on the `KT_JUMP_EXPR`
  node.
- **Message template**:
  `"A 'break' can only appear inside a 'for', 'while', or 'do-while' loop. Remove it, or move it inside a loop."`
- **Counterpart**: `kotlinc["BREAK_OR_CONTINUE_OUTSIDE_A_LOOP"]` in
  `kind.rs`.

#### K19002 ContinueOutsideLoop

- **Trigger**: the `K19001` condition for a `continue`. (REQ-6502)
- **Stage and range**: syntax analysis; anchored on the `KT_JUMP_EXPR`
  node.
- **Message template**:
  `"A 'continue' can only appear inside a 'for', 'while', or 'do-while' loop. Remove it, or move it inside a loop."`
- **Counterpart**: `kotlinc["BREAK_OR_CONTINUE_OUTSIDE_A_LOOP"]` in
  `kind.rs`.

### Returns

#### K19003 ReturnOutsideFunction

- **Trigger**: `ControlFlowCheck` visits an unlabeled `return`
  (`KT_JUMP_EXPR` with `KT_RETURN_KW` and no `KT_LABEL`) while
  `SyntaxContext::kotlin_return_allowed` is false; `SyntaxContext`
  enables returns inside `KT_FUN_DECL`, `KT_ANONYMOUS_FUN_EXPR`,
  `KT_GETTER`, `KT_SETTER`, and `KT_SECONDARY_CONSTRUCTOR`, and disables
  them inside `KT_CLASS_DECL`, `KT_OBJECT_DECL`, and `KT_OBJECT_LITERAL`
  bodies and inside the default value of a parameter (`KT_PARAM`).
  (REQ-6503)
- **Compiler release**: a compiler before 2.2.0 accepts a `return` in a
  lambda argument inside a parameter's default value (SPC-0180).
- **Stage and range**: syntax analysis; anchored on the `KT_JUMP_EXPR`
  node.
- **Message template**:
  `"A 'return' must be inside a function, property accessor, or anonymous function. Remove it, or wrap the code in a function."`
- **Counterpart**: `kotlinc["RETURN_NOT_ALLOWED"]` in `kind.rs`.

#### K19009 ReturnNotAllowed

- **Trigger**: `Walker::check_return` in
  `crates/analysis/vlie-cfg-queries/src/kotlin_jumps.rs` inspects every
  unlabeled `Expr::Return`, a `return@f` to the function `f` around it
  included (excluding labeled returns and entries in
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
  `vlie_type_relations::inline_argument::inline_argument_kind` (which
  `inline_argument_is_transparent` delegates to), passing
  `InlineCallee::Function` from `infer.call_resolutions` or
  `InlineCallee::Constructor` from `infer.constructor_resolution`. It
  maps the argument index to its 0-based Kotlin value parameter through
  `vlie_item_tree::map_kotlin_arguments` (treating `MappedParam::Vararg`
  as `InlineParamKind::NonInline`, because Kotlin vararg functional
  parameters cannot be inlined), recognizes Kotlin's 2-parameter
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
  (`vlie_type_views::is_kotlin_function_type`, covering function types
  and explicit `kotlin.FunctionN`/`SuspendFunctionN` classes), falling
  back to explicit-receiver source top-level class method lookup when
  neither resolution table has an entry, and defaulting `None` to
  opaque.
- `Walker::check_call` also checks every call inside a clean body that
  references an enclosing `inline` function's or `inline` property
  setter's inlinable non-`crossinline`, non-nullable functional
  parameter (classified by `vlie_type_views::is_kotlin_function_type`
  and collected from `func` and any enclosing `inline` ancestor across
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
  - The fixtures `ReturnNotAllowed_invoke_in_standalone_lambda.kt`,
    `ReturnNotAllowed_invoke_inline_setter_param.kt`, and
    `ReturnNotAllowed_invoke_in_inline_context.kt` cover these shapes
    and their direct, inline-lambda, array-constructor, named-argument,
    `noinline`, and `crossinline` counterparts. (REQ-6509)
- Inline standard-library extension calls permit a non-local return from
  their inline lambda parameter in block-bodied and expression-bodied
  functions.
- A callee that doesn't resolve inlines no lambda, so a `return` or a
  loop jump out of one is reported, as kotlinc reports it.
- A `return@f` that would leave the function or class it stands in to
  reach `f` is reported by `KotlinUnresolvedLabelCheck`
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/resolution_labels.rs`).
- **Stage and range**: flow analysis
  (`crates/analysis/vlie-cfg-queries/src/kotlin_jumps.rs`) and semantic
  analysis; anchored on the return expression for disallowed `return`
  statements, on the `ValueCall` convention-site identifier for implicit
  or infix value invocations of an inlinable parameter, on the receiver
  expression for explicit or infix `invoke` calls, and on the argument
  expression for disallowed inline-parameter forwarding. No `quickfix`
  code action is offered.
- **Message template**:
  `"'return' is not allowed here. Use a labeled return ('return@run'), or remove it."`
- **Counterpart**:
  `kotlinc["RETURN_NOT_ALLOWED", "NON_LOCAL_RETURN_NOT_ALLOWED"]` in
  `kind.rs`.

### Labels

#### K19004 UndefinedLabel

- **Trigger**: `LoopJumpTarget` visits a `break@name` or `continue@name`
  inside some loop, where no loop around it has the label `name` and no
  `KT_LABELED_EXPR` around it defines `name`. Without a loop around it,
  the jump is `K19001` or `K19002`. `break` and `continue` never bind to
  implicit lambda labels. (REQ-6504)
- **Stage and range**: syntax analysis; anchored on the `KT_JUMP_EXPR`
  node.
- **Message template**:
  `"The label is not defined in any enclosing scope. Add a matching 'label@' before the enclosing loop, or remove the label from the jump."`
- **Counterpart**: `kotlinc["NOT_A_LOOP_LABEL"]` in `kind.rs`.

#### K19005 NotALoopLabel

- **Trigger**: the `K19004` condition, where a `KT_LABELED_EXPR` around
  the jump defines `name` on something that is no loop. (REQ-6505)
- **Stage and range**: syntax analysis; anchored on the `KT_JUMP_EXPR`
  node.
- **Message template**:
  `"This label does not name a loop. Label the loop you intend to break or continue, or remove the label."`
- **Counterpart**: `kotlinc["NOT_A_LOOP_LABEL"]` in `kind.rs`.

#### K19006 NotAFunctionLabel

- **Trigger**: `ReturnLabelTarget`
  (`crates/syntax/vlie-syntax-check-kotlin/src/label.rs`) reports a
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
  (`crates/syntax/vlie-syntax-check-kotlin/src/syntax_shape.rs`) visits
  a `KT_LABELED_EXPR` that directly contains another `KT_LABELED_EXPR`
  child (`a@ b@ while (...) {}`), so it reports each label that another
  label follows: `a@ b@ c@` gives two reports. (REQ-6507)
- **Stage and range**: syntax analysis; anchored on the reported label's
  `KT_NAME` child.
- **Message template**:
  `"Multiple labels on a single statement are forbidden. Keep at most one label."`
- **Counterpart**: `kotlinc["MULTIPLE_LABELS_ARE_FORBIDDEN"]` in
  `kind.rs`.

#### K19008 DuplicateLabel

- **Trigger**: `DuplicateLabel`
  (`crates/syntax/vlie-syntax-check-kotlin/src/label.rs`, configurable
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
  construct, and kotlinc 2.4 reports nothing for nested loop labels, so
  the warning is Vlie's own. `K19008` escalates to `Severity::Error` (or
  reference-site reporting is introduced) only if a `kotlinc` release
  begins rejecting nested same-name labels or reporting an error at the
  reference site, or if label binding in Vlie stops deterministically
  selecting the innermost enclosing construct so that a reference
  becomes genuinely ambiguous.
- **Message template**: `"duplicate label"`
- **Counterpart**: `kotlinc["LABEL_NAME_CLASH"]` in `kind.rs`.

### Non-local loop jumps

#### K19010 NonLocalBreakInNonInlineLambda

- **Trigger**: `LoopJumpTarget` finds the loop of a `break` with a
  function, an anonymous function, an accessor or a class body between
  them. Otherwise `Walker::check_jump`
  (`crates/analysis/vlie-cfg-queries/src/kotlin_jumps.rs`) walks the
  active frame stack outward for a Kotlin `Expr::Break` (labeled or
  unlabeled), stopping at `Frame::LocalFunction` or the matching
  `Frame::Loop`, and emits `K19010` when it finds a matching enclosing
  loop after crossing at least one
  `Frame::Lambda { transparent: false }`. (REQ-6510)
- **Stage and range**: syntax and flow analysis; anchored on the break
  expression.
- **Message template**:
  `"'break' cannot jump out of a function, a class or a non-inline lambda to its loop. Restructure the loop, or call an 'inline' function."`
- **Counterpart**:
  `kotlinc["BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY"]` in
  `kind.rs` (break form).

#### K19011 NonLocalContinueInNonInlineLambda

- **Trigger**: the `K19010` condition for a `continue`: a function or a
  class between it and its loop, or at least one
  `Frame::Lambda { transparent: false }`. (REQ-6511)
- **Stage and range**: syntax and flow analysis; anchored on the
  continue expression.
- **Message template**:
  `"'continue' cannot jump out of a function, a class or a non-inline lambda to its loop. Restructure the loop, or call an 'inline' function."`
- **Counterpart**:
  `kotlinc["BREAK_OR_CONTINUE_JUMPS_ACROSS_FUNCTION_BOUNDARY"]` in
  `kind.rs` (continue form).

### Conditions

| Code     | Condition                                    | Kind       | What the fixture shows                                                    |
| -------- | -------------------------------------------- | ---------- | ------------------------------------------------------------------------- |
| `K19001` | `no-loop`                                    | fires      | A `break` in a function with no loop                                      |
| `K19001` | `loop-condition`                             | fires      | A `break` in the condition of a `while` or the range of a `for`           |
| `K19001` | `labeled-without-loop`                       | fires      | A labeled `break` with no loop around it                                  |
| `K19001` | `jump-outside-loop-in-script`                | fires      | A `break` at the top level of a script                                    |
| `K19001` | `loop-body`                                  | near-miss  | A `break` in a loop body or a `do`-`while` condition                      |
| `K19001` | -                                            | unknown    | The rule reads only the syntax tree                                       |
| `K19001` | -                                            | gate       | No language level changes where a loop jump may stand                     |
| `K19001` | -                                            | binary     | The rule reads no declaration                                             |
| `K19001` | `later-errors`                               | recovery   | The statements after the jump are still checked                           |
| `K19002` | `no-loop`                                    | fires      | A `continue` in a function with no loop                                   |
| `K19002` | `loop-condition`                             | fires      | A `continue` in the condition of a `while` or the range of a `for`        |
| `K19002` | `labeled-without-loop`                       | fires      | A labeled `continue` with no loop around it                               |
| `K19002` | `loop-body`                                  | near-miss  | A `continue` in a loop body or a `do`-`while` condition                   |
| `K19002` | -                                            | unknown    | The rule reads only the syntax tree                                       |
| `K19002` | -                                            | gate       | No language level changes where a loop jump may stand                     |
| `K19002` | -                                            | binary     | The rule reads no declaration                                             |
| `K19002` | `later-errors`                               | recovery   | The statements after the jump are still checked                           |
| `K19003` | `class-init`                                 | fires      | A `return` in an `init` block of a class                                  |
| `K19003` | `object-declaration`                         | fires      | A `return` in an object declaration                                       |
| `K19003` | `object-literal`                             | fires      | A `return` in an object literal                                           |
| `K19003` | `top-level-property`                         | fires      | A `return` in a top-level initializer                                     |
| `K19003` | `member-property`                            | fires      | A `return` in a lambda of a member property initializer                   |
| `K19003` | `local-class-init`                           | fires      | A `return` in an `init` block of a local class                            |
| `K19003` | `parameter-default`                          | fires      | A `return` in the default value of a parameter                            |
| `K19003` | `function-bodies`                            | near-miss  | Functions, accessors and secondary constructors                           |
| `K19003` | -                                            | unknown    | The rule reads only the syntax tree                                       |
| `K19003` | -                                            | gate       | No language level allows a `return` outside a function                    |
| `K19003` | -                                            | binary     | The rule reads no declaration                                             |
| `K19003` | `later-errors`                               | recovery   | The declarations after the `return` are still checked                     |
| `K19003` | `return-in-default`                          | fires      | A `return` that a parameter's default value makes itself                  |
| `K19004` | `break`                                      | fires      | A `break` to a label nothing defines                                      |
| `K19004` | `continue`                                   | fires      | A `continue` to a label nothing defines                                   |
| `K19004` | `label-in-other-function`                    | fires      | The label is on a loop inside another function                            |
| `K19004` | `sibling-loop`                               | fires      | The label is on an earlier loop, not around the jump                      |
| `K19004` | `undefined-label`                            | fires      | The label is separated from `break@` by a space                           |
| `K19004` | `loop-label`                                 | near-miss  | Jumps to the labels of enclosing loops                                    |
| `K19004` | -                                            | unknown    | The rule reads only the syntax tree                                       |
| `K19004` | -                                            | gate       | No language level changes what a loop label names                         |
| `K19004` | -                                            | binary     | The rule reads no declaration                                             |
| `K19004` | `later-errors`                               | recovery   | The statements after the jump are still checked                           |
| `K19005` | `if`                                         | fires      | The label is on an `if`                                                   |
| `K19005` | `try`                                        | fires      | The label is on a `try`                                                   |
| `K19005` | `when`                                       | fires      | The label is on a `when`                                                  |
| `K19005` | `lambda`                                     | fires      | The label is on a lambda that holds the loop                              |
| `K19005` | `call`                                       | fires      | The label is on a call that holds the loop                                |
| `K19005` | `loop-label`                                 | near-miss  | Jumps to the labels of enclosing loops                                    |
| `K19005` | -                                            | unknown    | The rule reads only the syntax tree                                       |
| `K19005` | -                                            | gate       | No language level changes what a loop label names                         |
| `K19005` | -                                            | binary     | The rule reads no declaration                                             |
| `K19005` | `later-errors`                               | recovery   | The statements after the jump are still checked                           |
| `K19006` | `label-on-a-call`                            | fires      | `return@` to the label of a call                                          |
| `K19006` | `label-on-a-loop`                            | fires      | `return@` to the label of a loop                                          |
| `K19006` | `outer-loop-label`                           | fires      | `return@` to the label of an outer loop                                   |
| `K19006` | `loop-label-across-lambda`                   | fires      | `return@` to a loop label from a lambda in the loop                       |
| `K19006` | `lambda-label`                               | near-miss  | `return@` to the label of a lambda                                        |
| `K19006` | `undeclared-label`                           | unknown    | A label nothing declares is `K06002` only                                 |
| `K19006` | -                                            | gate       | No language level changes what a label names                              |
| `K19006` | -                                            | binary     | The labels are in the source                                              |
| `K19006` | `later-errors`                               | recovery   | The statements after the `return` are still checked                       |
| `K19007` | `two-labels`                                 | fires      | Two labels on a loop                                                      |
| `K19007` | `three-labels`                               | fires      | Three labels give two reports                                             |
| `K19007` | `labeled-expression`                         | fires      | Two labels on an expression                                               |
| `K19007` | `one-label-each`                             | near-miss  | One label per statement, or parentheses between                           |
| `K19007` | -                                            | unknown    | The rule reads only the syntax tree                                       |
| `K19007` | -                                            | gate       | No language level allows a second label                                   |
| `K19007` | -                                            | binary     | The rule reads no declaration                                             |
| `K19007` | `later-errors`                               | recovery   | The statements after the labels are still checked                         |
| `K19008` | `nested-loops`                               | fires      | A loop label reused on a loop inside it                                   |
| `K19008` | `beside-errors`                              | fires      | The warning doesn't hide the errors of the file                           |
| `K19008` | `unsuppressed-sibling`                       | fires      | A function beside a suppressed one                                        |
| `K19008` | `distinct-scopes`                            | near-miss  | Sequential loops and a lambda label                                       |
| `K19008` | -                                            | unknown    | The rule reads only the syntax tree                                       |
| `K19008` | -                                            | gate       | No language level changes the warning                                     |
| `K19008` | -                                            | binary     | The rule reads no declaration                                             |
| `K19008` | `nowarn`                                     | configured | `-nowarn` silences the warning                                            |
| `K19008` | `suppress-annotation`                        | suppressed | `@Suppress("LABEL_NAME_CLASH")` on the function                           |
| `K19009` | `non-inline-function`                        | fires      | The lambda of a function that isn't `inline`                              |
| `K19009` | `noinline-parameter`                         | fires      | The lambda of a `noinline` parameter                                      |
| `K19009` | `crossinline-parameter`                      | fires      | The lambda of a `crossinline` parameter                                   |
| `K19009` | `non-inline-inside-inline`                   | fires      | A non-inline lambda inside an inline one                                  |
| `K19009` | `stored-lambda`                              | fires      | A lambda stored in a property                                             |
| `K19009` | `conditional-argument`                       | fires      | A lambda in a branch of an argument                                       |
| `K19009` | `expression-body`                            | fires      | Callbacks in expression-bodied functions                                  |
| `K19009` | `refining-platform-view`                     | fires      | A call analyzed in a refining platform module                             |
| `K19009` | `unresolved-callee`                          | fires      | The lambda of a call that doesn't resolve                                 |
| `K19009` | `not-inlined`                                | fires      | A labeled `return` out of a non-inline lambda                             |
| `K19009` | `crossinline`                                | fires      | A labeled `return` out of a `crossinline` lambda                          |
| `K19009` | `local-function`                             | fires      | A labeled `return` out of a local function                                |
| `K19009` | `member-of-an-object`                        | fires      | A labeled `return` out of a member of an object                           |
| `K19009` | `invoke-in-standalone-lambda`                | fires      | An `inline` function's parameter invoked in a lambda nothing inlines      |
| `K19009` | `explicit-invoke-in-standalone-lambda`       | fires      | The same parameter invoked as `block.invoke(...)`                         |
| `K19009` | `infix-invoke-in-standalone-lambda`          | fires      | The same parameter invoked as `block invoke ...`                          |
| `K19009` | `invoke-in-local-function`                   | fires      | The parameter invoked in a local function                                 |
| `K19009` | `invoke-in-anonymous-function`               | fires      | The parameter invoked in an anonymous function                            |
| `K19009` | `invoke-in-object-literal`                   | fires      | The parameter invoked in a member of an object expression                 |
| `K19009` | `invoke-in-crossinline-lambda`               | fires      | The parameter invoked in a `crossinline` lambda                           |
| `K19009` | `pass-to-crossinline-param`                  | fires      | The parameter passed to a `crossinline` parameter                         |
| `K19009` | `pass-in-standalone-lambda`                  | fires      | The parameter forwarded from a lambda nothing inlines                     |
| `K19009` | `invoke-function-n-in-standalone-lambda`     | fires      | A parameter of a large function type invoked in such a lambda             |
| `K19009` | `invoke-inline-property-setter-param`        | fires      | An `inline` property setter's parameter invoked there                     |
| `K19009` | `invoke-inline-setter-param`                 | fires      | An `inline` setter's parameter invoked there                              |
| `K19009` | `invoke-in-local-class`                      | fires      | The parameter invoked in a member of a local class                        |
| `K19009` | `forward-to-stdlib-run-in-standalone-lambda` | fires      | The parameter forwarded to `run` from such a lambda                       |
| `K19009` | `vararg-lambda-rejects-non-local-return`     | fires      | A lambda passed to a `vararg` parameter beside a trailing inline lambda   |
| `K19009` | `inline-lambda`                              | near-miss  | The lambda of an `inline` function                                        |
| `K19009` | `nested-inline-lambdas`                      | near-miss  | Only inline lambdas are crossed                                           |
| `K19009` | `anonymous-function`                         | near-miss  | The `return` leaves the anonymous function                                |
| `K19009` | `function-in-inline-lambda`                  | near-miss  | The `return` leaves a local function                                      |
| `K19009` | `argument-forms`                             | near-miss  | Named, parenthesized and labeled lambda arguments                         |
| `K19009` | `own-lambda-label`                           | near-miss  | `return@` to the lambda's own label                                       |
| `K19009` | `annotated-lambda`                           | near-miss  | Annotated lambdas of an `inline` function                                 |
| `K19009` | `invoke-in-inline-context`                   | near-miss  | An `inline` function's parameter invoked or forwarded where it is inlined |
| `K19009` | `syntax-error-in-other-body`                 | unknown    | A body with a syntax error is silent; another body is not                 |
| `K19009` | -                                            | gate       | No language level changes which lambda a `return` leaves                  |
| `K19009` | `binary-inline-lambda`                       | binary     | An `inline` function of the standard library                              |
| `K19009` | `binary-non-inline`                          | binary     | A function of the standard library or the JDK that isn't `inline`         |
| `K19009` | `later-errors`                               | recovery   | The statements after the `return` are still checked                       |
| `K19010` | `non-inline-function`                        | fires      | The lambda of a function that isn't `inline`                              |
| `K19010` | `noinline-parameter`                         | fires      | The lambda of a `noinline` parameter                                      |
| `K19010` | `crossinline-parameter`                      | fires      | The lambda of a `crossinline` parameter                                   |
| `K19010` | `local-function`                             | fires      | A local function between the jump and its loop, before a jump of the loop |
| `K19010` | `anonymous-function`                         | fires      | An anonymous function between, labeled jumps too                          |
| `K19010` | `local-class`                                | fires      | A local class between the jump and its loop                               |
| `K19010` | `unresolved-callee`                          | fires      | The lambda of a call that doesn't resolve                                 |
| `K19010` | `inline-lambda`                              | near-miss  | Lambdas of `inline` functions, and a loop inside them                     |
| `K19010` | `loop-in-lambda`                             | near-miss  | The loop is inside the non-inline lambda                                  |
| `K19010` | `annotated-lambda`                           | near-miss  | An annotated lambda of an `inline` function                               |
| `K19010` | -                                            | unknown    | kotlinc and the rule inline no lambda of an unresolved call               |
| `K19010` | `below-2-2`                                  | gate       | At 2.1, inline lambdas give `K27013`; others still fire                   |
| `K19010` | `binary-non-inline`                          | binary     | Functions of the standard library and the JDK                             |
| `K19010` | `later-errors`                               | recovery   | The statements after the jump are still checked                           |
| `K19011` | `non-inline-function`                        | fires      | The lambda of a function that isn't `inline`                              |
| `K19011` | `noinline-parameter`                         | fires      | The lambda of a `noinline` parameter                                      |
| `K19011` | `crossinline-parameter`                      | fires      | The lambda of a `crossinline` parameter                                   |
| `K19011` | `local-function`                             | fires      | A local function between the jump and its loop                            |
| `K19011` | `anonymous-function`                         | fires      | An anonymous function between, labeled jumps too                          |
| `K19011` | `object-literal`                             | fires      | An object literal between the jump and its loop                           |
| `K19011` | `after-nested-loop`                          | fires      | A jump after an inner loop inside a lambda                                |
| `K19011` | `unresolved-callee`                          | fires      | The lambda of a call that doesn't resolve                                 |
| `K19011` | `inline-lambda`                              | near-miss  | Lambdas of `inline` functions, and a loop inside them                     |
| `K19011` | `loop-in-lambda`                             | near-miss  | The loop is inside the non-inline lambda                                  |
| `K19011` | -                                            | unknown    | kotlinc and the rule inline no lambda of an unresolved call               |
| `K19011` | `below-2-2`                                  | gate       | At 2.1, inline lambdas give `K27013`; others still fire                   |
| `K19011` | `binary-non-inline`                          | binary     | Functions of the standard library and the JDK                             |
| `K19011` | `later-errors`                               | recovery   | The statements after the jump are still checked                           |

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
  with unresolved `break@`, `continue@` or `return@` labels stay silent
  in `flow_diagnostics` so no duplicate diagnostic is reported alongside
  syntax or semantic checks.
