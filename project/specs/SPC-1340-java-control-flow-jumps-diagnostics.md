---
id: SPC-1340
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-4900,
    REQ-4901,
    REQ-4902,
    REQ-4903,
    REQ-4904,
    REQ-4905,
    REQ-5650,
    REQ-5379,
    REQ-5380,
  ]
---

# Java control-flow jump diagnostics (theme 19)

## Status

- **Implemented codes**: 9 (`J19001`–`J19009`) — 8 `Error` diagnostics
  (`J19001`–`J19006`, `J19008`, `J19009`) and 1 `Warning` diagnostic
  (`J19007`, lint `fallthrough`, off by default).
- **Emitting crates**:
- `vlie-syntax-check-java` (`control_flow.rs`): `J19001`–`J19006`,
  `J19008`, `J19009`.
- `vlie-cfg-queries` (`flow_diagnostics.rs`): `J19007`.

## Scope

Theme `19` covers misplaced `break`, `continue`, `yield`, and `return`
statements (`J19001`–`J19006`, `J19008`, `J19009`) and switch-case
fall-through (`J19007`), totaling 9 implemented codes (`J19001` through
`J19009`).

## Boundary

- **Structural jump checks (`vlie-parse-queries`)**: `J19001`–`J19006`,
  `J19008`, and `J19009` are purely structural and depend only on
  syntactic ancestry (enclosing loop, switch statement, switch
  expression, method/constructor/lambda boundary, or labeled statement),
  never on dataflow facts. They are emitted by `ControlFlowCheck` in
  syntax analysis using the traversal-context jump stack.
- **Jump stack framing**: The jump stack holds one frame per method,
  constructor, lambda, or class body. Each frame records the statements
  a jump can target or cannot cross, innermost last: loops, switch
  statements, switch expressions, and labeled statements (each label
  tracking whether the statement it directly labels is a loop).
  `java_jump_targets` walks them from the jump outward, and
  `java_return_allowed` is true only in frames pushed on `METHOD_DECL`,
  `CONSTRUCTOR_DECL`, or `LAMBDA_EXPR`; a class body (including an
  anonymous class) starts a fresh frame that no jump leaves and where
  `return` is not allowed.
- **Flow-analysis fall-through check (`vlie-cfg-queries`)**: Flow
  analysis emits no diagnostic for misplaced jumps (it only routes stray
  jumps during CFG lowering). It emits `J19007` (`CaseFallThrough`),
  which depends on whether a colon-form switch group can complete
  normally under JLS 14.22.
- **Related label rules**: Duplicate labels belong to theme `05`
  (`J05004` `DuplicateLabel`) and undefined labels belong to theme `06`
  (`J06002` `UndefinedLabel`); both are emitted by syntax analysis
  (`crates/syntax/vlie-syntax-check-java/src/label.rs`).

## Behaviour

Codes `J19001`–`J19006`, `J19008`, and `J19009` have `Error` severity.
`J19007` has `Warning` severity in javac's lint category `fallthrough`,
off by default when no `-Xlint` option enables it.

| Code     | Name                         | Level     | Stage           | Fires when                                                                        | javac ref                                                                        |
| -------- | ---------------------------- | --------- | --------------- | --------------------------------------------------------------------------------- | -------------------------------------------------------------------------------- |
| `J19001` | `JBreakOutsideSwitchOrLoop`  | `Error`   | syntax analysis | unlabeled `break` has no enclosing loop, switch statement, or switch expression   | `compiler.err.break.outside.switch.loop`                                         |
| `J19002` | `JBreakOutsideSwitchExpr`    | `Error`   | syntax analysis | a switch expression lies between `break` and its target                           | `compiler.err.break.outside.switch.expression`                                   |
| `J19003` | `JContinueOutsideLoop`       | `Error`   | syntax analysis | unlabeled `continue` has no enclosing loop or switch expression in its frame      | `compiler.err.cont.outside.loop`                                                 |
| `J19004` | `JContinueOutsideSwitchExpr` | `Error`   | syntax analysis | a switch expression lies between `continue` and its target loop                   | `compiler.err.continue.outside.switch.expression`                                |
| `J19005` | `JYieldOutsideSwitchExpr`    | `Error`   | syntax analysis | `yield` appears with no enclosing switch expression in its frame                  | `compiler.err.no.switch.expression`, `compiler.err.no.switch.expression.qualify` |
| `J19006` | `JReturnOutsideMethod`       | `Error`   | syntax analysis | `return` appears outside a method, constructor, or lambda frame                   | `compiler.err.ret.outside.meth`                                                  |
| `J19007` | `CaseFallThrough`            | `Warning` | flow analysis   | a non-empty colon-form switch-statement group can complete normally into the next | `compiler.warn.possible.fall-through.into.case`                                  |
| `J19008` | `JReturnOutsideSwitchExpr`   | `Error`   | syntax analysis | `return` is in a method/constructor/lambda frame inside a switch expression       | `compiler.err.return.outside.switch.expression`                                  |
| `J19009` | `JNotLoopLabel`              | `Error`   | syntax analysis | labeled `continue` names a statement that is not directly a loop                  | `compiler.err.not.loop.label`                                                    |

