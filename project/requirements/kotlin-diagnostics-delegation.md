---
artifact: requirements
topic: kotlin-diagnostics-delegation
revised: 2026-12-19
---

# Kotlin Diagnostics Delegation requirements

## REQ-6351

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/16-delegation/ClassDelegateIsFlagged.kt, tests/diagnostics/kotlin/16-delegation/FinalClassDelegateIsFlagged.kt, tests/diagnostics/kotlin/16-delegation/ValueClassDelegateIsFlagged.kt]

When a Kotlin by delegation specifier's delegate type resolves to a class or value class, the semantic analysis MUST report K16001 DelegationNotToInterface.

## REQ-6352

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/16-delegation/DelegationInInterfaceIsFlagged.kt, tests/diagnostics/kotlin/16-delegation/InterfaceDelegationAmongSupertypesIsFlagged.kt, tests/diagnostics/kotlin/16-delegation/InterfaceToInterfaceDelegationIsFlagged.kt]

When a Kotlin interface's supertype list contains a by delegation specifier, the semantic analysis MUST report K16002 DelegationInInterface.

## REQ-6353

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/16-delegation/AbstractDelegatedPropertyIsFlagged.kt, tests/diagnostics/kotlin/16-delegation/AccessorOnDelegatedPropertyIsFlagged.kt, tests/diagnostics/kotlin/16-delegation/ConstDelegatedPropertyIsFlagged.kt]

When a Kotlin delegated property is in an interface, abstract, expect, const, annotated Volatile, named with an underscore, or has an accessor with a body, the semantic analysis MUST report K16003 DelegatedPropertyDeclarationError once for each facet that applies.

## REQ-6354

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/16-delegation/DelegateAnnotationTargetOnValIsFlagged.kt, tests/diagnostics/kotlin/16-delegation/DelegateAnnotationTargetWithoutDelegateIsFlagged.kt]

When a Kotlin property without a by clause carries an annotation with the delegate use-site target, the semantic analysis MUST report K16004 DelegateAnnotationTargetHasNoDelegate.

## REQ-6355

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/16-delegation/ExpectClassDelegationIsFlagged.kt]

When a Kotlin expect class's supertype list contains a by delegation specifier, the semantic analysis MUST report K16005 DelegationInExpectClass.

## REQ-6356

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/16-delegation/LocalAndMemberDelegatesBothFireIndependently.kt, tests/diagnostics/kotlin/16-delegation/MissingGetValueIsFlagged.kt, tests/diagnostics/kotlin/16-delegation/NoneApplicableGetValueIsFlagged.kt]

When a local Kotlin delegated property's resolved delegate type lacks an arity-applicable getValue, or for a var an arity-applicable setValue returning Unit, the type inference MUST report K16006 DelegateOperatorContractError.

## REQ-6357

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a member delegated property of a top-level Kotlin class has a resolved delegate type lacking an arity-applicable getValue, or for a var an arity-applicable setValue returning Unit, the type inference MUST report K16007 DelegatedPropertyMemberOperatorContract.
