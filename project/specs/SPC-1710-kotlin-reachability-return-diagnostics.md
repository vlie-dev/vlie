---
id: SPC-1710
artifact: spec
status: live
revised: 2026-12-28
states: [REQ-6551, REQ-6552, REQ-6593]
---

# Kotlin reachability and return diagnostics (K20)

## Status

| Metric            | Value                                                                                                             |
| ----------------- | ----------------------------------------------------------------------------------------------------------------- |
| Theme             | `20` (`reachability-and-returns`, compiler rule)                                                                  |
| Implemented codes | `3` (`K20001`–`K20003`; severity: `2` errors, `1` warning)                                                        |
| Reserved codes    | `0` pending-marker (`K20NNN`) cards                                                                               |
| Counterparts      | `3` mapped (`Counterpart::Kotlinc`) in `kind.rs`                                                                  |
| Gold fixtures     | `35` (`K20001`: 8, `K20002`: 3, `K20003`: 4, both `K20001` and `K20003`: 1, clean: 18, resolution errors only: 1) |
| Emitting crates   | `vlie-cfg` (`src/kotlin_flow.rs`), `vlie-parser` (`analysis/kotlin/syntax_shape.rs`)                              |

## Scope

Theme `20` covers Kotlin function bodies that can fall off the end
without returning a required value, contain an explicit `return` inside
an expression body, or contain code that control flow can never reach.
It defines two error codes (`K20001`, `K20002`) and one configurable
warning (`K20003`).

## Boundary

- `K20001` and `K20003` run in flow analysis
  (`crates/vlie-cfg/src/kotlin_flow.rs`) over each function's
  control-flow graph (`builder::kotlin_cfg`), gated on `clean_parse` (no
  `Expr::Missing` nodes in the body).
- An unlabeled `break` inside a `when` arm exits the enclosing loop. A
  `when` with a covering `else` arm or proven exhaustive subject
  coverage falls through only along arms that complete normally. The
  failure of its last guarded arm ends in an unreachable block, so it
  cannot produce a path to the function exit (`SPC-0620`).
- `K20002` runs in syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/syntax_shape.rs`) over the
  CST with no type resolution.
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

- **Trigger**: in a clean-parsed Kotlin or Kotlin script function body
  (`!has_expression_body`), a function's own or an object expression's,
  `falls_through` finds a path from the CFG entry to a block ending in
  `Terminator::Goto(cfg.exit)` (explicit `return` and `throw` use
  dedicated terminators; calls in the non-returning set end their normal
  CFG path as specified in `SPC-0620`. Other expressions of type
  `Nothing` and lambdas run in place that cannot complete also end the
  path) while `kotlin_function_returns_value` sees a declared
  `TypeRef::Named` return type that doesn't expand to `Unit` or
  `Nothing`. The expansion resolves the written name in its scope (the
  enclosing classes outward, the file, explicit imports, the package's
  other files, star imports, then the default imports) and follows
  typealiases of any file, so a nested class that shadows an alias, a
  nullable alias target such as `Unit?` and a type that doesn't resolve
  all keep the report. A missing return type defaults to `Unit` and is
  excluded; non-`Named` return types (such as function types) are
  skipped. A `break@label` or `continue@label` jumps to the loop the
  label is written on, never to the function's exit, so it is no
  fall-through path. Neither is a `break` or `continue` with no loop to
  go to, outside one or to a label nothing has. (REQ-6551)
- **Stage and range**: flow analysis
  (`crates/vlie-cfg/src/kotlin_flow.rs`); anchored on the body block's
  closing brace (`closing_brace_range`).
- **Message template**:
  `"Not all paths of '{0}' return a '{1}'. Add a 'return' on the fall-through path."`
- **Counterpart**: `kotlinc["NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY"]` in
  `kind.rs`.

### K20002 ReturnInFunctionWithExpressionBody

- **Trigger**: `ReturnInFunctionWithExpressionBody`
  (`crates/vlie-parser/src/analysis/kotlin/syntax_shape.rs`) visits
  every `KT_FUN_DECL` with an `=` token and expression body. A written
  return type (a direct `KtType` child of the declaration) permits
  explicit returns when `AllowReturnInExpressionBodyWithExplicitType` is
  enabled in the compilation's `TargetVersions` (default from Kotlin
  2.3, with named feature overrides). Otherwise the check iteratively
  descends from the expression body, skipping bodies that are themselves
  a nested return-frame boundary and stopping at nested
  `KT_LAMBDA_EXPR`, `KT_ANONYMOUS_FUN_EXPR`, `KT_FUN_DECL`,
  `KT_OBJECT_LITERAL`, `KT_CLASS_DECL`, `KT_OBJECT_DECL`, `KT_GETTER`,
  `KT_SETTER`, `KT_SECONDARY_CONSTRUCTOR`, and `KT_INIT_BLOCK`
  boundaries, and flags eligible unlabeled `return` (`KT_JUMP_EXPR` with
  `KT_RETURN_KW` and no `KT_LABEL`). Labeled `return@label` jumps are
  not flagged. A local property (`KT_PROPERTY_DECL`, including a
  when-subject variable) permits returns in its initializer when the
  enclosing function has a written return type, at every language
  version. For implicit return types, local-property returns produce
  K20002 only when both `AllowReturnInExpressionBodyWithExplicitType`
  and `ForbidReturnInExpressionBodyWithoutExplicitTypeEdgeCases`
  (default from Kotlin 2.5) are enabled. The compatibility phases before
  both features are enabled produce no error-level K20002 on those
  returns. Ordinary unlabeled returns in functions with implicit return
  types remain subject to the check at every version. (REQ-6552,
  REQ-9716)
- **Stage and range**: syntax analysis
  (`crates/vlie-parser/src/analysis/kotlin/syntax_shape.rs`); anchored
  on the `KT_JUMP_EXPR` node.
- **Message template**:
  `"An explicit 'return' is not allowed in an expression-body function. Drop 'return', or convert to a block body."`
- **Counterpart**:
  `kotlinc["RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY", "RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY_AND_IMPLICIT_TYPE"]`
  in `kind.rs`.

### K20003 UnreachableCode

- **Trigger**: in a clean-parsed Kotlin or Kotlin script function body,
  when `KUnreachableCode` is enabled in configuration
  (`vlie_salsa::check_enabled`), `vlie_cfg::unreachable_code` collects
  expressions in CFG blocks with no path from entry (the statements
  after a `return`, `throw`, `break` or `continue`, and the rest of the
  expression that holds one, such as `missing` in
  `use(return 1, missing)`) and reports `K20003` once at the earliest
  unreachable expression by source start offset. The code after a
  `while`, a `do`-`while` or a `for` loop is reachable through the
  loop's exit test (`SPC-0610`), except after a loop whose condition is
  the constant `true` and that no `break` leaves. The arms of a `when`
  after an `else` that is not last are reachable. An abrupt exit out of
  a `try` routes through a fresh copy of each enclosing `finally`; calls
  inferred to return non-null `Nothing` (such as `error`) end their
  normal CFG path and can trigger `K20003` when the receiver type is
  known and no in-place lambda jumps to an enclosing loop (`SPC-0620`).
  (REQ-6593)
- **Stage and range**: flow analysis
  (`crates/vlie-cfg/src/kotlin_flow.rs`); anchored on the earliest
  unreachable expression; `Severity::Warning` with
  `DiagnosticTag::Unnecessary`.
- **Message template**:
  `"This code is unreachable: control flow can never reach it. Remove it, or fix the preceding control flow."`
- **Counterpart**: `kotlinc["UNREACHABLE_CODE"]` in `kind.rs`.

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