`J19001`–`J19006` read a jump's enclosing statements in the recovered
tree, and javac checks jumps in a file whose parse failed too, so a
syntax error elsewhere changes none of them. A loop or a `switch` whose
condition or selector is missing still encloses the jumps in its body
(`while (n > ) break;` reports nothing), and a jump whose label or value
is missing is judged as the jump it is.

### J19001 JBreakOutsideSwitchOrLoop

An unlabeled `break` (no `NAME`, `NAME_REF`, or `IDENT` label child)
with no enclosing loop, switch statement, or switch expression in its
frame reports `J19001` (REQ-4900, JLS 14.15).

- Level: `Error` | Stage: syntax analysis (`vlie-parse-queries`)
- javac ref: `compiler.err.break.outside.switch.loop`
- Message: `"'break' outside switch or loop"`

### J19002 JBreakOutsideSwitchExpr

A `break` that would leave a switch expression reports `J19002`
(REQ-4901, JLS 14.15). Walking outward from an unlabeled `break`, the
first loop or switch statement is its target, and encountering a switch
expression first fires `J19002`. A labeled `break` fires when a switch
expression lies between the `break` and its labeled target statement (so
`break OUT;` inside a switch expression within `OUT: while (true)`
fires). A `break` targeting a loop or switch statement nested inside the
switch expression is valid.

- Level: `Error` | Stage: syntax analysis (`vlie-parse-queries`)
- javac ref: `compiler.err.break.outside.switch.expression`
- Message: `"'break' outside switch expression"`

### J19003 JContinueOutsideLoop

An unlabeled `continue` with no enclosing loop and no enclosing switch
expression in its frame reports `J19003` (REQ-4902, JLS 14.16). A
`continue` inside a switch statement (with no enclosing loop) also fires
`J19003`.

- Level: `Error` | Stage: syntax analysis (`vlie-parse-queries`)
- javac ref: `compiler.err.cont.outside.loop`
- Message: `"'continue' outside loop"`

### J19004 JContinueOutsideSwitchExpr

A `continue` that would leave a switch expression reports `J19004` in
place of `J19003` (REQ-4903, JLS 14.16). An unlabeled `continue` fires
when the outward walk meets a switch expression before a loop, and a
labeled `continue` fires when a switch expression lies between it and
the loop its label names (so an outer loop around the switch expression
does not make `continue;` valid). A `continue` targeting a loop nested
inside the switch expression is valid.

- Level: `Error` | Stage: syntax analysis (`vlie-parse-queries`)
- javac ref: `compiler.err.continue.outside.switch.expression`
- Message: `"'continue' outside switch expression"`

### J19005 JYieldOutsideSwitchExpr

A `yield` statement whose jump frame holds no enclosing switch
expression reports `J19005` (REQ-4904, JLS 14.21). Below Java 14, a
parenthesized `yield(...)` is treated as an unqualified method call
(handled by `J27018`), not as a `yield` statement. javac uses
`compiler.err.no.switch.expression.qualify` when the yielded value is
parenthesized (such as `yield(1 + 1);`) and
`compiler.err.no.switch.expression` otherwise.

- Level: `Error` | Stage: syntax analysis (`vlie-parse-queries`)
- javac ref: `compiler.err.no.switch.expression`,
  `compiler.err.no.switch.expression.qualify`
- Message: `"'yield' outside switch expression"`

### J19006 JReturnOutsideMethod

A `return` in a static or instance initializer or at file scope, where
no method, constructor, or lambda frame is active, reports `J19006`
(REQ-4905, JLS 14.17). Because a class body starts its own frame, a
`return` inside an initializer of an anonymous or local class inside a
method also reports `J19006`.

- Level: `Error` | Stage: syntax analysis (`vlie-parse-queries`)
- javac ref: `compiler.err.ret.outside.meth`
- Message: `"'return' outside method"`

### J19007 CaseFallThrough

