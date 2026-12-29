---
artifact: requirements
topic: kotlin-diagnostics-reachability
revised: 2026-12-29
---

# Kotlin Diagnostics Reachability requirements

## REQ-6551

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/20-reachability-and-returns/IfWithoutElseFallsThrough.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/LabeledLoopJumpsStayInTheFunction.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NestedInPlaceLambdaNeverCompletes.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/BreakInWhenLeavesTheLoop.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/ExhaustiveWhenReturns.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NothingCallsEndTheirPathIsClean.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NothingCallsEndTheirPathIsFlagged.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/ObjectExpressionFunctionMissingReturnIsFlagged.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ConcreteJavaSealedWhenLeavesLocalUnassigned.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/JumpToNoLoopNeverCompletes.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/ArmsAfterMisplacedElseAreReachable.kt]

When a reachable path of a Kotlin block-body function declared to return
a type other than Unit or Nothing reaches the closing brace without
returning, the flow analysis MUST report K20001
NoReturnInFunctionWithBlockBody.

## REQ-6552

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/20-reachability-and-returns/ReturnInExpressionBody.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/ExplicitReturnTypeExpressionBodyIsClean.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/ImplicitReturnTypeExpressionBody.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/LocalPropertyReturnBeforeFeatureIsClean.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/ImplicitLocalPropertyReturnBeforeForbidIsClean.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/ImplicitLocalPropertyReturnAfterForbid.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/ReturnInsideObjectPropertyGetterInExprBodyIsClean.kt,
  crates/vlie-parser/src/analysis/kotlin/syntax_shape/cf_tests.rs]

When an unlabeled explicit return targets an expression-body Kotlin
function outside a nested return frame or local property initializer,
syntax analysis MUST report K20002 ReturnInFunctionWithExpressionBody if
the function has no written return type or
`AllowReturnInExpressionBodyWithExplicitType` (default from Kotlin 2.3)
is disabled. For a return inside a local property initializer, including
a when-subject variable, syntax analysis MUST report K20002 exactly when
the function has no written return type and both that feature and
`ForbidReturnInExpressionBodyWithoutExplicitTypeEdgeCases` (default from
Kotlin 2.5) are enabled. The earlier compatibility phases admit these
local-property returns without an error-level K20002 (REQ-9716).

## REQ-6593

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/20-reachability-and-returns/CodeAfterReturnIsFlagged.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/ExhaustiveWhenReturns.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NestedInPlaceLambdaNeverCompletes.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/CodeAfterForLoopIsReachable.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/CodeAfterNothingCallIsFlagged.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/UnknownReceiverDoesNotEndFlow.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NothingCallWithNonLocalLoopJumpIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastInlineLoopExitsIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastDeadLoopJoin.kt]

When a Kotlin function's control-flow graph has expressions with no path
from entry, the flow analysis MUST report the warning K20003
UnreachableCode once, at the earliest such expression.
