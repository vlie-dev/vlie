---
id: SPC-1710
artifact: spec
status: live
revised: 2026-12-30
states: [REQ-6551, REQ-6552, REQ-6593]
---

# Kotlin reachability and return diagnostics (K20)

## Status

| Metric            | Value                                                                                                            |
| ----------------- | ---------------------------------------------------------------------------------------------------------------- |
| Theme             | `20` (`reachability-and-returns`, compiler rule)                                                                 |
| Implemented codes | `3` (`K20001`–`K20003`; severity: `2` errors, `1` warning)                                                       |
| Reserved codes    | `0` pending-marker (`K20NNN`) cards                                                                              |
| Counterparts      | `3` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                                                 |
| Gold fixtures     | Source fixtures under the theme directory                                                                        |
| Emitting crates   | `vlie-cfg-queries` (`src/kotlin_flow.rs`, `src/kotlin_jumps.rs`), `vlie-syntax-check-kotlin` (`syntax_shape.rs`) |

## Scope

Theme `20` covers Kotlin function bodies that can fall off the end
without returning a required value, contain an explicit `return` inside
an expression body, or contain code that control flow can never reach.
It defines two error codes (`K20001`, `K20002`) and one configurable
warning (`K20003`), which is off by default because kotlinc reports it
only under `-Wextra`.

## Boundary

- `K20001` and `K20003` run in flow analysis
  (`crates/analysis/vlie-cfg-queries/src/kotlin_flow.rs`) over each
  function's control-flow graph (`builder::kotlin_cfg`), gated on
  `clean_parse` (no `Expr::Missing` nodes in the body).
- An unlabeled `break` inside a `when` arm exits the enclosing loop. A
  `when` with a covering `else` arm or proven exhaustive subject
  coverage falls through only along arms that complete normally. The
  failure of its last guarded arm ends in an unreachable block, so it
  cannot produce a path to the function exit (`SPC-0620`).
- `K20002` runs in syntax analysis
  (`crates/syntax/vlie-syntax-check-kotlin/src/syntax_shape.rs`) over
  the CST with no type resolution, except for returns through lambdas,
  which need the callee's inline modifiers and are reported by flow
  analysis (`crates/analysis/vlie-cfg-queries/src/kotlin_jumps.rs`) in
  clean-parsed bodies.
- `K20001` is the Kotlin reachability counterpart of Java `J20003`
  MissingReturnStatement. Non-local `return` validity across lambdas
  belongs to theme `19` (`K19009`, `SPC-1700`).

## Behaviour

| Code     | Variant                               | Level   | Tag         | Lint | Counterpart (`kind.rs`)                                                                                           | Stage           |
| -------- | ------------------------------------- | ------- | ----------- | ---- | ----------------------------------------------------------------------------------------------------------------- | --------------- |
| `K20001` | `KNoReturnInFunctionWithBlockBody`    | Error   | none        | none | `kotlinc["NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY"]`                                                                | flow analysis   |
| `K20002` | `KReturnInFunctionWithExpressionBody` | Error   | none        | none | `kotlinc["RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY", "RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY_AND_IMPLICIT_TYPE"]` | syntax analysis |
| `K20003` | `KUnreachableCode`                    | Warning | Unnecessary | none | `kotlinc["UNREACHABLE_CODE"]`                                                                                     | flow analysis   |

### K20001 NoReturnInFunctionWithBlockBody

