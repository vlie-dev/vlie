---
artifact: requirements
topic: java-diagnostics-reachability-returns
revised: 2026-12-30
---

# Java Diagnostics Reachability Returns requirements

## REQ-4950

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/java/20-reachability-and-returns/UnreachableStatement.java,
  tests/diagnostics/java/20-reachability-and-returns/UnreachableStatement_each_dead_region.java,
  tests/diagnostics/java/20-reachability-and-returns/UnreachableStatement_later_findings.java,
  tests/diagnostics/java/20-reachability-and-returns/UnreachableStatement_pattern_shadows_constant_after_exhaustive_switch_negative.java,
  tests/diagnostics/java/20-reachability-and-returns/UnreachableStatement_yield_outside_a_switch.java,
  tests/crates/vlie-testsuite/tests/reachability_agreement/mod.rs,
  tests/crates/vlie-testsuite/tests/it/gold_trials_checks.rs,
  tests/layers/flow/java/StagedJumps.java,
  tests/crates/vlie-name-resolution-tests/tests/it/java_statement_completion.rs]

In a function body without a recovery node, the flow analysis MUST
report J20001 UnreachableStatement at each statement where javac reports
`unreachable.stmt`: a statement JLS 14.22 makes unreachable from a
reachable one, and one that a jump in such dead code makes unreachable
in turn.

javac takes the code after a statement it reports as reachable again, so
one dead region gives one error, and a second jump in it another.

## REQ-4951

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/java/19-control-flow-jumps/BreakOutsideSwitchOrLoop_after_failed_parse.java,
  tests/diagnostics/java/19-control-flow-jumps/ReturnOutsideMethod.java,
  tests/diagnostics/java/20-reachability-and-returns/InitializerCannotCompleteNormally_recovery.java,
  tests/diagnostics/java/20-reachability-and-returns/InitializerCannotCompleteNormally_reachability.java,
  tests/diagnostics/java/20-reachability-and-returns/InitializerCannotCompleteNormally_across_initializers.java,
  tests/diagnostics/java/19-control-flow-jumps/ReturnOutsideMethod_002.java]

When an instance or static initializer block in a body that parses
cleanly cannot complete normally, the flow analysis MUST report J20002
InitializerCannotCompleteNormally, judging completion as javac does
under JLS 14.22, and MUST report J20001 UnreachableStatement for the
initializer javac analyzes after it.

## REQ-4952

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-hir-queries-tests/tests/it/flow_skeleton_internals.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/query_api/flow.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/query_api/flow_regions.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/java_statement_completion.rs,
  tests/crates/vlie-testsuite/tests/reachability_agreement/mod.rs,
  tests/diagnostics/java/19-control-flow-jumps/BreakOutsideSwitchExpr_inside_loop.java,
  tests/diagnostics/java/20-reachability-and-returns/MissingReturnStatement.java,
  tests/diagnostics/java/20-reachability-and-returns/MissingReturnStatement_after_a_switch_in_dead_code.java,
  tests/diagnostics/java/20-reachability-and-returns/MissingReturnStatement_after_a_switch_without_a_result.java,
  tests/diagnostics/java/20-reachability-and-returns/MissingReturnStatement_after_dead_code.java,
  tests/diagnostics/java/20-reachability-and-returns/MissingReturnStatement_ok.java,
  tests/layers/flow/java/StagedJumps.java]

When a value-returning method in a file that parses cleanly can complete
its body normally, the flow analysis MUST report J20003
MissingReturnStatement. It MUST report it as well when a statement after
an unreachable one starts a path that reaches the end, because javac 25
reports `compiler.err.missing.ret.stmt` there.

## REQ-4953

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/20-reachability-and-returns/MissingReturnValue.java]

When a bare `return;` outside any lambda body appears in a method whose
resolved return type is not `void`, in a file without syntax errors, the
inference MUST report J20004 MissingReturnValue.

## REQ-4954

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/20-reachability-and-returns/UnexpectedReturnValue.java]

When a `return` with an operand, outside any lambda body, appears in a
`void` method or a constructor, in a file without syntax errors, the
inference MUST report J20005 UnexpectedReturnValue.

## REQ-4956

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/java/20-reachability-and-returns/SwitchExpressionNoResultExpressions.java,
  tests/diagnostics/java/20-reachability-and-returns/SwitchExpressionNoResultExpressions_completes.java,
  tests/diagnostics/java/20-reachability-and-returns/SwitchExpressionNoResultExpressions_sealedThrows.java]

When a switch expression has no result expression (JLS 15.28.1), because
no arm is an expression and no `yield` targets the switch, the flow
analysis MUST report J20007 SwitchExpressionNoResultExpressions, whether
or not an arm completes normally.

## REQ-4957

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/19-control-flow-jumps/CaseFallThrough_unreachable_switch.java,
  tests/diagnostics/java/20-reachability-and-returns/UnreachableStatement.java,
  tests/diagnostics/java/20-reachability-and-returns/UnreachableStatement_for_update_negative.java,
  tests/diagnostics/java/20-reachability-and-returns/UnreachableStatement_catch_block_negative.java]

The flow analysis MUST NOT report J20001 UnreachableStatement for a
`catch` block, a basic `for` loop's update clause, a loop condition, the
body of `if (false)` or the `else` of `if (true)`, or a statement
bearing a `case` label.

## REQ-4961

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-9720]

When a `finally` block cannot complete normally by JLS 14.22, with
constant expressions evaluated and each `break` tied to its target, flow
analysis MUST report the warning J20008 FinallyCannotComplete at the
block's closing brace, in javac's lint category `finally`, off by
default, because javac 25's `Flow.AliveAnalyzer.visitTry` reports
`compiler.warn.finally.cannot.complete` there under `-Xlint:finally`
(JLS 14.20.2).

## REQ-6025

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/java/20-reachability-and-returns/MissingReturnStatement_after_dead_code.java,
  tests/diagnostics/java/20-reachability-and-returns/SwitchExpressionCompletesNormally.java,
  tests/diagnostics/java/20-reachability-and-returns/SwitchExpressionCompletesNormally_yield_inside_try_negative.java]

Flow analysis MUST report J20006 SwitchExpressionCompletesNormally at
the closing brace of the rule's block when a block-bodied rule of a
switch expression can reach its end without a `yield` or a `throw`,
because javac 25 reports `compiler.err.rule.completes.normally` there
(Java Language Specification 15.28.1).

## REQ-6026

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/20-reachability-and-returns/SwitchExpressionCompletesNormally_colon.java,
  tests/diagnostics/java/20-reachability-and-returns/SwitchExpressionCompletesNormally_colon_negative.java]

Flow analysis MUST report J20006 SwitchExpressionCompletesNormally once
at the switch expression's closing brace when control can fall out of
the last colon-form group of a switch expression, because javac 25
reports `compiler.err.switch.expression.completes.normally` there (Java
Language Specification 15.28.1).
