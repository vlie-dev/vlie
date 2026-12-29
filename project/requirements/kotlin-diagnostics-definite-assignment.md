---
artifact: requirements
topic: kotlin-diagnostics-definite-assignment
revised: 2026-12-29
---

# Kotlin Diagnostics Definite Assignment requirements

## REQ-6601

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/21-definite-assignment-and-finality/LocalLateinitCallback.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/LateinitValReadReportsModifier.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ReadBeforeAssign.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ReadOnOnePath.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/NothingBranchAssignsOnAllPathsIsClean.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ExhaustiveWhenAssignsLocalsIsClean.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ExplicitLambdaLabelHidesImplicitOne.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ExhaustiveJavaWhenAssignsLocalsIsClean.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ConcreteJavaSealedWhenLeavesLocalUnassigned.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ExhaustiveBinaryWhenBelowJava17IsClean.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/IncompleteSealedWhenLeavesLocalUnassigned.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/SafeValueInvocationReadsItsOperands.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/AssignmentAcrossReturn.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedWhenCondition.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/WhenWithEveryArmJumping.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ReadInDeadCodeAfterReturn.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ReadAssignedInDeadCodeIsClean.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/DeadCodeAfterThrowBreakAndContinue.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/JumpInsideAnExpression.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/DoWhileConditionAfterJump.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/JumpInAConditionOrOperand.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/DivergingInitializer.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/DeadCodeAfterInfiniteLoop.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/DeadCodeAfterFinally.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/DeadLoop.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/DeadCodeInEachKindOfBody.kt,
  crates/vlie-cfg/tests/cfg.rs,
  tests/diagnostics/kotlin/10-type-inference/ImplicitPropertyCycleIsFlagged.kt,
  tests/diagnostics/kotlin/20-reachability-and-returns/NestedInPlaceLambdaNeverCompletes.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/InPlaceLambdaAssignmentInitializesValIsClean.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/InPlaceLambdaAssignmentInitializesValIsFlagged.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/InPlaceLambdaEarlyReturnAssignsValIsClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/SmartCastInlineLoopExitsIsClean.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/DestructuringWithoutValueIsAssigned.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/LocalsOfNestedBodies.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/NestedLambdaReturnAssignsValIsClean.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/NestedLambdaReturnSkipsAssignment.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/LateinitLocalIsNotChecked.kt]

When a read of a Kotlin local is not preceded by an assignment on every
path, the flow analysis MUST report K21001 UninitializedVariable unless
the local carries the `lateinit` modifier, including invalid `lateinit`
declarations that report their own modifier error. A read after a jump
retains the facts at the jump. A property read that reports K10001 under
the cycle rule in REQ-6051 MUST be excluded from K21001.

## REQ-6602

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests: [crates/vlie-cfg/tests/cfg.rs,
  tests/diagnostics/kotlin/10-type-inference/InitBlockPropertyParameterMeansThePropertyIsClean.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/AssignmentAcrossReturn.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/DeadCodeAfterFinally.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/DeadCodeAfterInfiniteLoop.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/DeadCodeAfterThrowBreakAndContinue.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/DeadLoop.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/DivergingInitializer.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/DoWhileConditionAfterJump.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/JavaPropertyWithoutSetter.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/JumpInAConditionOrOperand.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/LocalsOfNestedBodies.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ParamReassigned.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ReassignValInDeadCodeAfterReturn.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValCompoundAssignmentWithoutApplicableAssignOperator.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValCompoundReassignment.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassigned.kt,
  tests/diagnostics/kotlin/29-unused-and-redundant-code-warnings/AssignedValueIsNeverRead_assignment_operator.kt]

When Kotlin code writes to a val that is already definitely assigned, or
writes to any parameter, the flow analysis MUST report K21002
ValReassignment. A write after a jump retains the facts at the jump. The
type inference MUST report K21002 for a write to the property of a Java
getter that has no setter (REQ-9971).

## REQ-6603

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/21-definite-assignment-and-finality/CompoundAssignWrongArity.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/CompoundAssignUnrelatedExtension.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/CompoundAssignWrongArgument.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/CompoundAssignNonOperator.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/CompoundAssignExtensionIsClean.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/LiteralLhs.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/CallResultLhs.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/CompoundAssignToCall.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/CompoundAssignOperatorOnCallAndThisIsClean.kt]

When the left side of a Kotlin simple assignment (`=`) is a literal,
call result, operator expression, `this`, `if`, or `when`, the syntax
analysis MUST report K21003 VariableExpected. When the left side of a
Kotlin augmented assignment (`+=`, `-=`, `*=`, `/=`, `%=`) is a
definitely non-lvalue expression whose resolved type provably lacks a
matching `*Assign` member or in-scope extension operator, type inference
MUST report K21003 VariableExpected; augmented assignments with an
applicable `*Assign` operator MUST be accepted. A same-named source
declaration MUST qualify as an operator and accept the receiver and
right operand to satisfy the assignment.