- **Trigger**: in a clean-parsed Kotlin or Kotlin script body, the block
  body of a function (top-level, member, object expression's, local or
  anonymous) or of a property getter, `Cfg::reaches_body_end` finds a
  path from the CFG entry to a block ending in
  `Terminator::Goto(cfg.exit)` while the declared return type (for a
  getter, its own or its property's) doesn't expand to `Unit` or
  `Nothing`. Explicit `return` and `throw` use dedicated terminators.
  Expressions in `InferenceResult::dead_normal_exits`, including calls
  and values of type `Nothing`, and required in-place lambdas that
  cannot complete end their normal CFG path (`SPC-0620`). An Elvis with
  a left operand of type `Nothing?` and a returning fallback also leaves
  no path to the body's end. A function type is a type requiring a
  return. The expansion resolves the written name in its scope (the
  enclosing classes outward, the file, explicit imports, the package's
  other files, star imports, then the default imports) and follows
  typealiases of any file, so a nested class that shadows an alias, a
  nullable alias target such as `Unit?` and a type that doesn't resolve
  all keep the report. A lexical type parameter named `Unit` or
  `Nothing`, including one declared by an enclosing local function,
  shadows the built-in type and requires a return. A qualified Kotlin
  built-in remains exempt. A missing return type defaults to `Unit` and
  is excluded, as is a lambda literal. A `break@label` or
  `continue@label` jumps to the loop the label is written on, never to
  the function's exit, so it is no fall-through path. Neither is a
  `break` or `continue` with no loop to go to, outside one or to a label
  nothing has. (REQ-6551)
- **Stage and range**: flow analysis
  (`crates/analysis/vlie-cfg-queries/src/kotlin_flow.rs`); anchored on
  the body block's closing brace (`closing_brace_range`).
- **Message template**:
  `"Not all paths of '{0}' return a '{1}'. Add a 'return' on the fall-through path."`
- **Counterpart**: `kotlinc["NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY"]` in
  `kind.rs`.

### K20002 ReturnInFunctionWithExpressionBody

- **Trigger**: `ReturnInFunctionWithExpressionBody`
  (`crates/syntax/vlie-syntax-check-kotlin/src/syntax_shape.rs`) visits
  every named function, anonymous function, getter and setter with an
  `=` token and expression body. A written return type (a direct
  `KtType` child of the declaration, or of a getter's property; a
  setter's is always known) permits explicit returns when
  `AllowReturnInExpressionBodyWithExplicitType` is enabled in the
  compilation's `TargetVersions` (default from Kotlin 2.3, with named
  feature overrides). Otherwise the check iteratively descends from the
  expression body, skipping bodies that are themselves a nested
  return-frame boundary and stopping at nested `KT_LAMBDA_EXPR`,
  `KT_ANONYMOUS_FUN_EXPR`, `KT_FUN_DECL`, `KT_OBJECT_LITERAL`,
  `KT_CLASS_DECL`, `KT_OBJECT_DECL`, `KT_GETTER`, `KT_SETTER`,
  `KT_SECONDARY_CONSTRUCTOR`, and `KT_INIT_BLOCK` boundaries, and flags
  eligible `return` (`KT_JUMP_EXPR` with `KT_RETURN_KW`): an unlabeled
  one, or one labeled with the function's name (an anonymous function's
  written label). Returns to other labels are not flagged. A local
  property (`KT_PROPERTY_DECL`, including a when-subject variable)
  permits returns in its initializer when the enclosing function has a
  written return type, at every language version. For implicit return
  types, local-property returns produce K20002 only when both
  `AllowReturnInExpressionBodyWithExplicitType` and
  `ForbidReturnInExpressionBodyWithoutExplicitTypeEdgeCases` (default
  from Kotlin 2.5) are enabled. The compatibility phases before both
  features are enabled produce no error-level K20002 on those returns.
  Ordinary unlabeled returns in functions with implicit return types
  remain subject to the check at every version. An unlabeled return that
  leaves through lambdas run inline to a function or getter with an
  expression body and no written return type is reported by flow
  analysis (`crates/analysis/vlie-cfg-queries/src/kotlin_jumps.rs`)
  under the same two features; through a lambda that isn't inline it is
  `K19009`. (REQ-6552, REQ-9716)
- **Stage and range**: syntax analysis
  (`crates/syntax/vlie-syntax-check-kotlin/src/syntax_shape.rs`);
  anchored on the `KT_JUMP_EXPR` node.
- **Message template**:
  `"An explicit 'return' is not allowed in an expression-body function. Drop 'return', or convert to a block body."`
- **Counterpart**:
  `kotlinc["RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY", "RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY_AND_IMPLICIT_TYPE"]`
  in `kind.rs`.

### K20003 UnreachableCode

