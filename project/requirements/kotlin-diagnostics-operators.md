---
artifact: requirements
topic: kotlin-diagnostics-operators
revised: 2026-12-29
---

# Kotlin Diagnostics Operators requirements

## REQ-6451

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/18-operators-and-conventions/AssignmentOperatorReturnsUnit_extension.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/AssignmentOperatorReturnsUnit_plugin_assign.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/AssignmentOperatorReturnsUnit_plus_assign.kt]

When a Kotlin assign-convention operator function used by a compound
assignment returns a type other than non-null Unit, the type inference
MUST report K18001 AssignmentOperatorReturnsUnit at the use. It MUST
report the same for an `assign` function that the assignment compiler
plugin calls in place of `=`.

## REQ-6452

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/operator_modifier.rs,
  tests/diagnostics/kotlin/18-operators-and-conventions/InapplicableOperatorModifier_binary_parameter_count.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/InapplicableOperatorModifier_delegate_property_argument_identity.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/InapplicableOperatorModifier_step_with_parameter.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/OperatorParameterTokens.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/OperatorReturnTypeShape.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/InapplicableOperatorModifier_compare_to_result.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/CompareToOperatorReturnsInt_annotation_argument_is_no_modifier.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/InapplicableOperatorModifier_unary_parameter_count.kt]

When a Kotlin operator function with a fixed-arity convention name
declares a different number of plain value parameters than the
convention requires, the semantic analysis MUST report K18002
InapplicableOperatorModifier. The semantic analysis MUST NOT report
K18002 for the value-parameter count of `inc` or `dec` declarations,
whose arity kotlinc does not constrain. The analysis MUST report K18002
when a compound-assignment operator declaration does not return non-null
`Unit`, or a `compareTo` operator declaration does not return non-null
`Int`. This includes generic and nullable result types denoted by an
alias or parenthesized or annotated type syntax.

## REQ-6453

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/18-operators-and-conventions/CompareToOperatorReturnsInt_member.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/CompareToOperatorReturnsInt_extension.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/CompareToOperatorReturnsInt_nullable_result.kt]

When a Kotlin compareTo function used by a comparison operator returns a
type other than non-null Int, the type inference MUST report K18003
CompareToOperatorReturnsInt at the use.

## REQ-6454

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/18-operators-and-conventions/InapplicableInfixModifier_top_level.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/OperatorParameterTokens.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/InapplicableInfixModifier_parameter_count.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/InapplicableInfixModifier_local_function.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/CompareToOperatorReturnsInt_annotation_argument_is_no_modifier.kt]

When a Kotlin infix function does not take exactly one value parameter,
takes a `vararg` parameter, or is neither a member nor an extension, the
semantic analysis MUST report K18004 InapplicableInfixModifier.

## REQ-6455

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/18-operators-and-conventions/OperatorModifierRequired_library_operators.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/OperatorModifierRequired_plus.kt]

When no `operator` function takes the operands of a Kotlin operator and
a function of the convention's name without the modifier does, the type
inference MUST report K18005 OperatorModifierRequired. An override of an
`operator` function and a Java method whose signature fits the
convention MUST count as `operator` functions.

## REQ-6456

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/18-operators-and-conventions/InapplicableCandidate_plus.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/OperatorModifierRequired_library_operators.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/UnresolvedReference_plus.kt]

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
  [tests/diagnostics/kotlin/18-operators-and-conventions/OverloadResolutionAmbiguity_variable.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/OverloadResolutionAmbiguity_members_hide_the_exact_extension.kt,
  tests/diagnostics/kotlin/18-operators-and-conventions/OperatorModifierRequired_library_operators.kt,
  tests/crates/vlie-inference-tests/tests/it/kotlin_operators.rs]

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
  [tests/diagnostics/kotlin/18-operators-and-conventions/OperatorModifierRequired_unknown_operand.kt,
  tests/crates/vlie-inference-tests/tests/it/kotlin_operators.rs]

When the type of an operand of a Kotlin operator is unknown, the type
inference MUST resolve the operator to no function and MUST NOT report
the operator.
