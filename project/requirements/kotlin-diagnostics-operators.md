---
artifact: requirements
topic: kotlin-diagnostics-operators
revised: 2026-12-29
---

# Kotlin Diagnostics Operators requirements

## REQ-6451

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/18-operators-and-conventions/ExtensionTimesAssignReturningStringIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/MemberPlusAssignReturningIntIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/MinusAssignReturningBooleanIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/OperatorReturnTypeShape.kt]

When a Kotlin assign-convention operator function's written return type
resolves to a type other than non-null Unit, the semantic analysis MUST
report K18001 AssignmentOperatorReturnsUnit.

## REQ-6452

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/18-operators-and-conventions/CompareToWithNoParamIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/DecAndUnaryMinusDeclarationArity.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/ExtensionNotWithParamIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/IncWithParamIsClean.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/OperatorParameterTokens.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/PlusWithTwoParamsIsFlagged.kt]

When a Kotlin operator function with a fixed-arity convention name
declares a different number of plain value parameters than the
convention requires, the semantic analysis MUST report K18002
InapplicableOperatorModifier. The semantic analysis MUST NOT report
K18002 for the value-parameter count of `inc` or `dec` declarations,
whose arity kotlinc does not constrain.

## REQ-6453

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/18-operators-and-conventions/CompareToReturningUnitIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/ExtensionCompareToReturningStringIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/MemberCompareToReturningBooleanIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/OperatorReturnTypeShape.kt]

When a Kotlin operator compareTo function's written return type resolves
to a type other than non-null Int, the semantic analysis MUST report
K18003 CompareToOperatorReturnsInt.

## REQ-6454

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/18-operators-and-conventions/InfixLocalFunctionIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/InfixTopLevelNoReceiverIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/InfixTwoParamsIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/OperatorParameterTokens.kt]

When a Kotlin infix function does not take exactly one plain value
parameter, or is neither a member nor an extension, the semantic
analysis MUST report K18004 InapplicableInfixModifier.

## REQ-6455

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/18-operators-and-conventions/OrdinaryFunctionAsOperatorIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/OperatorNearMissesAreClean.kt]

When no `operator` function takes the operands of a Kotlin operator and
a function of the convention's name without the modifier does, the type
inference MUST report K18005 OperatorModifierRequired. An override of an
`operator` function and a Java method MUST count as `operator`
functions.

## REQ-6456

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/18-operators-and-conventions/MissingOperatorIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/InapplicableOperatorIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/OperatorNearMissesAreClean.kt]

When no function takes the operands of a Kotlin operator, the type
inference MUST report at the operator what a call through its receiver
reports: K06004 UnresolvedReference when nothing of the name takes the
receiver, K06011 UnresolvedReferenceWrongReceiver when one extension
takes another receiver, and K11003 InapplicableCandidate when several
functions fail. The operator MUST resolve to no function.

## REQ-6457

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/18-operators-and-conventions/AmbiguousOperatorIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/CompoundAssignmentAmbiguityIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/OperatorNearMissesAreClean.kt,
  crates/vlie-infer/tests/kotlin_operators.rs]

When several functions take the operands of a Kotlin operator and none
is the most specific, or a compound assignment to a target that can be
reassigned has both an assignment operator and a value operator, the
type inference MUST report K06008 OverloadResolutionAmbiguity at the
operator and MUST resolve the operator to no function.

## REQ-6458

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/18-operators-and-conventions/UnknownOperandLeavesTheOperatorUnjudged.kt,
  crates/vlie-infer/tests/kotlin_operators.rs]

When the type of an operand of a Kotlin operator is unknown, the type
inference MUST resolve the operator to no function and MUST NOT report
the operator.
