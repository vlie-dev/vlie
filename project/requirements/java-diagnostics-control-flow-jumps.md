---
artifact: requirements
topic: java-diagnostics-control-flow-jumps
revised: 2026-12-19
---

# Java Diagnostics Control Flow Jumps requirements

## REQ-4900

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/control_flow.rs]

When an unlabeled `break` statement has no enclosing loop and no
enclosing switch statement, the syntax analysis MUST report J19001
BreakOutsideSwitchOrLoop.

## REQ-4901

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/control_flow.rs]

When a switch expression lies between a `break` statement and the
statement it exits, which for an unlabeled `break` is the innermost loop
or switch statement and for a labeled one is the statement its label
names, the syntax analysis MUST report J19002 BreakOutsideSwitchExpr at
the `break`, because javac 25 reports
`compiler.err.break.outside.switch.expression` there (Java Language
Specification 14.15, 15.28.1).

## REQ-4902

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/control_flow.rs]

When an unlabeled `continue` statement has no enclosing loop, the syntax
analysis MUST report J19003 ContinueOutsideLoop.

## REQ-4903

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/control_flow.rs]

When a switch expression lies between a `continue` statement and the
loop it continues, which for an unlabeled `continue` is the innermost
loop and for a labeled one is the loop its label names, or when an
unlabeled `continue` has no loop but a switch expression around it, the
syntax analysis MUST report J19004 ContinueOutsideSwitchExpr at the
`continue` in place of J19003 ContinueOutsideLoop, because javac 25
reports `compiler.err.continue.outside.switch.expression` there (Java
Language Specification 14.16, 15.28.1).

## REQ-4904

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/control_flow.rs]

When a `yield` statement appears outside every switch expression, the
syntax analysis MUST report J19005 YieldOutsideSwitchExpr.

## REQ-4905

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/control_flow.rs]

When a `return` statement appears outside every method, constructor, and
lambda body, including in a static or instance initializer, the syntax
analysis MUST report J19006 ReturnOutsideMethod.

## REQ-5379

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/control_flow.rs]

When a `return` statement stands where `return` is allowed and a switch
expression encloses it within the same method, constructor or lambda
body, the syntax analysis MUST report J19008 ReturnOutsideSwitchExpr at
the `return`, because javac 25 reports
`compiler.err.return.outside.switch.expression` there (Java Language
Specification 15.28.1).

## REQ-5380

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/control_flow.rs]

When a labeled `continue` statement names an enclosing label whose
statement is not itself a loop, the syntax analysis MUST report J19009
NotLoopLabel at the `continue`, even when a switch expression lies
between them, because javac 25 reports `compiler.err.not.loop.label`
there (Java Language Specification 14.16).

## REQ-5650

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-9720]

When a group of a switch statement's block has statements, can complete
normally by JLS 14.22 with its loop conditions evaluated as constant
expressions, and another `case` or `default` label follows it, flow
analysis MUST report the warning J19007 CaseFallThrough at that label,
in javac's lint category `fallthrough`, off by default, also where the
switch is unreachable and never for a switch expression's groups,
because javac 25 reports `compiler.warn.possible.fall-through.into.case`
there under `-Xlint:fallthrough` from `Flow.AliveAnalyzer.visitSwitch`,
which starts every case alive and counts an empty statement as one of
the case's statements (JLS 14.11.3).