A colon-form switch group of a switch statement that contains at least
one statement and can complete normally fires at the first `case` or
`default` keyword of the following group (REQ-5650, JLS 14.11.3). Flow
analysis reports it from the JLS 14.22 completion walk
(`vlie_resolve::completion`), which evaluates loop conditions as
constant expressions, so `while (x > 0)` completes while `while (FLAG)`
with a constant `true` `FLAG` and no `break` does not. The HIR gives
each group its own statements and marks fall-through, and the CFG
connects it to the next group. An empty statement `;` counts as a
statement. An unreachable switch statement still reports because javac
starts every case alive, whereas switch-expression groups never report
because javac checks only switch statements. A comment noting intended
fall-through does not suppress it, matching javac.

- Level: `Warning` | Lint: `fallthrough` (default off) | Stage: flow
  analysis (`vlie-cfg-queries`)
- javac ref: `compiler.warn.possible.fall-through.into.case`
- Message:
  `"Control can fall through from the previous group into this label. End that group with 'break', or say the fall-through is intended."`

### J19008 JReturnOutsideSwitchExpr

A `return` in a frame where `return` is allowed, enclosed by a switch
expression in that same frame, reports `J19008` at the `return`
(REQ-5379, JLS 14.17), because a switch expression must yield a value or
throw. A `return` inside a lambda or class body nested in the switch
expression sits in a new frame and is valid. A `return` inside a switch
expression within an initializer reports `J19006`, matching javac's
check order.

- Level: `Error` | Stage: syntax analysis (`vlie-parse-queries`)
- javac ref: `compiler.err.return.outside.switch.expression`
- Message:
  `"'return' cannot leave a switch expression. Give the arm's value with 'yield', or move the 'return' out of the switch."`

### J19009 JNotLoopLabel

A labeled `continue` whose label names an enclosing statement that is
not directly a loop reports `J19009` at the `continue` (REQ-5380, JLS
14.16). A label attached to another labeled statement does not directly
label a loop, so in `A: B: for (...)`, `continue A;` fires while
`continue B;` does not. javac checks the label's target kind before
checking for an intervening switch expression, so `continue L;` in a
switch expression inside `L: { ... }` reports `J19009`, not `J19004`. A
label matching no enclosing statement is reported by `J06002`.

