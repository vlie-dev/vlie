---
artifact: requirements
topic: kotlin-diagnostics-operators
revised: 2026-12-19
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
  tests/diagnostics/kotlin/18-operators-and-conventions/MinusAssignReturningBooleanIsFlagged.kt]

When a Kotlin assign-convention operator function's written return type
resolves to a type other than Unit, the semantic analysis MUST report
K18001 AssignmentOperatorReturnsUnit.

## REQ-6452

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/18-operators-and-conventions/CompareToWithNoParamIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/ExtensionNotWithParamIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/IncWithParamIsFlagged.kt]

When a Kotlin operator function with a fixed-arity convention name
declares a different number of plain value parameters than the
convention requires, the semantic analysis MUST report K18002
InapplicableOperatorModifier.

## REQ-6453

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/18-operators-and-conventions/CompareToReturningUnitIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/ExtensionCompareToReturningStringIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/MemberCompareToReturningBooleanIsFlagged.kt]

When a Kotlin operator compareTo function's written return type resolves
to a type other than Int, the semantic analysis MUST report K18003
CompareToOperatorReturnsInt.

## REQ-6454

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/18-operators-and-conventions/InfixLocalFunctionIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/InfixTopLevelNoReceiverIsFlagged.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/InfixTwoParamsIsFlagged.kt]

When a Kotlin infix function does not take exactly one plain value
parameter, or is neither a member nor an extension, the semantic
analysis MUST report K18004 InapplicableInfixModifier.