- **Trigger**: in a clean-parsed Kotlin or Kotlin script function body,
  when `-Wextra` among the module's kotlinc arguments or a level in
  `.vlie.toml` turns `KUnreachableCode` on
  (`vlie_salsa::check_enabled`), `vlie_cfg_queries::unreachable_code`
  collects expressions in CFG blocks with no path from entry (the
  statements after a `return`, `throw`, `break` or `continue`, and the
  rest of the expression that holds one, such as `missing` in
  `use(return 1, missing)`), in the body and in the lambdas it holds,
  and reports `K20003` once at the earliest unreachable expression by
  source start offset. The code after a `while`, a `do`-`while` or a
  `for` loop is reachable through the loop's exit test (`SPC-0610`),
  except after a loop whose condition is the constant `true` and that no
  `break` leaves. The arms of a `when` after an `else` that is not last
  are reachable. An abrupt exit out of a `try` routes through a fresh
  copy of each enclosing `finally`; expressions inferred to have
  non-null `Nothing`, including a parameter or stable property read, end
  their normal CFG path. Calls require a known receiver type and must
  have no in-place lambda jump to an enclosing loop (`SPC-0620`).
  (REQ-6593)
- **Stage and range**: flow analysis
  (`crates/analysis/vlie-cfg-queries/src/kotlin_flow.rs`); anchored on
  the earliest unreachable expression; `Severity::Warning` with
  `DiagnosticTag::Unnecessary`. Off by default (REQ-9721): no kotlinc
  from 2.0 on reports the warning without `-Wextra`, and `-nowarn`
  beside `-Wextra` leaves it off.
- **Message template**:
  `"This code is unreachable: control flow can never reach it. Remove it, or fix the preceding control flow."`
- **Counterpart**: `kotlinc["UNREACHABLE_CODE"]` in `kind.rs`.

### Conditions

