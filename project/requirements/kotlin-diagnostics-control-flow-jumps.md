---
artifact: requirements
topic: kotlin-diagnostics-control-flow-jumps
revised: 2026-12-29
---

# Kotlin Diagnostics Control Flow Jumps requirements

## REQ-6501

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/19-control-flow-jumps/BreakOutsideLoopIsFlagged.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/BreakInLocalFunctionInsideLoopIsFlagged.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/BreakInLocalClassInsideLoopIsFlagged.kt,
  crates/vlie-testsuite/tests/diagnostics.rs]

When an unlabeled Kotlin break has no enclosing loop within its function
or lambda, the syntax analysis MUST report K19001 BreakOutsideLoop.

## REQ-6502

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/19-control-flow-jumps/ContinueOutsideLoopIsFlagged.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ContinueInLocalFunctionInsideLoopIsFlagged.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ContinueInObjectLiteralInsideLoopIsFlagged.kt,
  crates/vlie-testsuite/tests/diagnostics.rs]

When an unlabeled Kotlin continue has no enclosing loop within its
function or lambda, the syntax analysis MUST report K19002
ContinueOutsideLoop.

## REQ-6503

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/19-control-flow-jumps/ReturnOutsideFunctionIsFlagged.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnInObjectDeclarationIsFlagged.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnInObjectLiteralIsFlagged.kt,
  crates/vlie-testsuite/tests/diagnostics.rs]

When an unlabeled Kotlin return is not inside a function, anonymous
function, property accessor, or secondary constructor, the syntax
analysis MUST report K19003 ReturnOutsideFunction.

## REQ-6504

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/19-control-flow-jumps/UndefinedBreakLabel.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/UndefinedContinueLabel.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/UndefinedLabelAcrossFunction.kt]

When a labeled Kotlin break or continue names a label that no enclosing
construct up to the function boundary defines, the syntax analysis MUST
report K19004 UndefinedLabel.

## REQ-6505

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a labeled Kotlin break or continue binds to a labeled construct
that is not a loop, the syntax analysis MUST report K19005
NotALoopLabel.

## REQ-6506

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/19-control-flow-jumps/ReturnToLabeledCall.kt]

When a labeled Kotlin return binds to an explicit label on a loop, a
call or any other expression that isn't a function literal or an
anonymous function, the syntax analysis MUST report K19006
NotAFunctionLabel.

## REQ-6507

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/19-control-flow-jumps/MultipleLabelsIsFlagged.kt,
  crates/vlie-testsuite/tests/diagnostics.rs]

When a single Kotlin statement carries more than one label, the syntax
analysis MUST report K19007 MultipleLabelsForbidden.

## REQ-6509

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [crates/vlie-cfg/tests/flow_jumps.rs,
  tests/diagnostics/kotlin/19-control-flow-jumps/InlineParamCaptureSiblingsIsFlagged.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/InlineParamInvokeInInlineContextIsClean.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/InlineParamInvokeInNonInlineContextIsFlagged.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnAcrossCrossinlineParamIsFlagged.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnAcrossNoinlineParamIsFlagged.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnAcrossNonInlineInsideInlineIsFlagged.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnToOuterFunctionByLabel.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnInExpressionBodyCallbacks.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnInInlineForEachAcrossPlatformViewsIsClean.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnInInlineForEachInJvmConsumerIsClean.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnInInlineForEachInAndroidConsumerIsClean.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnInInlineMapValuesIsClean.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnInInlineGetOrElseIsClean.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnInNonInlineAndCrossinlineAcrossPlatformViewsIsFlagged.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/ReturnInNonInlineAndCrossinlineInAndroidConsumerIsFlagged.kt,
  tests/it/multiplatform.rs, tests/it/multiplatform/inline_callables.rs]

When an unlabeled Kotlin return, or one labeled with the name of the
function around it, must cross a lambda frame that is not
inline-transparent to reach its function, or when an enclosing inline
function's inlinable non-`crossinline` functional parameter is invoked
in a non-inline context or forwarded to a `crossinline` parameter or
from a non-inline context, the flow analysis MUST report K19009
ReturnNotAllowed. When the function a label names is outside another
function or class, the semantic analysis MUST report it.

## REQ-6510

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalBreakViaCrossinlineParamIsFlagged.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalBreakViaNoinlineParamIsFlagged.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalBreakViaNonInlineFunctionIsFlagged.kt]

When a Kotlin `break` inside a lambda or anonymous-function argument
reaches its target loop only by crossing a lambda boundary that is not
inline-transparent (the callee is not `inline`, or the parameter is
`noinline` or `crossinline`), the flow analysis MUST report K19010
NonLocalBreakInNonInlineLambda.

## REQ-6511

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalContinueViaCrossinlineParamIsFlagged.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalContinueViaNoinlineParamIsFlagged.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalContinueViaNonInlineFunctionIsFlagged.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/LoopAndLambdaFramesEndBeforeSiblings.kt]

When a Kotlin `continue` inside a lambda or anonymous-function argument
reaches its target loop only by crossing a lambda boundary that is not
inline-transparent (the callee is not `inline`, or the parameter is
`noinline` or `crossinline`), the flow analysis MUST report K19011
NonLocalContinueInNonInlineLambda.

## REQ-6548

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/19-control-flow-jumps/DuplicateLabelWarningDoesNotSuppressErrors.kt,
  tests/diagnostics/kotlin/19-control-flow-jumps/NestedSameNameLabelWithBreakWarnsAtInnerDefinition.kt,
  crates/vlie-testsuite/tests/diagnostics.rs]

When a Kotlin label reuses a name already bound by an enclosing labeled
construct, the syntax analysis MUST report the warning K19008
DuplicateLabel at the inner label.
