---
artifact: requirements
topic: kotlin-diagnostics-control-flow-jumps
revised: 2026-12-19
---

# Kotlin Diagnostics Control Flow Jumps requirements

## REQ-6501

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/19-control-flow-jumps/BreakOutsideLoopIsFlagged.kt, tests/diagnostics/kotlin/19-control-flow-jumps/BreakInLocalFunctionInsideLoopIsFlagged.kt, tests/diagnostics/kotlin/19-control-flow-jumps/BreakInLocalClassInsideLoopIsFlagged.kt, crates/vlie-testsuite/tests/diagnostics.rs]

When an unlabeled Kotlin break has no enclosing loop within its function or lambda, the syntax analysis MUST report K19001 BreakOutsideLoop.

## REQ-6502

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/19-control-flow-jumps/ContinueOutsideLoopIsFlagged.kt, tests/diagnostics/kotlin/19-control-flow-jumps/ContinueInLocalFunctionInsideLoopIsFlagged.kt, tests/diagnostics/kotlin/19-control-flow-jumps/ContinueInObjectLiteralInsideLoopIsFlagged.kt, crates/vlie-testsuite/tests/diagnostics.rs]

When an unlabeled Kotlin continue has no enclosing loop within its function or lambda, the syntax analysis MUST report K19002 ContinueOutsideLoop.

## REQ-6503

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/19-control-flow-jumps/ReturnOutsideFunctionIsFlagged.kt, tests/diagnostics/kotlin/19-control-flow-jumps/ReturnInObjectDeclarationIsFlagged.kt, tests/diagnostics/kotlin/19-control-flow-jumps/ReturnInObjectLiteralIsFlagged.kt, crates/vlie-testsuite/tests/diagnostics.rs]

When an unlabeled Kotlin return is not inside a function, anonymous function, property accessor, or secondary constructor, the syntax analysis MUST report K19003 ReturnOutsideFunction.

## REQ-6504

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/19-control-flow-jumps/UndefinedBreakLabel.kt, tests/diagnostics/kotlin/19-control-flow-jumps/UndefinedContinueLabel.kt, tests/diagnostics/kotlin/19-control-flow-jumps/UndefinedLabelAcrossFunction.kt]

When a labeled Kotlin break or continue names a label that no enclosing construct up to the function boundary defines, the syntax analysis MUST report K19004 UndefinedLabel.

## REQ-6505

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a labeled Kotlin break or continue binds to a labeled construct that is not a loop, the syntax analysis MUST report K19005 NotALoopLabel.

## REQ-6506

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a labeled Kotlin return binds to an explicit label on a loop, the syntax analysis MUST report K19006 NotAFunctionLabel.

## REQ-6507

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/19-control-flow-jumps/MultipleLabelsIsFlagged.kt, crates/vlie-testsuite/tests/diagnostics.rs]

When a single Kotlin statement carries more than one label, the syntax analysis MUST report K19007 MultipleLabelsForbidden.

## REQ-6509

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/19-control-flow-jumps/ReturnAcrossCrossinlineParamIsFlagged.kt, tests/diagnostics/kotlin/19-control-flow-jumps/ReturnAcrossNoinlineParamIsFlagged.kt, tests/diagnostics/kotlin/19-control-flow-jumps/ReturnAcrossNonInlineInsideInlineIsFlagged.kt]

When an unlabeled Kotlin return inside a lambda must cross a lambda frame that is not inline-transparent to reach its function, the flow analysis MUST report K19009 ReturnNotAllowed.

## REQ-6510

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalBreakViaCrossinlineParamIsFlagged.kt, tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalBreakViaNoinlineParamIsFlagged.kt, tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalBreakViaNonInlineFunctionIsFlagged.kt]

When a Kotlin `break` inside a lambda or anonymous-function argument reaches its target loop only by crossing a lambda boundary that is not inline-transparent (the callee is not `inline`, or the parameter is `noinline` or `crossinline`), the flow analysis MUST report K19010 NonLocalBreakInNonInlineLambda.

## REQ-6511

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalContinueViaCrossinlineParamIsFlagged.kt, tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalContinueViaNoinlineParamIsFlagged.kt, tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalContinueViaNonInlineFunctionIsFlagged.kt]

When a Kotlin `continue` inside a lambda or anonymous-function argument reaches its target loop only by crossing a lambda boundary that is not inline-transparent (the callee is not `inline`, or the parameter is `noinline` or `crossinline`), the flow analysis MUST report K19011 NonLocalContinueInNonInlineLambda.

## REQ-6548

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/19-control-flow-jumps/DuplicateLabelWarningDoesNotSuppressErrors.kt, tests/diagnostics/kotlin/19-control-flow-jumps/NestedSameNameLabelWithBreakWarnsAtInnerDefinition.kt, tests/diagnostics/kotlin/19-control-flow-jumps/NestedSameNameLabelInInitBlockWarns.kt, tests/diagnostics/kotlin/19-control-flow-jumps/NestedSameNameLabelInSecondaryConstructorWarns.kt, tests/diagnostics/kotlin/19-control-flow-jumps/NestedSameNameLabelInGetterWarns.kt, tests/diagnostics/kotlin/19-control-flow-jumps/SiblingLabelsInInitBlockAreClean.kt, crates/vlie-testsuite/tests/diagnostics.rs]

When a Kotlin label reuses a name already bound by an enclosing labeled construct, the syntax analysis MUST report the warning K19008 DuplicateLabel at the inner label, in function, anonymous function, `init` block, secondary constructor, getter and setter bodies.