| Code     | Condition                               | Kind         | What the fixture shows                                                                                                            |
| -------- | --------------------------------------- | ------------ | --------------------------------------------------------------------------------------------------------------------------------- |
| `K20001` | `empty-block-body`                      | `fires`      | a value-returning function with an empty body                                                                                     |
| `K20001` | `if-without-else`                       | `fires`      | an `if` without `else` that returns                                                                                               |
| `K20001` | `if-else-branch-completes`              | `fires`      | one branch of an `if`/`else` completes                                                                                            |
| `K20001` | `arm-after-else-completes`              | `fires`      | an arm after a misplaced `else` completes                                                                                         |
| `K20001` | `when-not-exhaustive`                   | `fires`      | a `when` with no covering arm set                                                                                                 |
| `K20001` | `loop-condition-may-be-false`           | `fires`      | a `while` or `for` loop that returns inside                                                                                       |
| `K20001` | `break-leaves-the-loop`                 | `fires`      | a labeled `break` leaves an endless loop                                                                                          |
| `K20001` | `catch-completes`                       | `fires`      | the `try` returns and the `catch` completes                                                                                       |
| `K20001` | `one-branch-diverges`                   | `fires`      | only one branch ends in a `Nothing` call                                                                                          |
| `K20001` | `lambda-not-run-in-place`               | `fires`      | a `return` in a `forEach` lambda                                                                                                  |
| `K20001` | `in-place-lambda-completes`             | `fires`      | an in-place lambda that can complete                                                                                              |
| `K20001` | `object-expression-function`            | `fires`      | an object expression's method                                                                                                     |
| `K20001` | `local-function`                        | `fires`      | a local function, also in a property initializer                                                                                  |
| `K20001` | `anonymous-function`                    | `fires`      | an anonymous `fun` with a block body                                                                                              |
| `K20001` | `getter`                                | `fires`      | a block getter of a top-level, member or object property                                                                          |
| `K20001` | `nullable-return-type`                  | `fires`      | a nullable return type                                                                                                            |
| `K20001` | `function-type-return`                  | `fires`      | a function type as return type                                                                                                    |
| `K20001` | `lexical-type-parameter`                | `fires`      | a return type denotes the type parameter of an enclosing local function                                                           |
| `K20001` | `shadowed-alias`                        | `fires`      | a nested class shadows an alias to `Unit`                                                                                         |
| `K20001` | `nullable-unit-alias`                   | `fires`      | an alias to `Unit?`                                                                                                               |
| `K20001` | `unresolved-return-type`                | `fires`      | a return type that does not resolve is still not `Unit`                                                                           |
| `K20001` | `unresolved-call`                       | `fires`      | an unresolved call does not end the path                                                                                          |
| `K20001` | `all-paths-return`                      | `near-miss`  | both branches return                                                                                                              |
| `K20001` | `exhaustive-when-return`                | `near-miss`  | an exhaustive `when` returns on every arm                                                                                         |
| `K20001` | `infinite-loop`                         | `near-miss`  | a `while (true)` with no `break`                                                                                                  |
| `K20001` | `break-in-when`                         | `near-miss`  | a `break` in a `when` leaves only the loop                                                                                        |
| `K20001` | `labeled-loop-jump`                     | `near-miss`  | labeled loop jumps stay in the function                                                                                           |
| `K20001` | `do-while-returns`                      | `near-miss`  | a `do` body that returns                                                                                                          |
| `K20001` | `finally-returns`                       | `near-miss`  | a `finally` that returns                                                                                                          |
| `K20001` | `return-through-finally`                | `near-miss`  | a `return` that runs a `finally`                                                                                                  |
| `K20001` | `nothing-call`                          | `near-miss`  | paths ending in a `Nothing` call                                                                                                  |
| `K20001` | `null-only-elvis-returns`               | `near-miss`  | a null-only Elvis left operand and a returning fallback leave no normal exit                                                      |
| `K20001` | `in-place-lambda-returns`               | `near-miss`  | an in-place lambda that cannot complete                                                                                           |
| `K20001` | `unit-return-type`                      | `near-miss`  | no written return type                                                                                                            |
| `K20001` | `unit-typealias`                        | `near-miss`  | aliases that expand to `Unit`                                                                                                     |
| `K20001` | `expression-body`                       | `near-miss`  | an expression body                                                                                                                |
| `K20001` | `throw-of-unresolved`                   | `unknown`    | a `throw` of an unresolved value still ends the path                                                                              |
| `K20001` | -                                       | `gate`       | no language level or feature changes the result                                                                                   |
| `K20001` | `stdlib-nothing-call`                   | `binary`     | the standard library's not-implemented and `error` calls end the path                                                             |
| `K20001` | `java-exit-call`                        | `binary`     | `System.exit` returns `void`, so the path completes                                                                               |
| `K20001` | `jump-to-no-loop`                       | `recovery`   | a jump with no loop is its own error and no missing return                                                                        |
| `K20001` | `syntax-error-in-other-body`            | `recovery`   | only the body with the syntax error is silent                                                                                     |
| `K20001` | `aliases-in-scope`                      | `near-miss`  | a return type spelled with a type alias in scope                                                                                  |
| `K20002` | `explicit-type-gate`                    | `gate`       | a written return type reports at 2.2 and is accepted at 2.3                                                                       |
| `K20002` | `implicit-local-property`               | `gate`       | a local initializer of an implicit type reports from 2.5                                                                          |
| `K20002` | `inline-lambda`                         | `gate`       | a return through an inline lambda reports from 2.5                                                                                |
| `K20002` | `implicit-type`                         | `fires`      | a function with no written return type                                                                                            |
| `K20002` | `labeled-return`                        | `fires`      | `return@name` of the function's own name                                                                                          |
| `K20002` | `anonymous-function`                    | `fires`      | an anonymous `fun` with an expression body                                                                                        |
| `K20002` | `getter`                                | `fires`      | an expression getter with no written type                                                                                         |
| `K20002` | `setter`                                | `fires`      | an expression setter below 2.3                                                                                                    |
| `K20002` | `block-body`                            | `near-miss`  | a `return` in a block body                                                                                                        |
| `K20002` | `other-label-return`                    | `near-miss`  | a `return` to a lambda's label                                                                                                    |
| `K20002` | `local-property-initializer`            | `near-miss`  | a local initializer before the features                                                                                           |
| `K20002` | `object-property-getter`                | `near-miss`  | a block getter inside an object expression body                                                                                   |
| `K20002` | -                                       | `unknown`    | direct returns are read from syntax, and a lambda whose callee does not resolve is not inline, which is `K19009`                  |
| `K20002` | `inline-lambda`                         | `binary`     | the standard library `forEach` and `run` are inline                                                                               |
| `K20002` | `later-function-reported`               | `recovery`   | each function reports its own `return` once                                                                                       |
| `K20003` | `after-nothing-value`                   | fires        | A statement after reading a non-null `Nothing` parameter or property, including inside a `try` with `finally`.                    |
| `K20003` | `after-postponed-lambda`                | fires        | A postponed generic lambda required to run in place returns non-locally or throws in a `finally` that overrides its local return. |
| `K20003` | `after-required-lambda`                 | fires        | A statement after a required in-place lambda with no normal exit, including inside a `try` with `finally`.                        |
| `K20003` | `after-return`                          | `fires`      | a statement after `return`                                                                                                        |
| `K20003` | `after-throw`                           | `fires`      | a statement after `throw`                                                                                                         |
| `K20003` | `after-break`                           | `fires`      | a statement after `break`                                                                                                         |
| `K20003` | `after-nothing-call`                    | `fires`      | a statement after a `Nothing` call                                                                                                |
| `K20003` | `after-both-branches-jump`              | `fires`      | both `if` branches jump                                                                                                           |
| `K20003` | `after-exhaustive-when`                 | `fires`      | every arm of an exhaustive `when` jumps                                                                                           |
| `K20003` | `after-infinite-loop`                   | `fires`      | a statement after an endless loop                                                                                                 |
| `K20003` | `constant-false-loop`                   | `fires`      | the body of `while (false)`                                                                                                       |
| `K20003` | `rest-of-expression`                    | `fires`      | a later operand of an expression that jumps                                                                                       |
| `K20003` | `in-lambda`                             | `fires`      | dead code inside a lambda                                                                                                         |
| `K20003` | `in-try-after-nothing-call`             | `fires`      | dead code in a `try` block                                                                                                        |
| `K20003` | `first-in-body`                         | `fires`      | reported once at the first unreachable expression                                                                                 |
| `K20003` | `unreachable-after-condition`           | `fires`      | a statement after a condition that cannot complete                                                                                |
| `K20003` | `unreachable-branch`                    | `fires`      | a branch no path enters                                                                                                           |
| `K20003` | `all-statements-reachable`              | `near-miss`  | straight-line code                                                                                                                |
| `K20003` | `code-after-for-loop`                   | `near-miss`  | a `for` loop ends                                                                                                                 |
| `K20003` | `break-through-finally`                 | `near-miss`  | a `break` that runs a `finally`                                                                                                   |
| `K20003` | `nothing-call-with-non-local-loop-jump` | `near-miss`  | a lambda can jump to an outer loop                                                                                                |
| `K20003` | `non-constant-condition`                | `near-miss`  | a `val` condition and `if (true)` are not folded                                                                                  |
| `K20003` | `reachable-after-catch`                 | `near-miss`  | the `catch` completes                                                                                                             |
| `K20003` | `unresolved-receiver`                   | `unknown`    | a call on an unresolved receiver does not end the path                                                                            |
| `K20003` | -                                       | `gate`       | no language level or feature changes the result                                                                                   |
| `K20003` | `after-nothing-call`                    | `binary`     | `exitProcess` and `error` come from the standard library                                                                          |
| `K20003` | `java-exit-call`                        | `binary`     | `System.exit` returns `void`, so the code is reachable                                                                            |
| `K20003` | `off-without-wextra`                    | `configured` | with no option, code after a `return` is silent                                                                                   |
| `K20003` | `on-under-wextra`                       | `configured` | `-Wextra` turns the warning on                                                                                                    |
| `K20003` | `warnings-off`                          | `configured` | `-nowarn` beside `-Wextra` leaves the warning off                                                                                 |
| `K20003` | `suppress-annotation`                   | `suppressed` | `@Suppress` silences one function only                                                                                            |
| `K20003` | `syntax-error-in-other-body`            | `recovery`   | only the body with the syntax error is silent                                                                                     |

## Failure paths

- `K20001`: suppressed whenever the body contains an `Expr::Missing`
  recovery node, preventing false missing-return reports on broken
  parses.
- `K20002`: the expression body remains in the CST and continues
  lowering and analysis.
- `K20003`: no control-flow edge enters the dead block a jump continues
  in (`SPC-0620`), so `unreachable_code` reports only provably
  unreachable blocks and stays silent on broken parses (`Expr::Missing`)
  or when disabled by configuration.