- Level: `Error` | Stage: syntax analysis (`vlie-parse-queries`)
- javac ref: `compiler.err.not.loop.label`
- Message:
  `"'{0}' labels no loop, so 'continue {0}' has nothing to continue. Label the loop instead, or use 'break'."`

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                    | What the fixture shows                                                                                                                                                                                      |
| -------- | -------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J19001` | `no-enclosing-loop-or-switch`                | an unlabeled `break` with no loop or switch statement around it                                                                                                                                             |
| `J19001` | `break-in-lambda-inside-loop`                | a `break` in a lambda body, which the loop around the lambda doesn't enclose                                                                                                                                |
| `J19001` | `after-failed-parse`                         | a `break` outside a loop in a file whose parse failed, which javac reports past the parse error                                                                                                             |
| `J19002` | `break-out-of-switch-expression`             | an unlabeled `break` in a switch-expression rule with no loop around it                                                                                                                                     |
| `J19002` | `break-from-loop-inside-switch-expression`   | near miss: a `break` leaves a loop nested inside the switch expression                                                                                                                                      |
| `J19002` | `after-failed-parse`                         | a `break` out of a switch expression in a file whose parse failed, which javac reports past the parse error                                                                                                 |
| `J19002` | `labeled-break-out-of-switch-expression`     | a `break OUT;` in a switch expression inside the loop `OUT` labels                                                                                                                                          |
| `J19002` | `break-in-switch-expression-inside-loop`     | an unlabeled `break` in a switch expression inside a loop                                                                                                                                                   |
| `J19003` | `no-enclosing-loop`                          | an unlabeled `continue` with no loop around it                                                                                                                                                              |
| `J19003` | `continue-in-switch-statement`               | a `continue` in a switch statement, which `continue` can't target                                                                                                                                           |
| `J19003` | `after-failed-parse`                         | a `continue` outside a loop in a file whose parse failed, which javac reports past the parse error                                                                                                          |
| `J19004` | `continue-out-of-switch-expression`          | an unlabeled `continue` in a switch-expression rule with no loop around it                                                                                                                                  |
| `J19004` | `continue-in-loop-inside-switch-expression`  | near miss: a `continue` in a loop nested inside the switch expression                                                                                                                                       |
| `J19004` | `after-failed-parse`                         | near miss: a `continue` of a loop inside a switch expression arm, which stays legal, in a file whose parse failed                                                                                           |
| `J19004` | `labeled-continue-out-of-switch-expression`  | a `continue OUT;` in a switch expression inside the loop `OUT` labels                                                                                                                                       |
| `J19004` | `continue-in-switch-expression-inside-loop`  | an unlabeled `continue` in a switch expression inside a loop                                                                                                                                                |
| `J19005` | `parenthesized-value`                        | `yield(1 + 1);` in a loop, which javac reports as `no.switch.expression.qualify`                                                                                                                            |
| `J19005` | `no-enclosing-switch-expression`             | a `yield` in a method body with no switch expression around it                                                                                                                                              |
| `J19005` | `yield-in-switch-statement`                  | a `yield` in a case of a switch statement                                                                                                                                                                   |
| `J19005` | `after-failed-parse`                         | a `yield` outside a switch expression in a file whose parse failed, which javac reports past the parse error                                                                                                |
| `J19006` | `return-in-instance-initializer`             | a `return` in an instance initializer                                                                                                                                                                       |
| `J19006` | `return-in-static-initializer`               | a `return` in a static initializer                                                                                                                                                                          |
| `J19006` | `return-in-lambda-in-initializer`            | near miss: a `return` in a lambda body inside an initializer                                                                                                                                                |
| `J19006` | `after-failed-parse`                         | a `return` in an initializer in a file whose parse failed, which javac reports past the parse error                                                                                                         |
| `J19006` | `return-in-anonymous-class-initializer`      | a `return` in an initializer of an anonymous class inside a method                                                                                                                                          |
| `J19008` | `return-in-switch-expression`                | a `return` in a colon-form switch expression and one in a rule's block                                                                                                                                      |
| `J19008` | `return-in-nested-body`                      | near miss: a `return` in a lambda body and in a local class method inside a switch expression                                                                                                               |
| `J19009` | `continue-to-labeled-block`                  | `continue L;` in a loop inside the block `L` labels, and to a labeled `switch` and `if`                                                                                                                     |
| `J19009` | `continue-to-block-across-switch-expression` | `continue L;` in a switch expression inside the block `L` labels                                                                                                                                            |
| `J19009` | `continue-to-outer-of-two-labels`            | `continue A;` where `A: B: for (...)` puts `A` on the labeled statement `B`                                                                                                                                 |
| `J19009` | `continue-to-labeled-loop`                   | near miss: `continue L;` to a loop that `L` labels directly                                                                                                                                                 |
| `J19007` | `group-falls-into-next-label`                | with `-Xlint:fallthrough`, groups ending in an expression statement fall into a `case`, a `case` after a comment, and `default`                                                                             |
| `J19007` | `group-ends-abruptly`                        | near miss: groups ending in `return`, an `if` whose branches both jump, `while (true)` and a `try` that returns, a label-only `case`, and a rule switch                                                     |
| `J19007` | `after-failed-parse`                         | a group that falls through, with `-Xlint:fallthrough`, in a file whose parse failed, which javac reports past the parse error                                                                               |
| `J19007` | `group-ends-in-loop-that-completes`          | groups ending in a `while`, a basic `for`, an enhanced `for` and a `do` with a non-constant condition, a constant-`true` loop left by `break`, and a labeled `break` out of nested loops                    |
| `J19007` | `group-ends-in-loop-that-never-completes`    | near miss: groups ending in a constant-`true` `while` and `do`, a `for (;;)` whose only `break` leaves an inner loop, an exhaustive nested switch followed by `return`, and a `throw` after a labeled block |
| `J19007` | `group-of-an-empty-statement`                | a group holding only `;` falls into the next `case`                                                                                                                                                         |
| `J19007` | `group-of-a-switch-expression`               | near miss: colon-form groups of a switch expression that fall into one another                                                                                                                              |
| `J19007` | `group-of-an-unreachable-switch`             | groups of a switch after `return` and inside `while (false)`, which javac reports beside `J20001`                                                                                                           |
| `J19007` | `initializer-bodies`                         | groups that fall through in a lambda of a static field initializer and in a static initializer block, which javac's `Flow` analyzes as it does a method                                                     |
| `J19007` | `initializer-bodies-break`                   | near miss: the same groups ended by `break`                                                                                                                                                                 |

## Failure paths

- Each syntax-analysis jump check recovers by structural continue: the
  error-recovered CST is not mutated, the check appends the diagnostic,
  and the pre-order walk proceeds to siblings.
- CFG lowering routes a stray `break` or `continue` to the method exit,
  a `break` out of a switch expression to the switch-expression exit so
  the value walk continues, and a stray `return` to the nearest
  synthetic exit.
